//! The payments processor as an acquirer: cards the world's banks issue are authorized by
//! their issuer over the card network (`processing` until it answers, then `succeeded` or
//! `failed` with the issuer's response code), captured, cleared at the network's cut-off and
//! settled net of interchange. Every charge's net becomes available two business days on
//! (less a rolling reserve where the account has one) and is paid out daily by ACH to the
//! business's bank account, arriving the next business day; a payout the bank returns fails
//! and the money comes back to the balance. Refunds go back through the network; a
//! chargeback takes the amount and a $15 fee from the balance until the business answers
//! with evidence, and the network's ruling decides whether the amount comes back.
//!
//! Element ids: `nav-balance`, `nav-disputes`; on `/balance` `available`, `pending`,
//! `reserve`, `payout-bank`, `payouts` with `payout-<id>` rows (`payout-<id>-status`),
//! `balance-history`, `payout` (`payout-amount`, `payout-submit`); on `/settings/payouts`
//! `bank` (`bank-routing`, `bank-account`, `bank-holder`, `bank-submit`); on a payment
//! `refund` (`refund-amount`, `refund-submit`), `capture` (`capture-submit`), `cancel`
//! (`cancel-submit`), `payment-status`, `payment-dispute`; on `/disputes` `dispute-<id>`
//! links; on a dispute `dispute-status`, `dispute-reason`, `dispute-due`, `evidence`
//! (`ev-<key>` for each kind of evidence, `evidence-submit`).
use crate::kit::{self, field, field_hint, see_other, stat, submitted};
use crate::payments::{Payment, PaymentsService, PaymentsState, Webhook};
use cw_finance_rails::{
    self as rails, time, AchDelivery, AchEntry, AchFile, AuthRequest, AuthResult,
};
use cw_finance_rails::{Clearing, Dispute};
use cw_protocol::{HttpRequest, HttpResponse, Result, ServiceDefinition};
use cw_sdk::{ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_common as web;
use cw_service_common::html::{button, div, el, form, link, span, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The fee a chargeback costs the business, won or lost.
pub const DISPUTE_FEE_CENTS: i64 = 1_500;
/// What each kind of evidence is called on the form.
pub const EVIDENCE: &[(&str, &str)] = &[
    ("receipt", "Receipt or invoice"),
    ("customer_communication", "Customer communication"),
    ("shipping_tracking", "Shipping carrier and tracking number"),
    ("delivery_confirmation", "Proof of delivery"),
    ("product_description", "Product or service description"),
    (
        "duplicate_explanation",
        "Why the charges are not duplicates",
    ),
];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Peer {
    pub host: String,
    pub node: String,
}
impl Peer {
    pub fn is_empty(&self) -> bool {
        self.host.is_empty()
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PayoutBank {
    pub routing_number: String,
    pub account_number: String,
    pub holder: String,
}
impl PayoutBank {
    pub fn is_empty(&self) -> bool {
        self.account_number.is_empty()
    }
}
/// One movement of the balance, as Stripe's balance history lists it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BalanceTx {
    pub id: String,
    pub account: String,
    /// `charge`, `refund`, `dispute`, `dispute_fee`, `dispute_won`, `payout`,
    /// `payout_failure`, `reserve`, `reserve_release`.
    pub kind: String,
    pub source: String,
    pub amount_cents: i64,
    pub fee_cents: i64,
    pub net_cents: i64,
    /// `pending` until `available_on`, then `available`.
    pub status: String,
    pub created: u64,
    pub available_on: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Payout {
    pub id: String,
    pub account: String,
    pub amount_cents: i64,
    /// `in_transit`, `paid` or `failed`.
    pub status: String,
    pub created: u64,
    pub arrival_date: String,
    pub trace: String,
    pub bank_last4: String,
    pub failure_code: String,
    pub failure_message: String,
    /// `automatic` or `manual`.
    pub method: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Refund {
    pub id: String,
    pub payment: String,
    pub amount_cents: i64,
    /// `pending` (queued at the network), `succeeded` once cleared, or `succeeded` at once
    /// for a card the network's stand-in approved.
    pub status: String,
    pub created: u64,
    pub actor: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DisputeCase {
    pub id: String,
    pub network_id: String,
    pub payment: String,
    pub account: String,
    pub reason_code: String,
    pub reason: String,
    pub amount_cents: i64,
    pub fee_cents: i64,
    /// `needs_response`, `under_review`, `won`, `lost`.
    pub status: String,
    pub created: u64,
    pub evidence_due: u64,
    pub evidence: BTreeMap<String, String>,
    pub submitted_by: String,
    pub decided: u64,
}

/// `-$12.00` for a balance that can be negative.
pub fn signed(cents: i64) -> String {
    rails::money(cents)
}
fn post_json(url: String, body: &impl Serialize) -> HttpRequest {
    let mut r = HttpRequest::get(url);
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(body).unwrap_or_default();
    r
}

impl PaymentsState {
    /// Reads the operator, the card network, the issuing banks' BINs and this service's own
    /// host from the world.
    pub fn connect(&mut self, instance: &str, world: &[ServiceDefinition]) {
        let mut own = String::new();
        for d in world {
            let peer = || Peer {
                host: d.domains.first().cloned().unwrap_or_default(),
                node: d.node.clone(),
            };
            match d.kind.as_str() {
                _ if d.id == instance => own = peer().host,
                "clearing" if self.operator.is_empty() && !self.routing_number.is_empty() => {
                    self.operator = peer()
                }
                "cardnet" if self.cardnet.is_empty() => self.cardnet = peer(),
                "bank" => {
                    if let Some(bin) = d.initial_state.get("bin").and_then(Value::as_str) {
                        if bin.len() == 6 && !self.issuer_bins.iter().any(|b| b == bin) {
                            self.issuer_bins.push(bin.to_owned());
                        }
                    }
                }
                _ => {}
            }
        }
        self.issuer_bins.sort();
        if self.cardnet.is_empty() {
            self.issuer_bins.clear();
        }
        // Only a processor on the rails needs to know where the rails reach it.
        if self.host.is_empty() && !(self.cardnet.is_empty() && self.operator.is_empty()) {
            self.host = own;
        }
    }
    pub(crate) fn take(&mut self, counter: &str) -> u64 {
        let n = self.next.entry(counter.to_owned()).or_insert(1);
        let v = *n;
        *n += 1;
        v
    }
    fn arm(&mut self, at: u64, now: u64, token: &str, effects: &mut Vec<ServiceEffect>) {
        if self.armed.insert(format!("{token}@{at}")) {
            effects.push(ServiceEffect::Schedule {
                delay_us: at.saturating_sub(now),
                token: format!("{token}:{at}"),
                data: Value::Null,
            });
        }
    }
    pub(crate) fn network_card(&self, pan: &str) -> bool {
        pan.len() >= 6 && self.issuer_bins.iter().any(|b| pan.starts_with(b.as_str()))
    }
    pub(crate) fn authorize(
        &self,
        p: &Payment,
        pan: &str,
        month: u32,
        year: u32,
        cvc: &str,
    ) -> ServiceEffect {
        let merchant = self
            .accounts
            .get(&p.account)
            .map(|a| a.name.clone())
            .unwrap_or_default();
        let req = AuthRequest {
            pan: pan.to_owned(),
            expiry: format!("{month:02}/{year:02}"),
            cvc: cvc.to_owned(),
            amount_cents: p.amount_cents as i64,
            merchant,
            mcc: "5734".into(),
            acquirer: self.host.clone(),
            acquirer_ref: p.id.clone(),
            ..Default::default()
        };
        ServiceEffect::Http {
            request: post_json(format!("http://{}/authorize", self.cardnet.host), &req),
            reply_token: format!("authorize:{}", p.id),
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn balance_tx(
        &mut self,
        account: &str,
        kind: &str,
        source: &str,
        amount: i64,
        fee: i64,
        status: &str,
        now: u64,
        available_on: u64,
    ) -> String {
        let id = format!("txn-{}", self.take("txn"));
        self.balance_transactions.insert(
            id.clone(),
            BalanceTx {
                id: id.clone(),
                account: account.to_owned(),
                kind: kind.into(),
                source: source.to_owned(),
                amount_cents: amount,
                fee_cents: fee,
                net_cents: amount - fee,
                status: status.into(),
                created: now,
                available_on,
            },
        );
        id
    }
    /// A succeeded charge's net is pending until its funds become available.
    pub(crate) fn make_pending(&mut self, id: &str, now: u64) -> Vec<ServiceEffect> {
        let Some(p) = self.payments.get(id).cloned() else {
            return vec![];
        };
        let delay = self
            .accounts
            .get(&p.account)
            .map(|a| {
                if a.payout_delay_days == 0 {
                    2
                } else {
                    a.payout_delay_days
                }
            })
            .unwrap_or(2);
        let on = time::tick_at(time::add_business_days(time::day_of(now), delay as u32), 0);
        self.balance_tx(
            &p.account,
            "charge",
            id,
            p.amount_cents as i64,
            p.fee_cents as i64,
            "pending",
            now,
            on,
        );
        if let Some(a) = self.accounts.get_mut(&p.account) {
            a.pending_cents += p.net_cents as i64;
        }
        let mut effects = vec![];
        self.arm(on, now, "available", &mut effects);
        effects
    }
    /// Send `kind` with `object` to every endpoint the account added.
    fn event(
        &mut self,
        account: &str,
        kind: &str,
        source: &str,
        object: Value,
        now: u64,
    ) -> Vec<ServiceEffect> {
        let hooks: Vec<Webhook> = self
            .webhooks
            .values()
            .filter(|w| w.account == account)
            .cloned()
            .collect();
        let mut effects = vec![];
        for hook in hooks {
            self.next_event = self.next_event.max(1);
            let event = format!("evt-{}", self.next_event);
            self.next_event += 1;
            let body = serde_json::to_vec(
                &json!({"id": event, "type": kind, "created": now, "data": {"object": object}}),
            )
            .unwrap_or_default();
            let mut request = post_json(hook.url.clone(), &Value::Null);
            request.headers.insert(
                "stripe-signature".into(),
                format!(
                    "t={now},v1={}",
                    kit::code(&[&hook.id, &String::from_utf8_lossy(&body)], 32)
                ),
            );
            request.body = body;
            self.deliveries.insert(
                event.clone(),
                crate::payments::Delivery {
                    id: event.clone(),
                    webhook: hook.id.clone(),
                    payment: source.to_owned(),
                    url: hook.url.clone(),
                    status: "pending".into(),
                    code: 0,
                    tick: now,
                },
            );
            effects.push(ServiceEffect::Http {
                request,
                reply_token: format!("delivery:{event}"),
            });
        }
        effects
    }
    /// The issuer's answer, relayed by the network.
    pub fn authorization(&mut self, a: &AuthResult, now: u64) -> Vec<ServiceEffect> {
        let Some(p) = self.payments.get(&a.acquirer_ref).cloned() else {
            return vec![];
        };
        if p.status != "processing" {
            return vec![];
        }
        let manual = self
            .accounts
            .get(&p.account)
            .is_some_and(|x| x.capture == "manual");
        let pm = self.payments.get_mut(&p.id).unwrap();
        pm.network_ref = a.network_ref.clone();
        pm.outcome = a.message.clone();
        if !a.approved {
            pm.status = "failed".into();
            pm.decline_code = a.code.clone();
            let object = json!({"id": p.id, "object": "payment_intent", "amount": p.amount_cents, "decline_code": a.code, "message": a.message});
            return self.event(
                &p.account,
                "payment_intent.payment_failed",
                &p.id,
                object,
                now,
            );
        }
        pm.auth_code = a.auth_code.clone();
        if manual {
            pm.status = "requires_capture".into();
            let object = json!({"id": p.id, "object": "payment_intent", "amount": p.amount_cents, "status": "requires_capture"});
            return self.event(
                &p.account,
                "payment_intent.amount_capturable_updated",
                &p.id,
                object,
                now,
            );
        }
        self.capture(&p.id, now)
    }
    /// Capture an authorized payment: the network clears it at its cut-off.
    pub fn capture(&mut self, id: &str, now: u64) -> Vec<ServiceEffect> {
        let Some(p) = self.payments.get_mut(id) else {
            return vec![];
        };
        p.status = "succeeded".into();
        let body =
            json!({"network_ref": p.network_ref, "amount_cents": p.amount_cents, "item": p.id});
        let mut effects = vec![ServiceEffect::Http {
            request: post_json(format!("http://{}/capture", self.cardnet.host), &body),
            reply_token: format!("capture:{id}"),
        }];
        effects.extend(self.succeed(id, now));
        effects
    }
    pub fn settlement(&mut self, items: &[Clearing]) {
        for c in items {
            match c.kind.as_str() {
                "sale" => {
                    if let Some(p) = self.payments.get_mut(&c.acquirer_ref) {
                        p.settled = c.settlement_date.clone();
                        p.interchange_cents = c.interchange_cents + c.network_fee_cents;
                    }
                }
                "refund" => {
                    if let Some(r) = self.refunds.get_mut(&c.item) {
                        r.status = "succeeded".into();
                    }
                }
                _ => {}
            }
        }
    }
    /// Funds whose day has come become available, a reserve is held back, and accounts on
    /// automatic payouts are paid out.
    pub fn release_funds(&mut self, now: u64, effects: &mut Vec<ServiceEffect>) {
        let due: Vec<String> = self
            .balance_transactions
            .values()
            .filter(|t| t.status == "pending" && t.available_on <= now)
            .map(|t| t.id.clone())
            .collect();
        for id in due {
            let t = self.balance_transactions[&id].clone();
            self.balance_transactions.get_mut(&id).unwrap().status = "available".into();
            let Some(a) = self.accounts.get(&t.account).cloned() else {
                continue;
            };
            let reserve = if t.kind == "charge" && a.reserve_bps > 0 {
                rails::bps(t.net_cents, a.reserve_bps)
            } else {
                0
            };
            let acct = self.accounts.get_mut(&t.account).unwrap();
            acct.pending_cents -= t.net_cents;
            acct.available_cents += t.net_cents - reserve;
            acct.reserve_cents += reserve;
            if reserve > 0 {
                let release = now + a.reserve_days.max(1) * time::US_PER_DAY;
                self.balance_tx(
                    &t.account, "reserve", &t.id, -reserve, 0, "pending", now, release,
                );
                self.arm(release, now, "reserve", effects);
            }
        }
        let accounts: Vec<String> = self.accounts.keys().cloned().collect();
        for account in accounts {
            let a = &self.accounts[&account];
            if a.payout_schedule != "manual" && !a.payout_bank.is_empty() && a.available_cents > 0 {
                let amount = a.available_cents;
                let _ = self.payout(&account, amount, "automatic", now, effects);
            }
        }
    }
    pub fn release_reserves(&mut self, now: u64, effects: &mut Vec<ServiceEffect>) {
        let due: Vec<String> = self
            .balance_transactions
            .values()
            .filter(|t| t.kind == "reserve" && t.status == "pending" && t.available_on <= now)
            .map(|t| t.id.clone())
            .collect();
        for id in due {
            let t = self.balance_transactions[&id].clone();
            self.balance_transactions.get_mut(&id).unwrap().status = "available".into();
            self.balance_tx(
                &t.account,
                "reserve_release",
                &t.id,
                -t.amount_cents,
                0,
                "available",
                now,
                now,
            );
            if let Some(a) = self.accounts.get_mut(&t.account) {
                a.reserve_cents += t.amount_cents;
                a.available_cents -= t.amount_cents;
            }
        }
        let _ = effects;
    }
    /// An ACH credit to the business's bank account, originated under the sponsor bank.
    pub fn payout(
        &mut self,
        account: &str,
        amount: i64,
        method: &str,
        now: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<String, String> {
        let a = self
            .accounts
            .get(account)
            .cloned()
            .ok_or("no such account")?;
        if a.payout_bank.is_empty() {
            return Err("add a bank account for payouts first".into());
        }
        if self.operator.is_empty() || self.routing_number.is_empty() {
            return Err("payouts are not available in this world".into());
        }
        if amount <= 0 || amount > a.available_cents {
            return Err(format!(
                "you can pay out at most {}",
                signed(a.available_cents)
            ));
        }
        let id = format!("po-{}", self.take("payout"));
        let seq = self.take("trace");
        let trace = format!("{}{seq:07}", &self.routing_number[..8]);
        let arrival = time::next_business_day(time::day_of(now));
        let entry = AchEntry {
            trace: trace.clone(),
            direction: "credit".into(),
            sec: "CCD".into(),
            amount_cents: amount,
            company_name: self.brand.to_ascii_uppercase(),
            description: "TRANSFER".into(),
            origin_routing: self.routing_number.clone(),
            origin_account: format!("{:012}", 1),
            receiver_routing: a.payout_bank.routing_number.clone(),
            receiver_account: a.payout_bank.account_number.clone(),
            receiver_name: a.payout_bank.holder.clone(),
            addenda: format!("{id} {}", a.name),
            effective_date: time::date(arrival),
            ..Default::default()
        };
        let file = AchFile {
            routing: self.routing_number.clone(),
            entries: vec![entry],
        };
        effects.push(ServiceEffect::Http {
            request: post_json(format!("http://{}/ach/files", self.operator.host), &file),
            reply_token: format!("payout:{id}"),
        });
        let acct = self.accounts.get_mut(account).unwrap();
        acct.available_cents -= amount;
        acct.balance_cents -= amount;
        self.balance_tx(account, "payout", &id, -amount, 0, "available", now, now);
        self.payouts.insert(
            id.clone(),
            Payout {
                id: id.clone(),
                account: account.to_owned(),
                amount_cents: amount,
                status: "in_transit".into(),
                created: now,
                arrival_date: time::date(arrival),
                trace,
                bank_last4: rails::last4(&a.payout_bank.account_number),
                method: method.into(),
                ..Default::default()
            },
        );
        Ok(id)
    }
    fn payout_by_trace(&self, trace: &str) -> Option<String> {
        self.payouts
            .values()
            .find(|p| p.trace == trace)
            .map(|p| p.id.clone())
    }
    /// The operator's settlement of our payouts, and any returns of them.
    pub fn ach_delivery(&mut self, d: &AchDelivery, now: u64) -> Vec<ServiceEffect> {
        let mut effects = vec![];
        for trace in &d.settled {
            if let Some(id) = self.payout_by_trace(trace) {
                let p = self.payouts.get_mut(&id).unwrap();
                if p.status == "in_transit" {
                    p.status = "paid".into();
                    p.arrival_date = d.settlement_date.clone();
                    let (account, object) = (
                        p.account.clone(),
                        json!({"id": p.id, "object": "payout", "amount": p.amount_cents, "arrival_date": p.arrival_date, "status": "paid"}),
                    );
                    effects.extend(self.event(&account, "payout.paid", &id, object, now));
                }
            }
        }
        for e in d.receive.iter().filter(|e| e.is_return()) {
            if let Some(id) = self.payout_by_trace(&e.return_of) {
                let p = self.payouts[&id].clone();
                if p.status == "failed" {
                    continue;
                }
                let pm = self.payouts.get_mut(&id).unwrap();
                pm.status = "failed".into();
                pm.failure_code = e.return_code.clone();
                pm.failure_message = rails::return_reason(&e.return_code).into();
                if let Some(a) = self.accounts.get_mut(&p.account) {
                    a.available_cents += p.amount_cents;
                    a.balance_cents += p.amount_cents;
                }
                self.balance_tx(
                    &p.account,
                    "payout_failure",
                    &id,
                    p.amount_cents,
                    0,
                    "available",
                    now,
                    now,
                );
                let object = json!({"id": id, "object": "payout", "amount": p.amount_cents, "status": "failed", "failure_code": e.return_code});
                effects.extend(self.event(&p.account, "payout.failed", &id, object, now));
            }
        }
        effects
    }
    pub fn refund(
        &mut self,
        actor: &str,
        id: &str,
        amount_text: &str,
        now: u64,
    ) -> std::result::Result<(String, Vec<ServiceEffect>), String> {
        let account = self
            .account_of(actor)
            .map(|a| a.id.clone())
            .ok_or("no account")?;
        let p = self
            .payments
            .get(id)
            .filter(|p| p.account == account)
            .cloned()
            .ok_or("no such payment")?;
        if !matches!(p.status.as_str(), "succeeded" | "partially_refunded") {
            return Err(format!(
                "a {} payment cannot be refunded",
                p.status.replace('_', " ")
            ));
        }
        let left = p.amount_cents as i64 - p.refunded_cents;
        let amount = if amount_text.trim().is_empty() {
            left
        } else {
            rails::parse_money(amount_text)?
        };
        if amount <= 0 || amount > left {
            return Err(format!("you can refund at most {}", signed(left)));
        }
        let rid = format!("re-{}", self.take("refund"));
        let pm = self.payments.get_mut(id).unwrap();
        pm.refunded_cents += amount;
        pm.status = if pm.refunded_cents == pm.amount_cents as i64 {
            "refunded"
        } else {
            "partially_refunded"
        }
        .into();
        let a = self.accounts.get_mut(&account).unwrap();
        a.available_cents -= amount;
        a.balance_cents -= amount;
        self.balance_tx(&account, "refund", &rid, -amount, 0, "available", now, now);
        let mut effects = vec![];
        let status = if p.network_ref.is_empty() {
            "succeeded"
        } else {
            let body = json!({"network_ref": p.network_ref, "amount_cents": amount, "item": rid});
            effects.push(ServiceEffect::Http {
                request: post_json(format!("http://{}/refund", self.cardnet.host), &body),
                reply_token: format!("refund:{rid}"),
            });
            "pending"
        };
        self.refunds.insert(
            rid.clone(),
            Refund {
                id: rid.clone(),
                payment: id.to_owned(),
                amount_cents: amount,
                status: status.into(),
                created: now,
                actor: actor.to_owned(),
            },
        );
        let object = json!({"id": id, "object": "charge", "amount": p.amount_cents, "amount_refunded": p.refunded_cents + amount, "refund": rid});
        effects.extend(self.event(&account, "charge.refunded", id, object, now));
        Ok((rid, effects))
    }
    /// A chargeback lands: the amount and the fee leave the balance at once.
    pub fn dispute_opened(&mut self, d: &Dispute, now: u64) -> Vec<ServiceEffect> {
        let Some(p) = self.payments.get(&d.acquirer_ref).cloned() else {
            return vec![];
        };
        if self.disputes.values().any(|x| x.network_id == d.id) {
            return vec![];
        }
        let id = format!("dp-{}", self.take("dispute"));
        let reason = rails::dispute_reason(&d.reason_code)
            .map(|(n, _)| n)
            .unwrap_or("Dispute");
        self.disputes.insert(
            id.clone(),
            DisputeCase {
                id: id.clone(),
                network_id: d.id.clone(),
                payment: p.id.clone(),
                account: p.account.clone(),
                reason_code: d.reason_code.clone(),
                reason: reason.into(),
                amount_cents: d.amount_cents,
                fee_cents: DISPUTE_FEE_CENTS,
                status: "needs_response".into(),
                created: now,
                evidence_due: d.evidence_due,
                ..Default::default()
            },
        );
        let pm = self.payments.get_mut(&p.id).unwrap();
        pm.status = "disputed".into();
        pm.dispute = id.clone();
        if let Some(a) = self.accounts.get_mut(&p.account) {
            a.available_cents -= d.amount_cents + DISPUTE_FEE_CENTS;
            a.balance_cents -= d.amount_cents + DISPUTE_FEE_CENTS;
        }
        self.balance_tx(
            &p.account,
            "dispute",
            &id,
            -d.amount_cents,
            0,
            "available",
            now,
            now,
        );
        self.balance_tx(
            &p.account,
            "dispute_fee",
            &id,
            -DISPUTE_FEE_CENTS,
            0,
            "available",
            now,
            now,
        );
        let object = json!({"id": id, "object": "dispute", "charge": p.id, "amount": d.amount_cents, "reason": d.reason_code, "evidence_due_by": d.evidence_due, "status": "needs_response"});
        self.event(&p.account, "charge.dispute.created", &id, object, now)
    }
    pub fn submit_evidence(
        &mut self,
        actor: &str,
        id: &str,
        evidence: BTreeMap<String, String>,
        now: u64,
    ) -> std::result::Result<Vec<ServiceEffect>, String> {
        let account = self
            .account_of(actor)
            .map(|a| a.id.clone())
            .ok_or("no account")?;
        let d = self
            .disputes
            .get_mut(id)
            .filter(|d| d.account == account)
            .ok_or("no such dispute")?;
        if d.status != "needs_response" {
            return Err("this dispute is no longer accepting evidence".into());
        }
        if now > d.evidence_due {
            return Err("the deadline to respond has passed".into());
        }
        let evidence: BTreeMap<String, String> = evidence
            .into_iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .collect();
        if evidence.is_empty() {
            return Err("add at least one piece of evidence".into());
        }
        d.evidence = evidence.clone();
        d.status = "under_review".into();
        d.submitted_by = actor.to_owned();
        let body = json!({"evidence": evidence});
        Ok(vec![ServiceEffect::Http {
            request: post_json(
                format!(
                    "http://{}/disputes/{}/evidence",
                    self.cardnet.host, d.network_id
                ),
                &body,
            ),
            reply_token: format!("evidence:{id}"),
        }])
    }
    pub fn dispute_closed(&mut self, d: &Dispute, now: u64) -> Vec<ServiceEffect> {
        let Some(id) = self
            .disputes
            .values()
            .find(|x| x.network_id == d.id)
            .map(|x| x.id.clone())
        else {
            return vec![];
        };
        let case = self.disputes.get_mut(&id).unwrap();
        if case.status == "won" || case.status == "lost" {
            return vec![];
        }
        case.status = if d.outcome == "won" { "won" } else { "lost" }.into();
        case.decided = now;
        let case = case.clone();
        if case.status == "won" {
            if let Some(a) = self.accounts.get_mut(&case.account) {
                a.available_cents += case.amount_cents;
                a.balance_cents += case.amount_cents;
            }
            self.balance_tx(
                &case.account,
                "dispute_won",
                &id,
                case.amount_cents,
                0,
                "available",
                now,
                now,
            );
            if let Some(p) = self.payments.get_mut(&case.payment) {
                p.status = "succeeded".into();
            }
        }
        let object =
            json!({"id": id, "object": "dispute", "charge": case.payment, "status": case.status});
        self.event(&case.account, "charge.dispute.closed", &id, object, now)
    }
}

/// The new routes; `None` hands the request back to the dashboard.
pub(crate) fn handle(
    state: &mut Value,
    c: &ServiceContext,
    r: &HttpRequest,
) -> Result<Option<ServiceTransition>> {
    let path = web::path(r);
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let mut s: PaymentsState = web::load(state)?;
    let actor = c.actor.as_str();
    let done = |response: HttpResponse, effects: Vec<ServiceEffect>| {
        Ok(Some(ServiceTransition { response, effects }))
    };
    if r.method == "GET" {
        return match parts.as_slice() {
            ["balance"] => done(balance_page(&s, actor)?, vec![]),
            ["disputes"] => done(disputes_page(&s, actor)?, vec![]),
            ["disputes", id] => done(dispute_page(&s, actor, id)?, vec![]),
            ["settings", "payouts"] => done(bank_page(&s, actor)?, vec![]),
            ["api", "balance"] => match s.account_of(actor) {
                Some(a) => done(
                    HttpResponse::json(
                        200,
                        &json!({
                    "available_cents": a.available_cents, "pending_cents": a.pending_cents,
                    "reserve_cents": a.reserve_cents, "balance_cents": a.balance_cents}),
                    )?,
                    vec![],
                ),
                None => done(web::error(404, "no account")?, vec![]),
            },
            ["api", "payouts"] => {
                let id = s
                    .account_of(actor)
                    .map(|a| a.id.clone())
                    .unwrap_or_default();
                let mine: Vec<&Payout> = s.payouts.values().filter(|p| p.account == id).collect();
                done(HttpResponse::json(200, &mine)?, vec![])
            }
            _ => Ok(None),
        };
    }
    if r.method != "POST" {
        return Ok(None);
    }
    if parts.first() == Some(&"network") {
        let from = |p: &Peer| !p.node.is_empty() && p.node == c.source;
        let body: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
        let effects = match parts.as_slice() {
            ["network", "authorization"] if from(&s.cardnet) => {
                let a: AuthResult = serde_json::from_value(body).unwrap_or_default();
                s.authorization(&a, c.tick)
            }
            ["network", "settlement"] if from(&s.cardnet) => {
                let items: Vec<Clearing> = serde_json::from_value(body).unwrap_or_default();
                s.settlement(&items);
                vec![]
            }
            ["network", "disputes"] if from(&s.cardnet) => {
                let d: Dispute = serde_json::from_value(body).unwrap_or_default();
                s.dispute_opened(&d, c.tick)
            }
            ["network", "disputes", "outcome"] if from(&s.cardnet) => {
                let d: Dispute = serde_json::from_value(body).unwrap_or_default();
                s.dispute_closed(&d, c.tick)
            }
            ["network", "ach"] if from(&s.operator) => {
                let d: AchDelivery = serde_json::from_value(body).unwrap_or_default();
                s.ach_delivery(&d, c.tick)
            }
            _ => return done(web::error(403, "not a network participant")?, vec![]),
        };
        web::save(state, &s)?;
        return done(HttpResponse::json(200, &json!({"ok": true}))?, effects);
    }
    let b = web::body(r)?;
    let text = |k: &str| web::text(&b, k);
    let shell_back = |s: &PaymentsState, msg: &str, back: &str| {
        kit::refuse(&PaymentsService::shell(s, actor), r, msg, back)
    };
    let mut effects = vec![];
    let outcome: std::result::Result<(Value, String), String> = match parts.as_slice() {
        ["payments", id, "refund"] => {
            s.refund(actor, id, &text("amount"), c.tick)
                .map(|(rid, e)| {
                    effects = e;
                    (json!({"refund": rid}), format!("/payments/{id}"))
                })
        }
        ["payments", id, "capture"] => match s.payments.get(*id).filter(|p| {
            p.status == "requires_capture" && s.account_of(actor).is_some_and(|a| a.id == p.account)
        }) {
            Some(_) => {
                effects = s.capture(id, c.tick);
                Ok((json!({"payment": id}), format!("/payments/{id}")))
            }
            None => Err("only an authorized, uncaptured payment can be captured".into()),
        },
        ["payments", id, "cancel"] => match s
            .payments
            .get(*id)
            .filter(|p| {
                p.status == "requires_capture"
                    && s.account_of(actor).is_some_and(|a| a.id == p.account)
            })
            .cloned()
        {
            Some(p) => {
                s.payments.get_mut(*id).unwrap().status = "canceled".into();
                let body = json!({"network_ref": p.network_ref, "item": p.id});
                effects.push(ServiceEffect::Http {
                    request: post_json(format!("http://{}/reverse", s.cardnet.host), &body),
                    reply_token: format!("reverse:{id}"),
                });
                Ok((json!({"payment": id}), format!("/payments/{id}")))
            }
            None => Err("only an authorized, uncaptured payment can be canceled".into()),
        },
        ["disputes", id, "evidence"] => {
            let evidence: BTreeMap<String, String> = EVIDENCE
                .iter()
                .map(|(k, _)| ((*k).to_owned(), text(k)))
                .collect();
            s.submit_evidence(actor, id, evidence, c.tick).map(|e| {
                effects = e;
                (
                    json!({"dispute": id, "status": "under_review"}),
                    format!("/disputes/{id}"),
                )
            })
        }
        ["settings", "payouts"] => match s.account_of(actor).cloned() {
            Some(a) if a.owner == actor => {
                let routing = text("routing_number");
                let number: String = text("account_number")
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                if !rails::routing::valid(&routing) {
                    Err(format!("{routing} is not a valid routing number"))
                } else if number.len() < 4 || !number.chars().all(|c| c.is_ascii_digit()) {
                    Err("the account number must be digits".into())
                } else {
                    let holder = if text("holder").is_empty() {
                        a.name.clone()
                    } else {
                        text("holder")
                    };
                    s.accounts.get_mut(&a.id).unwrap().payout_bank = PayoutBank {
                        routing_number: routing,
                        account_number: number,
                        holder,
                    };
                    Ok((json!({"account": a.id}), "/balance".into()))
                }
            }
            Some(_) => Err("only the account owner can change where payouts go".into()),
            None => Err("activate payments first".into()),
        },
        ["payouts"] => match s.account_of(actor).map(|a| a.id.clone()) {
            Some(account) => rails::parse_money(&text("amount"))
                .and_then(|amount| s.payout(&account, amount, "manual", c.tick, &mut effects))
                .map(|id| (json!({"payout": id}), "/balance".into())),
            None => Err("activate payments first".into()),
        },
        _ => return Ok(None),
    };
    match outcome {
        Ok((value, next)) => {
            web::save(state, &s)?;
            let response = if submitted(r) {
                see_other(&next)
            } else {
                HttpResponse::json(200, &value)?
            };
            done(response, effects)
        }
        Err(e) => done(shell_back(&s, &e, &path)?, vec![]),
    }
}

pub(crate) fn on_effect(
    state: &mut Value,
    c: &ServiceContext,
    token: &str,
    result: &ServiceEffectResult,
) -> Result<Option<Vec<ServiceEffect>>> {
    let (name, arg) = token.rsplit_once(':').unwrap_or((token, ""));
    if !matches!(
        name,
        "available"
            | "reserve"
            | "authorize"
            | "payout"
            | "evidence"
            | "capture"
            | "refund"
            | "reverse"
    ) {
        return Ok(None);
    }
    let mut s: PaymentsState = web::load(state)?;
    let mut effects = vec![];
    let ok = match result {
        ServiceEffectResult::Http { result: Ok(r) } => (200..300).contains(&r.status),
        ServiceEffectResult::Http { .. } => false,
        ServiceEffectResult::Timer { .. } => true,
    };
    match (name, result) {
        ("available", ServiceEffectResult::Timer { .. }) => {
            s.armed.remove(&format!("{name}@{arg}"));
            s.release_funds(c.tick, &mut effects);
        }
        ("reserve", ServiceEffectResult::Timer { .. }) => {
            s.armed.remove(&format!("{name}@{arg}"));
            s.release_reserves(c.tick, &mut effects);
        }
        ("authorize", _) if !ok => {
            // The network never answered: the payment fails as an issuer timeout would.
            let a = AuthResult {
                acquirer_ref: arg.into(),
                code: "91".into(),
                message: rails::response_message("91").into(),
                ..Default::default()
            };
            effects = s.authorization(&a, c.tick);
        }
        ("payout", _) if !ok => {
            if let Some(p) = s
                .payouts
                .get(arg)
                .cloned()
                .filter(|p| p.status == "in_transit")
            {
                let pm = s.payouts.get_mut(arg).unwrap();
                pm.status = "failed".into();
                pm.failure_message = "The ACH operator refused the payout".into();
                if let Some(a) = s.accounts.get_mut(&p.account) {
                    a.available_cents += p.amount_cents;
                    a.balance_cents += p.amount_cents;
                }
            }
        }
        ("evidence", _) if !ok => {
            if let Some(d) = s.disputes.get_mut(arg) {
                d.status = "needs_response".into();
            }
        }
        _ => {}
    }
    web::save(state, &s)?;
    Ok(Some(effects))
}

fn head(title: &str, sub: &str) -> Html {
    div("head").child(
        div("")
            .child(el("h1").id("title").text(title))
            .child(el("p").class("sub").text(sub)),
    )
}
fn table(id: &str, heads: &[&str], rows: Vec<Html>) -> Html {
    el("table")
        .id(id)
        .child(el("tr").each(heads, |h| el("th").text(*h)))
        .children(rows)
}
fn chip(id: &str, status: &str) -> Html {
    span(match status {
        "paid" | "succeeded" | "won" | "available" => "badge good",
        "in_transit" | "pending" | "under_review" | "needs_response" | "processing"
        | "requires_capture" => "badge warn",
        _ => "badge bad",
    })
    .id(id)
    .text(status.replace('_', " "))
}

/// Under a payment: what can be done to it now.
pub(crate) fn payment_actions(s: &PaymentsState, p: &Payment) -> Html {
    let left = p.amount_cents as i64 - p.refunded_cents;
    div("card")
        .id("payment-actions")
        .child(
            el("p")
                .child(span("cap").text("Status "))
                .child(chip("payment-status", &p.status)),
        )
        .when(!p.network_ref.is_empty(), |n| {
            n.child(
                el("p")
                    .id("payment-network")
                    .class("muted mono")
                    .text(format!(
                        "Network ref {} · auth {} {}",
                        p.network_ref, p.auth_code, p.outcome
                    )),
            )
        })
        .when(!p.decline_code.is_empty(), |n| {
            n.child(el("p").id("payment-decline").text(format!(
                "Declined by the issuer: {} ({})",
                p.outcome, p.decline_code
            )))
        })
        .when(!p.settled.is_empty(), |n| {
            n.child(el("p").id("payment-settled").text(format!(
                "Settled {} · interchange and network fees {}",
                p.settled,
                signed(p.interchange_cents)
            )))
        })
        .when(p.refunded_cents > 0, |n| {
            n.child(
                el("p")
                    .id("payment-refunded")
                    .text(format!("Refunded {}", signed(p.refunded_cents))),
            )
        })
        .when(!p.dispute.is_empty(), |n| {
            n.child(link(
                "payment-dispute",
                format!("/disputes/{}", p.dispute),
                format!("Disputed: {}", p.dispute),
            ))
        })
        .when(
            matches!(p.status.as_str(), "succeeded" | "partially_refunded"),
            |n| {
                n.child(
                    form("refund", format!("/payments/{}/refund", p.id), "post")
                        .child(field_hint(
                            "refund-amount",
                            "amount",
                            "Refund amount",
                            "",
                            &format!("Up to {}; blank refunds it all", signed(left)),
                        ))
                        .child(button("refund-submit", "Refund")),
                )
            },
        )
        .when(p.status == "requires_capture", |n| {
            n.child(
                form("capture", format!("/payments/{}/capture", p.id), "post")
                    .child(button("capture-submit", "Capture")),
            )
            .child(
                form("cancel", format!("/payments/{}/cancel", p.id), "post")
                    .child(button("cancel-submit", "Cancel").class("quiet")),
            )
        })
        .attr("data-brand", s.brand.as_str())
}

fn balance_page(s: &PaymentsState, actor: &str) -> Result<HttpResponse> {
    let shell = PaymentsService::shell(s, actor);
    let Some(a) = s.account_of(actor) else {
        return PaymentsService::onboarding(s, actor);
    };
    let mut payouts: Vec<&Payout> = s.payouts.values().filter(|p| p.account == a.id).collect();
    payouts.sort_by(|x, y| {
        y.created
            .cmp(&x.created)
            .then_with(|| y.id.len().cmp(&x.id.len()))
            .then_with(|| y.id.cmp(&x.id))
    });
    let rows = payouts
        .iter()
        .map(|p| {
            el("tr")
                .id(format!("payout-{}", p.id))
                .child(el("td").child(span("mono").text(p.id.as_str())))
                .child(el("td").class("num").text(signed(p.amount_cents)))
                .child(el("td").text(format!("•••• {}", p.bank_last4)))
                .child(el("td").text(p.arrival_date.as_str()))
                .child(
                    el("td")
                        .child(chip(&format!("payout-{}-status", p.id), &p.status))
                        .when(!p.failure_code.is_empty(), |n| {
                            n.child(
                                span("muted")
                                    .text(format!(" {} {}", p.failure_code, p.failure_message)),
                            )
                        }),
                )
        })
        .collect();
    let mut history: Vec<&BalanceTx> = s
        .balance_transactions
        .values()
        .filter(|t| t.account == a.id)
        .collect();
    history.sort_by(|x, y| {
        y.created
            .cmp(&x.created)
            .then_with(|| y.id.len().cmp(&x.id.len()))
            .then_with(|| y.id.cmp(&x.id))
    });
    let hist = history
        .iter()
        .take(30)
        .map(|t| {
            el("tr")
                .id(format!("bt-{}", t.id))
                .child(el("td").text(t.kind.replace('_', " ")))
                .child(el("td").child(span("mono").text(t.source.as_str())))
                .child(el("td").class("num").text(signed(t.amount_cents)))
                .child(el("td").class("num").text(signed(t.fee_cents)))
                .child(el("td").class("num").text(signed(t.net_cents)))
                .child(el("td").child(chip(&format!("bt-{}-status", t.id), &t.status)))
                .child(el("td").text(time::stamp(t.available_on)))
        })
        .collect();
    let bank = if a.payout_bank.is_empty() {
        el("p")
            .id("payout-bank")
            .child(span("").text("No bank account yet. "))
            .child(link(
                "payout-bank-add",
                "/settings/payouts",
                "Add a bank account",
            ))
    } else {
        el("p")
            .id("payout-bank")
            .child(span("").text(format!(
                "Payouts go to {} •••• {} (routing {}) ",
                a.payout_bank.holder,
                rails::last4(&a.payout_bank.account_number),
                a.payout_bank.routing_number
            )))
            .child(link("payout-bank-change", "/settings/payouts", "Change"))
    };
    shell.page(
        "Balances",
        "nav-balance",
        vec![
            head(
                "Balances",
                &format!(
                    "Funds become available {} business days after a charge and are paid out {}.",
                    if a.payout_delay_days == 0 {
                        2
                    } else {
                        a.payout_delay_days
                    },
                    if a.payout_schedule == "manual" {
                        "when you ask"
                    } else {
                        "daily"
                    }
                ),
            ),
            div("stats")
                .child(stat("available", "Available", signed(a.available_cents)))
                .child(stat("pending", "Pending", signed(a.pending_cents)))
                .child(stat("reserve", "Reserved", signed(a.reserve_cents)))
                .child(stat("total", "Total balance", signed(a.balance_cents))),
            div("card").child(el("h2").text("Bank account")).child(bank),
            div("card")
                .child(el("h2").text("Payouts"))
                .child(if payouts.is_empty() {
                    el("p")
                        .id("payouts-empty")
                        .class("empty")
                        .text("No payouts yet.")
                } else {
                    table(
                        "payouts",
                        &["Payout", "Amount", "Bank", "Arrival", "Status"],
                        rows,
                    )
                })
                .child(
                    form("payout", "/payouts", "post")
                        .child(field("payout-amount", "amount", "Pay out now", ""))
                        .child(button("payout-submit", "Pay out")),
                ),
            div("card")
                .child(el("h2").text("Balance history"))
                .child(table(
                    "balance-history",
                    &[
                        "Type",
                        "Source",
                        "Amount",
                        "Fee",
                        "Net",
                        "Status",
                        "Available on",
                    ],
                    hist,
                )),
        ],
    )
}
fn bank_page(s: &PaymentsState, actor: &str) -> Result<HttpResponse> {
    let shell = PaymentsService::shell(s, actor);
    let Some(a) = s.account_of(actor) else {
        return PaymentsService::onboarding(s, actor);
    };
    shell.page(
        "Payout account",
        "nav-balance",
        vec![
            head("Payout account", "Where your balance is paid out, by ACH"),
            div("card").child(
                form("bank", "/settings/payouts", "post")
                    .child(field(
                        "bank-routing",
                        "routing_number",
                        "Routing number",
                        &a.payout_bank.routing_number,
                    ))
                    .child(field(
                        "bank-account",
                        "account_number",
                        "Account number",
                        &a.payout_bank.account_number,
                    ))
                    .child(field_hint(
                        "bank-holder",
                        "holder",
                        "Account holder",
                        &a.payout_bank.holder,
                        "The business name on the bank account",
                    ))
                    .child(button("bank-submit", "Save bank account")),
            ),
        ],
    )
}
fn disputes_page(s: &PaymentsState, actor: &str) -> Result<HttpResponse> {
    let shell = PaymentsService::shell(s, actor);
    let Some(a) = s.account_of(actor) else {
        return PaymentsService::onboarding(s, actor);
    };
    let list: Vec<&DisputeCase> = s.disputes.values().filter(|d| d.account == a.id).collect();
    let rows = list
        .iter()
        .map(|d| {
            el("tr")
                .child(el("td").child(link(
                    &format!("dispute-{}", d.id),
                    format!("/disputes/{}", d.id),
                    d.id.as_str(),
                )))
                .child(el("td").child(span("mono").text(d.payment.as_str())))
                .child(el("td").class("num").text(signed(d.amount_cents)))
                .child(el("td").text(format!("{} {}", d.reason_code, d.reason)))
                .child(el("td").text(time::stamp(d.evidence_due)))
                .child(el("td").child(chip(&format!("dispute-{}-status", d.id), &d.status)))
        })
        .collect();
    shell.page(
        "Disputes",
        "nav-disputes",
        vec![
            head("Disputes", "Chargebacks your customers' banks have filed"),
            div("card").child(if list.is_empty() {
                el("p")
                    .id("disputes-empty")
                    .class("empty")
                    .text("No disputes.")
            } else {
                table(
                    "disputes",
                    &[
                        "Dispute",
                        "Payment",
                        "Amount",
                        "Reason",
                        "Respond by",
                        "Status",
                    ],
                    rows,
                )
            }),
        ],
    )
}
fn dispute_page(s: &PaymentsState, actor: &str, id: &str) -> Result<HttpResponse> {
    let shell = PaymentsService::shell(s, actor);
    let Some(d) = s
        .disputes
        .get(id)
        .filter(|d| s.account_of(actor).is_some_and(|a| a.id == d.account))
    else {
        let mut r = shell.refused(&format!("There is no dispute {id}."), "/disputes")?;
        r.status = 404;
        return Ok(r);
    };
    let needed = rails::dispute_reason(&d.reason_code)
        .map(|(_, k)| k)
        .unwrap_or(&[]);
    let mut evidence = form("evidence", format!("/disputes/{id}/evidence"), "post");
    // What the reason calls for comes first, then the rest.
    let mut order: Vec<&(&str, &str)> = EVIDENCE
        .iter()
        .filter(|(k, _)| needed.contains(k))
        .collect();
    order.extend(EVIDENCE.iter().filter(|(k, _)| !needed.contains(k)));
    for (key, caption) in order {
        let hint = if needed.contains(key) {
            "Usually decisive for this reason"
        } else {
            "Optional"
        };
        evidence = evidence.child(
            kit::area(
                &format!("ev-{key}"),
                key,
                caption,
                d.evidence.get(*key).map(String::as_str).unwrap_or(""),
                2,
            )
            .child(el("p").class("hint").text(hint)),
        );
    }
    let p = s.payments.get(&d.payment);
    shell.page(
        &d.id,
        "nav-disputes",
        vec![
            head(
                &format!("{} disputed", signed(d.amount_cents)),
                &format!("Dispute {} on payment {}", d.id, d.payment),
            ),
            div("card")
                .id("dispute-facts")
                .child(
                    el("p")
                        .child(span("cap").text("Status "))
                        .child(chip("dispute-status", &d.status)),
                )
                .child(
                    el("p")
                        .id("dispute-reason")
                        .text(format!("Reason {}: {}", d.reason_code, d.reason)),
                )
                .child(
                    el("p")
                        .id("dispute-due")
                        .text(format!("Respond by {}", time::stamp(d.evidence_due))),
                )
                .child(
                    el("p")
                        .id("dispute-fee")
                        .text(format!("Dispute fee {}", signed(d.fee_cents))),
                )
                .maybe(p.map(|p| {
                    el("p").id("dispute-payment").text(format!(
                        "{} × {} to {} <{}>, card ending {}",
                        p.quantity, p.description, p.name, p.email, p.card_last4
                    ))
                })),
            if d.status == "needs_response" {
                div("card")
                    .child(el("h2").text("Submit evidence"))
                    .child(evidence.child(button("evidence-submit", "Submit evidence")))
            } else {
                div("card")
                    .id("evidence-submitted")
                    .child(el("h2").text("Evidence submitted"))
                    .child(el("ul").class("list").each(&d.evidence, |(k, v)| {
                        el("li").child(span("mono").text(format!("{k}: {v}")))
                    }))
            },
        ],
    )
}
