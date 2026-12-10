//! A pay-later provider: klarna.com and afterpay.com on the simulated internet. A buyer
//! chooses a plan at a merchant's checkout; the provider pays the merchant the whole amount
//! at once and collects it from the buyer's bank account in instalments.
//!
//! The provider holds no money of its own making. It has one account at a bank (`bank`) and
//! an origination agreement there, and it moves money only by ACH as itself
//! (`service:<instance>`): a credit to the merchant when a plan is approved, a debit of the
//! buyer's account for each instalment, a credit back to the buyer on a refund. It learns
//! what became of each entry by reading its entries back from the bank on a timer
//! (`GET /api/ach`), never by assuming: a debit the buyer's bank returns (R01 and the like)
//! makes the instalment `failed`.
//!
//! Where the numbers come from:
//! - **Four payments two weeks apart, the first at purchase** (both brands) and Klarna's
//!   **one payment 30 days on**: the brands' public plans, as third-party guides and search
//!   snippets describe them (read 2026-11-23).
//! - **Late fees**: Klarna "up to $7" per missed payment and Afterpay "up to $8", each with
//!   a total of at most 25% of the order: from search snippets of Klarna's Pay in 4
//!   agreement and of third-party guides to Afterpay's US fees. The seeds carry them
//!   (`late_fee_cents`, `late_fee_cap_bps`).
//! - **One retry of a failed payment**: a third-party guide says Klarna retries once. That
//!   the retry is three days later, and that the fee is charged at the second failure
//!   (the real terms count ten days from the due date), are designed.
//! - **Spending limits**: neither brand publishes one. The seeded $2,000 is designed, inside
//!   the range third-party guides give for an established Afterpay customer; a world sets a
//!   person's own (`customers.<actor>.limit_cents`).
//! - **Designed**: the $1 minimum order; no check of a linked bank account beyond its
//!   routing number's check digit; an instalment counts as `paid` two banking days after
//!   its debit settled, the time an R01 return has to arrive; the poll times.
//!
//! - **A refund that meets a debit on its way** is held until the debit is final (designed):
//!   the money goes back when the debit can no longer come back, and when the debit is
//!   returned the instalment is lowered by the refund and nothing is sent.
//! - **A merchant that does not send a refund's money back** (designed; the brands take
//!   refunds out of a merchant's next settlement and invoice what is left, which a single
//!   ACH credit per plan cannot do): after 30 days the merchant is in collections and gets
//!   no new plan; after 90 days the provider writes the amount off, bears the loss and
//!   stops reading its bank for it. Money that comes later still lowers the write-off.
//!
//! Timers: an instalment's debit is sent at its due tick (`due:<plan>:<n>`), a failed one
//! is retried once (`retry:<plan>:<n>`), and while an entry is not final or a merchant owes
//! a refund the provider reads its bank at 08:45, 13:15 and 17:15 on banking days
//! (`poll:<tick>`), after the operator's settlement windows. A plan a world seeds gets its
//! timers the first time anything reaches the provider: a request, a reply, or the
//! world's owner telling it to look (`wake`); a seeded payment already due is taken then.
//!
//! Routes. For the signed-in person: `/` (limit, bank account, plans), `/bank` (link a bank
//! account), `/plans/<id>` and `POST /plans/<id>/pay` (pay the next instalment now), `/how`,
//! `/checkout?merchant=&ref=&amount=&return=` and `POST /checkout` (`plan`), and the same
//! as JSON under `/api/account`, `/api/plans`, `/api/plans/<id>`. For a merchant's service
//! principal only: `GET /api/merchant/plans/<ref>`, `GET /api/merchant/account`,
//! `POST /api/merchant/refunds` (`ref`, `amount_cents`).
//!
//! Element ids: `brand`, `nav-home`, `nav-bank`, `nav-how`, `who`, `sim-note`; on `/`
//! `title`, `limit`, `available`, `owed`, `bank-status`, `bank-open`, `plans`,
//! `plan-<id>-open`, `plan-<id>-status`, `no-plans`; on `/bank` `bank-linked`, `link-bank`
//! (`link-routing`, `link-number`, `link-name`, `link-go`); on a plan `lead`, `plan-status`,
//! `plan-merchant`, `plan-total`, `plan-fee`, `plan-refunded`, `plan-held`, `inst-<n>-amount`,
//! `inst-<n>-due`, `inst-<n>-state`, `pay-now` (`pay-now-go`), `notice`; on the checkout
//! `checkout-merchant`, `checkout-amount`, `checkout-ref`, `checkout-available`,
//! `link-first` with `link-bank`, `plan-pay4` (`plan-pay4-go`), `plan-pay30`
//! (`plan-pay30-go`), `refused` (`refused-reason`, `checkout-back`), and once a plan exists
//! `approved`, `approved-plan`, `approved-first`, `approved-open`, `checkout-return`.
//!
//! Simulated money only: no real person, account, merchant or lender is involved, and
//! every page says so.
use cw_finance_rails::{bps, last4, money, parse_money, routing, time};
use cw_protocol::{HttpRequest, HttpResponse, PageTheme, Result};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_business::kit;
use cw_service_common as web;
use cw_service_common::html::{button, div, el, form, hidden, link, page, span, Document, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub struct BnplService;

const CSS: &str = include_str!("bnpl.css");
/// The looks the service draws. An absent `skin` follows the brand.
const SKINS: &[&str] = &["", "klarna", "afterpay"];
pub const PAY4: &str = "pay4";
pub const PAY30: &str = "pay30";
/// Minutes past midnight, on banking days, at which the provider reads its bank.
pub const POLLS: [u32; 3] = [8 * 60 + 45, 13 * 60 + 15, 17 * 60 + 15];
/// Days between the payments of a Pay in 4 plan, and until a Pay in 30 days plan is due.
pub const SPACING_DAYS: u64 = 14;
pub const PAY30_DAYS: u64 = 30;
/// Days after a failed debit until its one retry.
pub const RETRY_DAYS: u64 = 3;
/// Banking days after a debit settled until it can no longer come back.
pub const RETURN_WINDOW_DAYS: u32 = 2;
pub const MIN_ORDER_CENTS: i64 = 100;
/// Days a merchant may owe a refund's money before it is in collections, and before the
/// provider writes it off.
pub const COLLECTIONS_DAYS: u64 = 30;
pub const WRITE_OFF_DAYS: u64 = 90;

fn is_zero(v: &i64) -> bool {
    *v == 0
}

/// The provider's own account: where it pays from and collects to, and what a merchant
/// needs to send money back to it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Bank {
    pub host: String,
    pub account: String,
    pub routing: String,
    pub number: String,
    pub holder: String,
}
/// A shop the provider pays. `principal` is the service that may ask about its plans.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Merchant {
    pub name: String,
    pub principal: String,
    pub routing: String,
    pub account_number: String,
    pub holder: String,
    /// What the merchant still has to send back for refunds, in all and by `ref`.
    #[serde(skip_serializing_if = "is_zero")]
    pub owed_cents: i64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub refunds: BTreeMap<String, i64>,
    #[serde(skip_serializing_if = "is_zero")]
    pub received_cents: i64,
    /// When each `ref` first owed money, a tick.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub owed_since: BTreeMap<String, u64>,
    /// A refund's money is more than 30 days late: no new plan at this merchant.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub collections: bool,
    /// What the provider gave up waiting for, in all and by `ref`.
    #[serde(skip_serializing_if = "is_zero")]
    pub written_off_cents: i64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub written_off: BTreeMap<String, i64>,
}
/// A bank account a buyer linked.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Linked {
    pub routing: String,
    pub account_number: String,
    pub holder: String,
}
impl Linked {
    pub fn is_empty(&self) -> bool {
        self.account_number.is_empty()
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Customer {
    /// This person's spending limit; 0 is the brand's default.
    #[serde(skip_serializing_if = "is_zero")]
    pub limit_cents: i64,
    #[serde(skip_serializing_if = "Linked::is_empty")]
    pub bank: Linked,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Instalment {
    pub n: u32,
    /// What is owed for it now: a refund lowers it, to nothing when it is `cancelled`.
    pub amount_cents: i64,
    pub due: u64,
    pub due_date: String,
    /// `scheduled`, `processing` (a debit is on its way), `paid`, `failed`, `cancelled`.
    pub state: String,
    /// Debits sent for it so far.
    pub attempts: u32,
    /// The latest debit, a key of `entries`.
    pub entry: String,
    pub paid_at: u64,
    pub fee_charged: bool,
    /// Why the last debit failed.
    pub reason: String,
    /// A refund that met this instalment while its debit was on its way: sent back when
    /// the debit is final, taken off the instalment when the debit is returned.
    #[serde(skip_serializing_if = "is_zero")]
    pub held_cents: i64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Plan {
    pub id: String,
    pub buyer: String,
    pub merchant: String,
    /// The merchant's own code for the payment.
    #[serde(rename = "ref")]
    pub reference: String,
    pub kind: String,
    pub amount_cents: i64,
    pub created: u64,
    /// `active`, `completed`, `overdue`, `refunded` (all of it went back) or `cancelled`
    /// (the merchant could not be paid).
    pub status: String,
    pub instalments: Vec<Instalment>,
    /// Late fees charged, and how much of them the buyer has paid.
    pub late_fee_cents: i64,
    pub late_fee_paid_cents: i64,
    /// Refunds the merchant asked for, and the part of them sent back to the buyer.
    pub refunded_cents: i64,
    pub returned_cents: i64,
    /// The credit to the merchant, a key of `entries`, and its state as the bank has it:
    /// `requested`, `scheduled`, `sent`, `settled`, `returned` or `refused`.
    pub payout: String,
    pub payout_status: String,
    pub return_url: String,
}
impl Plan {
    fn fee_owed(&self) -> i64 {
        self.late_fee_cents - self.late_fee_paid_cents
    }
    fn outstanding(&self) -> i64 {
        self.instalments
            .iter()
            .filter(|i| matches!(i.state.as_str(), "scheduled" | "processing" | "failed"))
            .map(|i| i.amount_cents - i.held_cents)
            .sum()
    }
    fn held(&self) -> i64 {
        self.instalments.iter().map(|i| i.held_cents).sum()
    }
    fn paid(&self) -> i64 {
        self.instalments
            .iter()
            .filter(|i| i.state == "paid")
            .map(|i| i.amount_cents)
            .sum()
    }
    /// The instalment "Pay now" would take.
    fn next_due(&self) -> Option<&Instalment> {
        self.instalments
            .iter()
            .find(|i| matches!(i.state.as_str(), "scheduled" | "failed") && i.amount_cents > 0)
    }
}
/// One ACH entry the provider asked its bank to send.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Entry {
    pub id: String,
    /// `payout` (to the merchant), `instalment` (from the buyer) or `refund` (to the buyer).
    pub purpose: String,
    pub plan: String,
    /// The instalment a debit is for; 0 for a late fee alone.
    pub n: u32,
    pub direction: String,
    pub amount_cents: i64,
    /// The part of a debit that is late fees.
    pub fee_cents: i64,
    pub memo: String,
    pub created: u64,
    /// The bank's id and trace for it, once the bank took it.
    pub ach: String,
    pub trace: String,
    pub effective_date: String,
    /// `requested`, then the bank's `scheduled`, `sent`, `settled` or `returned`;
    /// `refused` when the bank would not take it.
    pub status: String,
    pub return_code: String,
    pub reason: String,
    pub settled: u64,
    /// Nothing more can happen to it.
    pub done: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BnplState {
    pub brand: String,
    pub tagline: String,
    pub skin: String,
    pub theme: PageTheme,
    pub bank: Bank,
    /// The plans the brand offers: `pay4`, `pay30`.
    pub offers: Vec<String>,
    pub default_limit_cents: i64,
    pub late_fee_cents: i64,
    /// The most late fees one plan can carry, in basis points of its amount.
    pub late_fee_cap_bps: i64,
    pub merchants: BTreeMap<String, Merchant>,
    pub customers: BTreeMap<String, Customer>,
    pub plans: BTreeMap<String, Plan>,
    pub entries: BTreeMap<String, Entry>,
    /// Lines of the bank feed already counted against what a merchant owes.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub seen_feed: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub armed: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub next: BTreeMap<String, u64>,
}

fn post_json(url: String, body: &impl Serialize) -> HttpRequest {
    let mut r = HttpRequest::get(url);
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(body).unwrap_or_default();
    r
}
pub fn plan_name(kind: &str) -> &'static str {
    match kind {
        PAY4 => "Pay in 4",
        PAY30 => "Pay in 30 days",
        _ => "Pay later",
    }
}
/// The payments of a plan of `amount` taken at `now`: equal, the remainder on the last.
pub fn schedule(kind: &str, amount: i64, now: u64) -> Vec<Instalment> {
    let (count, gap): (i64, u64) = if kind == PAY30 {
        (1, PAY30_DAYS)
    } else {
        (4, SPACING_DAYS)
    };
    let each = amount / count;
    (0..count)
        .map(|k| {
            let due = if kind == PAY30 {
                now + gap * time::US_PER_DAY
            } else {
                now + k as u64 * gap * time::US_PER_DAY
            };
            Instalment {
                n: k as u32 + 1,
                amount_cents: if k == count - 1 {
                    amount - each * (count - 1)
                } else {
                    each
                },
                due,
                due_date: time::date_of(due),
                state: "scheduled".into(),
                ..Default::default()
            }
        })
        .collect()
}
/// The `ref` a merchant's credit names in the bank's memo (`… REFUND <ref> trace …`).
fn refund_ref(memo: &str) -> Option<String> {
    let head = memo.split(" trace ").next().unwrap_or(memo);
    let at = head.rfind("REFUND ")?;
    let found = head[at + 7..].trim();
    (!found.is_empty()).then(|| found.to_owned())
}

impl BnplState {
    pub fn skin(&self) -> &str {
        match self.skin.as_str() {
            "" if self.brand.to_ascii_lowercase().contains("afterpay") => "afterpay",
            "" => "klarna",
            named => named,
        }
    }
    fn take(&mut self, counter: &str) -> u64 {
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
    fn pending(&self) -> bool {
        self.entries.values().any(|e| !e.done) || self.merchants.values().any(|m| m.owed_cents > 0)
    }
    fn arm_poll(&mut self, now: u64, effects: &mut Vec<ServiceEffect>) {
        if self.pending() && !self.bank.host.is_empty() {
            self.arm(time::next_at(now, &POLLS, true), now, "poll", effects);
        }
    }
    /// Timers for what the state holds and nothing has armed: a seeded plan's payments
    /// (one already due is taken now), a seeded retry, and the reading of the bank.
    pub fn wake(&mut self, now: u64, effects: &mut Vec<ServiceEffect>) {
        let mut due = vec![];
        // A plan whose merchant credit the bank has not answered yet waits for the answer:
        // the first payment is taken only once the shop can be paid.
        let live = |p: &&Plan| p.status != "cancelled" && p.payout_status != "requested";
        for p in self.plans.values().filter(live) {
            for i in p.instalments.iter().filter(|i| i.amount_cents > 0) {
                let kind = match i.state.as_str() {
                    "scheduled" => "due",
                    "failed" if i.attempts == 1 => "retry",
                    _ => continue,
                };
                let at = if kind == "due" {
                    i.due.max(now)
                } else {
                    now + RETRY_DAYS * time::US_PER_DAY
                };
                due.push((format!("{kind}:{}:{}", p.id, i.n), at));
            }
        }
        for (token, at) in due {
            if self.armed.insert(token.clone()) {
                effects.push(ServiceEffect::Schedule {
                    delay_us: at - now,
                    token,
                    data: Value::Null,
                });
            }
        }
        self.arm_poll(now, effects);
    }
    /// What a late refund costs a merchant, then the provider: collections at 30 days,
    /// a write-off at 90. Called after a reading of the bank found the money missing.
    fn age(&mut self, now: u64) {
        for m in self.merchants.values_mut() {
            let late: Vec<(String, u64)> = m
                .refunds
                .iter()
                .filter(|(_, owed)| **owed > 0)
                .map(|(r, _)| {
                    (
                        r.clone(),
                        now.saturating_sub(*m.owed_since.get(r).unwrap_or(&now)),
                    )
                })
                .collect();
            for (reference, age) in late {
                if age >= WRITE_OFF_DAYS * time::US_PER_DAY {
                    let owed = m.refunds.remove(&reference).unwrap_or(0);
                    m.owed_since.remove(&reference);
                    m.owed_cents -= owed;
                    m.written_off_cents += owed;
                    *m.written_off.entry(reference).or_default() += owed;
                    m.collections = true;
                } else if age >= COLLECTIONS_DAYS * time::US_PER_DAY {
                    m.collections = true;
                }
            }
            if m.owed_cents <= 0 && m.written_off_cents <= 0 {
                m.collections = false;
            }
        }
    }
    pub fn limit_of(&self, actor: &str) -> i64 {
        match self.customers.get(actor).map(|c| c.limit_cents) {
            Some(own) if own > 0 => own,
            _ => self.default_limit_cents,
        }
    }
    pub fn owed_by(&self, actor: &str) -> i64 {
        self.plans
            .values()
            .filter(|p| p.buyer == actor)
            .map(|p| p.outstanding() + p.fee_owed())
            .sum()
    }
    pub fn available(&self, actor: &str) -> i64 {
        let used: i64 = self
            .plans
            .values()
            .filter(|p| p.buyer == actor)
            .map(Plan::outstanding)
            .sum();
        (self.limit_of(actor) - used).max(0)
    }
    /// Whether a missed payment keeps this person from a new plan.
    pub fn blocked(&self, actor: &str) -> bool {
        self.plans.values().any(|p| {
            p.buyer == actor
                && (p.fee_owed() > 0 || p.instalments.iter().any(|i| i.state == "failed"))
        })
    }
    fn linked(&self, actor: &str) -> Linked {
        self.customers
            .get(actor)
            .map(|c| c.bank.clone())
            .unwrap_or_default()
    }
    pub fn plan_by_ref(&self, merchant: &str, reference: &str) -> Option<&Plan> {
        self.plans
            .values()
            .find(|p| p.merchant == merchant && p.reference == reference)
    }
    fn merchant_of(&self, principal: &str) -> Option<String> {
        self.merchants
            .iter()
            .find(|(_, m)| !m.principal.is_empty() && m.principal == principal)
            .map(|(id, _)| id.clone())
    }
    fn fee_in_flight(&self, plan: &str) -> i64 {
        self.entries
            .values()
            .filter(|e| e.plan == plan && !e.done)
            .map(|e| e.fee_cents)
            .sum()
    }
    pub fn link(
        &mut self,
        actor: &str,
        routing_number: &str,
        number: &str,
        holder: &str,
    ) -> std::result::Result<Value, String> {
        let routing_number = routing_number.trim();
        if !routing::valid(routing_number) {
            return Err(format!("{routing_number:?} is not a valid routing number"));
        }
        let digits: String = number.chars().filter(|c| !c.is_whitespace()).collect();
        if digits.len() < 4 || digits.len() > 17 || !digits.chars().all(|c| c.is_ascii_digit()) {
            return Err("the account number must be 4 to 17 digits".into());
        }
        if holder.trim().is_empty() {
            return Err("the name on the account is required".into());
        }
        let linked = Linked {
            routing: routing_number.to_owned(),
            account_number: digits,
            holder: holder.trim().to_owned(),
        };
        self.customers.entry(actor.to_owned()).or_default().bank = linked.clone();
        Ok(
            json!({"routing": linked.routing, "last4": last4(&linked.account_number),
                  "holder": linked.holder}),
        )
    }
    /// Asks the bank to send one entry, as the provider itself.
    #[allow(clippy::too_many_arguments)]
    fn send(
        &mut self,
        purpose: &str,
        plan: &str,
        n: u32,
        direction: &str,
        to: &Linked,
        amount: i64,
        fee: i64,
        description: &str,
        memo: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> String {
        let id = format!("E-{}", self.take("entry"));
        self.entries.insert(
            id.clone(),
            Entry {
                id: id.clone(),
                purpose: purpose.into(),
                plan: plan.into(),
                n,
                direction: direction.into(),
                amount_cents: amount,
                fee_cents: fee,
                memo: memo.into(),
                created: tick,
                status: "requested".into(),
                ..Default::default()
            },
        );
        effects.push(ServiceEffect::HttpAsService {
            request: post_json(
                format!("http://{}/api/ach", self.bank.host),
                &json!({"account": self.bank.account, "direction": direction,
                        "routing": to.routing, "account_number": to.account_number,
                        "name": to.holder, "amount_cents": amount,
                        "description": description, "memo": memo}),
            ),
            reply_token: format!("pay:{id}"),
        });
        self.arm_poll(tick, effects);
        id
    }
    fn description(&self) -> String {
        self.brand
            .to_ascii_uppercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(10)
            .collect()
    }
    /// Why this person cannot take a plan of `amount` at `merchant` under `reference`.
    pub fn refusal(
        &self,
        actor: &str,
        merchant: &str,
        reference: &str,
        amount: i64,
    ) -> Option<String> {
        if !self.merchants.contains_key(merchant) {
            return Some(format!(
                "{} does not know the merchant {merchant:?}",
                self.brand
            ));
        }
        if reference.trim().is_empty() || reference.len() > 64 {
            return Some("the merchant did not say which payment this is".into());
        }
        if amount < MIN_ORDER_CENTS {
            return Some(format!(
                "the amount must be at least {}",
                money(MIN_ORDER_CENTS)
            ));
        }
        if self.bank.host.is_empty() {
            return Some(format!("{} cannot pay merchants here", self.brand));
        }
        if self.merchants[merchant].collections {
            return Some(format!(
                "{} is not starting new plans at {} now",
                self.brand, self.merchants[merchant].name
            ));
        }
        if self.plan_by_ref(merchant, reference).is_some() {
            return Some("conflict: this payment already has a plan".into());
        }
        if self.blocked(actor) {
            return Some("you have a missed payment; pay it before you start a new plan".into());
        }
        let available = self.available(actor);
        if amount > available {
            return Some(format!(
                "{} is over what you can spend now, {}",
                money(amount),
                money(available)
            ));
        }
        None
    }
    /// A plan is approved: the merchant is paid in full, and each payment waits for its day.
    /// The first payment of a Pay in 4 is taken as soon as the bank has taken the
    /// merchant's credit (see `answered`), so a shop that cannot be paid costs the buyer
    /// nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn approve(
        &mut self,
        actor: &str,
        merchant: &str,
        reference: &str,
        amount: i64,
        kind: &str,
        return_url: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<String, String> {
        if !self.offers.iter().any(|o| o == kind) {
            return Err(format!("{} does not offer the plan {kind:?}", self.brand));
        }
        if let Some(why) = self.refusal(actor, merchant, reference, amount) {
            return Err(why);
        }
        if self.linked(actor).is_empty() {
            return Err("link a bank account first".into());
        }
        let m = self.merchants[merchant].clone();
        let id = format!("PL-{}", self.take("plan"));
        let instalments = schedule(kind, amount, tick);
        let description = self.description();
        let payout = self.send(
            "payout",
            &id,
            0,
            "credit",
            &Linked {
                routing: m.routing.clone(),
                account_number: m.account_number.clone(),
                holder: m.holder.clone(),
            },
            amount,
            0,
            &description,
            reference,
            tick,
            effects,
        );
        for i in &instalments {
            if i.due > tick {
                let token = format!("due:{id}:{}", i.n);
                self.armed.insert(token.clone());
                effects.push(ServiceEffect::Schedule {
                    delay_us: i.due - tick,
                    token,
                    data: Value::Null,
                });
            }
        }
        self.plans.insert(
            id.clone(),
            Plan {
                id: id.clone(),
                buyer: actor.to_owned(),
                merchant: merchant.to_owned(),
                reference: reference.to_owned(),
                kind: kind.to_owned(),
                amount_cents: amount,
                created: tick,
                status: "active".into(),
                instalments,
                payout,
                payout_status: "requested".into(),
                return_url: if return_url.starts_with("http://") {
                    return_url.to_owned()
                } else {
                    String::new()
                },
                ..Default::default()
            },
        );
        Ok(id)
    }
    /// Sends the debit for instalment `n` (0: late fees alone), with the late fees owed
    /// when the buyer asked to pay.
    fn collect(
        &mut self,
        plan_id: &str,
        n: u32,
        with_fee: bool,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<String, String> {
        let plan = self.plans.get(plan_id).ok_or("no such plan")?.clone();
        let bank = self.linked(&plan.buyer);
        if bank.is_empty() {
            return Err("link a bank account first".into());
        }
        let at = plan.instalments.iter().position(|i| i.n == n);
        let principal = at.map_or(0, |at| plan.instalments[at].amount_cents);
        let fee = if with_fee {
            (plan.fee_owed() - self.fee_in_flight(plan_id)).max(0)
        } else {
            0
        };
        if principal + fee <= 0 {
            return Err("nothing is due on this plan".into());
        }
        let merchant = self
            .merchants
            .get(&plan.merchant)
            .map(|m| m.name.clone())
            .unwrap_or_default();
        let memo = match at {
            Some(_) => format!("{plan_id} {n}/{} {merchant}", plan.instalments.len()),
            None => format!("{plan_id} late fee"),
        };
        let description = self.description();
        let id = self.send(
            "instalment",
            plan_id,
            n,
            "debit",
            &bank,
            principal + fee,
            fee,
            &description,
            memo.trim(),
            tick,
            effects,
        );
        if let Some(at) = at {
            let i = &mut self.plans.get_mut(plan_id).unwrap().instalments[at];
            i.state = "processing".into();
            i.attempts += 1;
            i.entry = id.clone();
            i.reason.clear();
        }
        self.restate(plan_id);
        Ok(id)
    }
    /// "Pay now": the buyer's next instalment, and any late fees, at once.
    pub fn pay_now(
        &mut self,
        actor: &str,
        plan_id: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Value, String> {
        let plan = match self.plans.get(plan_id) {
            Some(p) if p.buyer == actor => p.clone(),
            _ => return Err("plan unavailable".into()),
        };
        let n = plan.next_due().map_or(0, |i| i.n);
        let id = self.collect(plan_id, n, true, tick, effects)?;
        let e = &self.entries[&id];
        Ok(
            json!({"plan": plan_id, "instalment": n, "amount_cents": e.amount_cents,
                  "fee_cents": e.fee_cents, "entry": id}),
        )
    }
    /// Takes `amount` off what the buyer owes, newest instalment first, and sends back what
    /// of it the buyer had already paid.
    pub fn refund(
        &mut self,
        plan_id: &str,
        amount: i64,
        merchant_owes: bool,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Value, String> {
        let plan = self.plans.get(plan_id).ok_or("no such plan")?.clone();
        if amount <= 0 {
            return Err("a refund must be for a positive amount".into());
        }
        let refundable = plan.amount_cents - plan.refunded_cents;
        if amount > refundable {
            return Err(format!(
                "{} is more than the {} left to refund on this plan",
                money(amount),
                money(refundable)
            ));
        }
        let mut left = amount;
        let held;
        {
            let p = self.plans.get_mut(plan_id).unwrap();
            for i in p.instalments.iter_mut().rev() {
                if left == 0 || !matches!(i.state.as_str(), "scheduled" | "failed") {
                    continue;
                }
                let cut = left.min(i.amount_cents);
                i.amount_cents -= cut;
                left -= cut;
                if i.amount_cents == 0 {
                    i.state = "cancelled".into();
                }
            }
            let cancelled = amount - left;
            // A debit on its way is neither owed nor paid yet: the refund waits for it.
            for i in p.instalments.iter_mut().rev() {
                if left == 0 || i.state != "processing" {
                    continue;
                }
                let hold = left.min(i.amount_cents - i.held_cents);
                i.held_cents += hold;
                left -= hold;
            }
            held = amount - cancelled - left;
            p.refunded_cents += amount;
            p.returned_cents += left;
        }
        let cancelled = amount - left - held;
        let mut entry = Value::Null;
        if left > 0 {
            let bank = self.linked(&plan.buyer);
            let memo = format!("{plan_id} {}", plan.reference);
            entry = json!(self.send(
                "refund", plan_id, 0, "credit", &bank, left, 0, "REFUND", &memo, tick, effects,
            ));
        }
        let mut owed = 0;
        if merchant_owes {
            if let Some(m) = self.merchants.get_mut(&plan.merchant) {
                m.owed_cents += amount;
                m.owed_since.entry(plan.reference.clone()).or_insert(tick);
                let by_ref = m.refunds.entry(plan.reference.clone()).or_default();
                *by_ref += amount;
                owed = *by_ref;
            }
            self.arm_poll(tick, effects);
        }
        self.restate(plan_id);
        Ok(json!({
            "ref": plan.reference, "plan": plan_id, "refund_cents": amount,
            "cancelled_cents": cancelled, "returned_cents": left, "held_cents": held,
            "return_entry": entry,
            "owed_by_merchant_cents": owed, "status": self.plans[plan_id].status,
            "memo": format!("REFUND {}", plan.reference),
            "pay_to": {"routing": self.bank.routing, "account_number": self.bank.number,
                       "holder": self.bank.holder},
        }))
    }
    /// A plan's status follows from its instalments and fees.
    fn restate(&mut self, plan_id: &str) {
        let Some(p) = self.plans.get_mut(plan_id) else {
            return;
        };
        if p.status == "cancelled" {
            return;
        }
        let open = p
            .instalments
            .iter()
            .any(|i| matches!(i.state.as_str(), "scheduled" | "processing" | "failed"));
        let missed = p
            .instalments
            .iter()
            .any(|i| i.state == "failed" && i.attempts >= 2);
        p.status = if !open && p.fee_owed() <= 0 {
            if p.refunded_cents >= p.amount_cents {
                "refunded"
            } else {
                "completed"
            }
        } else if missed || p.fee_owed() > 0 {
            "overdue"
        } else {
            "active"
        }
        .into();
    }
    /// An entry did not go through: refused by the bank, or returned.
    fn failed(&mut self, entry: &str, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let Some(e) = self.entries.get(entry).cloned() else {
            return;
        };
        let Some(plan) = self.plans.get(&e.plan).cloned() else {
            return;
        };
        match e.purpose.as_str() {
            "instalment" => {
                let (fee, cap) = (
                    self.late_fee_cents,
                    bps(plan.amount_cents, self.late_fee_cap_bps),
                );
                let p = self.plans.get_mut(&e.plan).unwrap();
                let charged = p.late_fee_cents;
                if let Some(i) = p
                    .instalments
                    .iter_mut()
                    .find(|i| i.n == e.n && i.entry == e.id)
                {
                    i.state = "failed".into();
                    i.reason = if e.return_code.is_empty() {
                        e.reason.clone()
                    } else {
                        format!("{} {}", e.return_code, e.reason)
                    };
                    // The debit a refund waited for never took the money: the refund
                    // comes off the instalment and nothing is sent.
                    i.amount_cents -= std::mem::take(&mut i.held_cents);
                    if i.amount_cents <= 0 {
                        i.amount_cents = 0;
                        i.state = "cancelled".into();
                    } else if i.attempts <= 1 {
                        let token = format!("retry:{}:{}", e.plan, e.n);
                        self.armed.insert(token.clone());
                        effects.push(ServiceEffect::Schedule {
                            delay_us: RETRY_DAYS * time::US_PER_DAY,
                            token,
                            data: Value::Null,
                        });
                    } else if !i.fee_charged {
                        i.fee_charged = true;
                        p.late_fee_cents += fee.min(cap - charged).max(0);
                    }
                }
            }
            "payout" => {
                // The merchant was not paid, so the buyer owes nothing: what is unpaid is
                // cancelled and what was taken goes back.
                self.plans.get_mut(&e.plan).unwrap().payout_status = e.status.clone();
                let left = plan.amount_cents - plan.refunded_cents;
                if left > 0 {
                    let _ = self.refund(&e.plan, left, false, tick, effects);
                }
                self.plans.get_mut(&e.plan).unwrap().status = "cancelled".into();
            }
            _ => {}
        }
        self.restate(&e.plan);
    }
    /// A debit can no longer come back: the instalment is paid.
    fn paid(&mut self, entry: &str, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let Some(e) = self.entries.get(entry).cloned() else {
            return;
        };
        if e.purpose != "instalment" {
            return;
        }
        let mut back = 0;
        if let Some(p) = self.plans.get_mut(&e.plan) {
            p.late_fee_paid_cents += e.fee_cents;
            if let Some(i) = p
                .instalments
                .iter_mut()
                .find(|i| i.n == e.n && i.entry == e.id)
            {
                i.state = "paid".into();
                i.paid_at = tick;
                back = std::mem::take(&mut i.held_cents);
            }
            p.returned_cents += back;
        }
        if back > 0 {
            // The refund that waited for this debit goes back now.
            let plan = self.plans[&e.plan].clone();
            let bank = self.linked(&plan.buyer);
            let memo = format!("{} {}", plan.id, plan.reference);
            self.send(
                "refund", &plan.id, 0, "credit", &bank, back, 0, "REFUND", &memo, tick, effects,
            );
        }
        self.restate(&e.plan);
    }
    /// The bank's answer to an entry the provider asked it to send.
    fn answered(
        &mut self,
        entry: &str,
        ok: bool,
        body: &Value,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) {
        let Some(e) = self.entries.get_mut(entry) else {
            return;
        };
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        if ok {
            e.ach = text(&body["id"]);
            e.trace = text(&body["entry"]["trace"]);
            e.effective_date = text(&body["entry"]["effective_date"]);
            e.status = text(&body["status"]);
            if e.purpose == "payout" {
                let (plan, status) = (e.plan.clone(), e.status.clone());
                let mut due_now = None;
                if let Some(p) = self.plans.get_mut(&plan) {
                    p.payout_status = status;
                    due_now = p
                        .instalments
                        .iter()
                        .find(|i| i.state == "scheduled" && i.due <= p.created)
                        .map(|i| i.n);
                }
                if let Some(n) = due_now {
                    let _ = self.collect(&plan, n, false, tick, effects);
                }
            }
            self.arm_poll(tick, effects);
        } else {
            e.status = "refused".into();
            e.reason = text(&body["error"]);
            e.done = true;
            self.failed(entry, tick, effects);
        }
    }
    /// The provider's entries as its bank has them now.
    fn read_entries(&mut self, records: &Value, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let empty = vec![];
        let records = records.as_array().unwrap_or(&empty);
        let open: Vec<String> = self
            .entries
            .values()
            .filter(|e| !e.done && !e.ach.is_empty())
            .map(|e| e.id.clone())
            .collect();
        for id in open {
            let ach = self.entries[&id].ach.clone();
            let Some(rec) = records.iter().find(|r| r["id"] == ach.as_str()) else {
                continue;
            };
            let status = rec["status"].as_str().unwrap_or_default().to_owned();
            let e = self.entries.get_mut(&id).unwrap();
            e.status = status.clone();
            let (purpose, plan) = (e.purpose.clone(), e.plan.clone());
            let mut outcome = "";
            if status == "returned" {
                e.return_code = rec["return_code"].as_str().unwrap_or_default().into();
                e.reason = rec["return_reason"].as_str().unwrap_or_default().into();
                e.done = true;
                outcome = "failed";
            } else if status == "settled" {
                e.settled = rec["settled"].as_u64().unwrap_or(tick);
                let last = time::add_business_days(time::day_of(e.settled), RETURN_WINDOW_DAYS);
                if tick >= time::tick_at(last, 0) {
                    e.done = true;
                    outcome = "paid";
                }
            }
            if purpose == "payout" {
                if let Some(p) = self.plans.get_mut(&plan) {
                    p.payout_status = status;
                }
            }
            match outcome {
                "failed" => self.failed(&id, tick, effects),
                "paid" => self.paid(&id, tick, effects),
                _ => {}
            }
        }
    }
    /// The provider's account as its bank feeds it: a credit whose memo says
    /// `REFUND <ref>` is a merchant sending a refund's money back.
    fn read_feed(&mut self, feed: &Value, tick: u64) {
        let empty = vec![];
        for t in feed["transactions"].as_array().unwrap_or(&empty) {
            let id = t["id"].as_str().unwrap_or_default();
            let amount = t["amount_cents"].as_i64().unwrap_or(0);
            if amount <= 0
                || id.is_empty()
                || t["pending"].as_bool().unwrap_or(false)
                || self.seen_feed.contains(id)
            {
                continue;
            }
            let Some(reference) = refund_ref(t["memo"].as_str().unwrap_or_default()) else {
                continue;
            };
            let Some(m) = self.merchants.values_mut().find(|m| {
                let waits = |by: &BTreeMap<String, i64>| by.get(&reference).is_some_and(|c| *c > 0);
                waits(&m.refunds) || waits(&m.written_off)
            }) else {
                continue;
            };
            let mut left = amount;
            if let Some(owed) = m.refunds.get_mut(&reference) {
                let taken = left.min(*owed);
                *owed -= taken;
                m.owed_cents -= taken;
                left -= taken;
                if *owed == 0 {
                    m.owed_since.remove(&reference);
                }
            }
            // Money that comes after the write-off still counts against it.
            if let Some(gone) = m.written_off.get_mut(&reference) {
                let taken = left.min(*gone);
                *gone -= taken;
                m.written_off_cents -= taken;
                if *gone == 0 {
                    m.written_off.remove(&reference);
                }
            }
            m.received_cents += amount;
            self.seen_feed.insert(id.to_owned());
        }
        self.age(tick);
    }
    fn merchant_view(&self, p: &Plan) -> Value {
        let payout = self.entries.get(&p.payout).cloned().unwrap_or_default();
        json!({
            "ref": p.reference, "plan": p.id, "merchant": p.merchant, "buyer": p.buyer,
            "kind": p.kind, "status": p.status, "amount_cents": p.amount_cents,
            "paid_cents": p.paid(), "outstanding_cents": p.outstanding(),
            "refunded_cents": p.refunded_cents, "returned_cents": p.returned_cents,
            "late_fee_cents": p.late_fee_cents, "created": p.created,
            "payout": {"status": p.payout_status, "amount_cents": payout.amount_cents,
                       "ach": payout.ach, "trace": payout.trace,
                       "effective_date": payout.effective_date, "memo": payout.memo},
            "instalments": p.instalments.iter().map(|i| json!({
                "n": i.n, "amount_cents": i.amount_cents, "due": i.due,
                "due_date": i.due_date, "state": i.state})).collect::<Vec<_>>(),
        })
    }
    fn account_view(&self, actor: &str) -> Value {
        let bank = self.linked(actor);
        json!({
            "limit_cents": self.limit_of(actor), "available_cents": self.available(actor),
            "owed_cents": self.owed_by(actor), "blocked": self.blocked(actor),
            "bank": if bank.is_empty() { Value::Null } else {
                json!({"routing": bank.routing, "last4": last4(&bank.account_number),
                       "holder": bank.holder}) },
        })
    }
}

// ----- pages -----

struct Checkout {
    merchant: String,
    reference: String,
    amount: String,
    back: String,
}
impl Checkout {
    fn read(get: impl Fn(&str) -> String) -> Self {
        Checkout {
            merchant: get("merchant"),
            reference: get("ref"),
            amount: get("amount"),
            back: get("return"),
        }
    }
    fn cents(&self) -> std::result::Result<i64, String> {
        parse_money(&self.amount)
    }
    fn back(&self) -> Option<&str> {
        self.back
            .starts_with("http://")
            .then_some(self.back.as_str())
    }
    fn carry(&self, f: Html) -> Html {
        f.child(hidden("merchant", &self.merchant))
            .child(hidden("ref", &self.reference))
            .child(hidden("amount", &self.amount))
            .child(hidden("return", &self.back))
    }
}

fn badge(id: String, state: &str) -> Html {
    let tone = match state {
        "paid" | "completed" | "settled" => "badge good",
        "failed" | "overdue" | "cancelled" => "badge bad",
        "processing" | "refunded" => "badge warn",
        _ => "badge",
    };
    span(tone).id(id).text(state)
}

impl BnplState {
    fn chrome(
        &self,
        actor: &str,
        title: &str,
        current: &str,
        main: Vec<Html>,
    ) -> Result<HttpResponse> {
        let t = &self.theme;
        let or =
            |v: &Option<String>, fallback: &str| v.clone().unwrap_or_else(|| fallback.to_owned());
        let afterpay = self.skin() == "afterpay";
        let root = format!(
            "--accent: {}; --ink: {}; --muted: {}; --surface: {}; --paper: {}",
            or(&t.accent, if afterpay { "#000000" } else { "#0b051d" }),
            or(&t.ink, if afterpay { "#000000" } else { "#0b051d" }),
            or(&t.muted, "#5f5b6b"),
            or(&t.surface, "#faf7f5"),
            or(&t.background, "#ffffff"),
        );
        let tabs = [
            ("nav-home", "/", "Purchases"),
            ("nav-bank", "/bank", "Bank account"),
            ("nav-how", "/how", "How it works"),
        ];
        let nav = el("nav")
            .id("nav")
            .class("nav")
            .each(tabs, |(id, href, text)| {
                let on = id == current;
                el("a")
                    .id(id)
                    .attr("href", href)
                    .class(if on { "tab on" } else { "tab" })
                    .when(on, |n| n.attr("aria-current", "page"))
                    .text(text)
            });
        let who = if actor.is_empty() {
            "Signed out".to_owned()
        } else {
            format!("Signed in as {actor}")
        };
        let header = el("header").id("top").class("top").child(
            div("top-in")
                .child(span("brand").id("brand").text(self.brand.as_str()))
                .child(nav)
                .child(span("who").id("who").text(who)),
        );
        let footer = el("footer")
            .class("foot")
            .child(el("p").id("sim-note").text(self.tagline.as_str()));
        let doc = Document::new(format!("{title} | {}", self.brand))
            .lang("en")
            .stylesheet(CSS)
            .root_style(&root)
            .body_class(&format!("skin-{}", self.skin()))
            .body([
                header,
                el("main").id("main").class("main").children(main),
                footer,
            ]);
        page(&doc)
    }
    fn head(title: &str, sub: impl Into<String>) -> Html {
        div("head")
            .child(el("h1").id("title").text(title))
            .child(el("p").class("sub").text(sub))
    }
    fn terms(&self, kind: &str) -> String {
        match kind {
            PAY30 => format!("One payment, {PAY30_DAYS} days after you buy. No interest."),
            _ => format!(
                "Four equal payments, {SPACING_DAYS} days apart. The first is taken when you buy. No interest."
            ),
        }
    }
    fn late_terms(&self) -> String {
        format!(
            "A payment your bank sends back is tried once more {RETRY_DAYS} days later. If that fails too, a late fee of up to {} is added, never more than {}% of the purchase in all, and you cannot start a new plan until it is paid.",
            money(self.late_fee_cents),
            self.late_fee_cap_bps / 100
        )
    }
    fn bank_form(&self, actor: &str, carry: Option<&Checkout>) -> Html {
        let now = self.linked(actor);
        let f = form("link-bank", "/bank", "post")
            .child(kit::field_hint(
                "link-routing",
                "routing",
                "Routing number",
                &now.routing,
                "Nine digits, from your bank.",
            ))
            .child(kit::field(
                "link-number",
                "account_number",
                "Account number",
                "",
            ))
            .child(kit::field(
                "link-name",
                "holder",
                "Name on the account",
                &now.holder,
            ));
        match carry {
            Some(c) => c.carry(f),
            None => f,
        }
        .child(button("link-go", "Link bank account"))
    }
    fn signed_out(&self, title: &str, current: &str) -> Result<HttpResponse> {
        self.chrome(
            "",
            title,
            current,
            vec![
                Self::head(title, format!("Buy now and pay later with {}.", self.brand)),
                div("card").child(
                    el("p")
                        .id("signed-out")
                        .text("Sign in on this computer to see your purchases."),
                ),
            ],
        )
    }
    fn home(&self, actor: &str) -> Result<HttpResponse> {
        if actor.is_empty() {
            return self.signed_out("Purchases", "nav-home");
        }
        let bank = self.linked(actor);
        let bank_card = div("card")
            .child(el("h2").text("Bank account"))
            .child(el("p").id("bank-status").text(if bank.is_empty() {
                "No bank account is linked yet.".to_owned()
            } else {
                format!(
                    "Payments are taken from the account ending {} ({}).",
                    last4(&bank.account_number),
                    bank.holder
                )
            }))
            .child(link(
                "bank-open",
                "/bank",
                if bank.is_empty() {
                    "Link a bank account"
                } else {
                    "Change the bank account"
                },
            ));
        let mut mine: Vec<&Plan> = self.plans.values().filter(|p| p.buyer == actor).collect();
        mine.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
        let plans = if mine.is_empty() {
            el("p")
                .id("no-plans")
                .class("muted")
                .text("You have no purchases yet. Choose this way to pay at a shop's checkout.")
        } else {
            el("table")
                .id("plans")
                .child(
                    el("tr")
                        .child(el("th").text("Plan"))
                        .child(el("th").text("Shop"))
                        .child(el("th").class("num").text("Total"))
                        .child(el("th").text("Next payment"))
                        .child(el("th").text("Status")),
                )
                .each(mine, |p| {
                    let next = match p.next_due() {
                        Some(i) => format!(
                            "{} on {}",
                            money(i.amount_cents),
                            time::pretty(time::day_of(i.due))
                        ),
                        None => "None".to_owned(),
                    };
                    el("tr")
                        .child(el("td").child(link(
                            &format!("plan-{}-open", p.id),
                            format!("/plans/{}", p.id),
                            format!("{} {}", plan_name(&p.kind), p.id),
                        )))
                        .child(
                            el("td").text(
                                self.merchants
                                    .get(&p.merchant)
                                    .map_or(p.merchant.as_str(), |m| m.name.as_str()),
                            ),
                        )
                        .child(el("td").class("num").text(money(p.amount_cents)))
                        .child(el("td").text(next))
                        .child(el("td").child(badge(format!("plan-{}-status", p.id), &p.status)))
                })
        };
        self.chrome(
            actor,
            "Purchases",
            "nav-home",
            vec![
                Self::head(
                    "Purchases",
                    "What you bought, and when each payment is due.",
                ),
                div("stats")
                    .child(kit::stat(
                        "limit",
                        "Spending limit",
                        money(self.limit_of(actor)),
                    ))
                    .child(kit::stat(
                        "available",
                        "Available to spend",
                        money(self.available(actor)),
                    ))
                    .child(kit::stat("owed", "You owe", money(self.owed_by(actor)))),
                div("card").child(el("h2").text("Your plans")).child(plans),
                bank_card,
            ],
        )
    }
    fn bank_page(&self, actor: &str, note: Option<&str>) -> Result<HttpResponse> {
        if actor.is_empty() {
            return self.signed_out("Bank account", "nav-bank");
        }
        let bank = self.linked(actor);
        self.chrome(
            actor,
            "Bank account",
            "nav-bank",
            vec![
                Self::head(
                    "Bank account",
                    "Each payment is taken from this account on its day.",
                ),
                div("card")
                    .child(el("h2").text("Linked account"))
                    .child(el("p").id("bank-linked").text(if bank.is_empty() {
                        "None yet.".to_owned()
                    } else {
                        format!(
                            "Account ending {} at routing number {}, in the name of {}.",
                            last4(&bank.account_number),
                            bank.routing,
                            bank.holder
                        )
                    }))
                    .maybe(note.map(|n| el("p").id("notice").text(n))),
                div("card")
                    .child(el("h2").text(if bank.is_empty() {
                        "Link a bank account"
                    } else {
                        "Link a different account"
                    }))
                    .child(self.bank_form(actor, None)),
            ],
        )
    }
    fn how(&self, actor: &str) -> Result<HttpResponse> {
        let mut cards = vec![Self::head(
            "How it works",
            format!(
                "{} pays the shop for you. You pay {} back from your bank account.",
                self.brand, self.brand
            ),
        )];
        for kind in &self.offers {
            cards.push(
                div("card")
                    .child(el("h2").text(plan_name(kind)))
                    .child(el("p").id(format!("how-{kind}")).text(self.terms(kind))),
            );
        }
        cards.push(
            div("card")
                .child(el("h2").text("If a payment fails"))
                .child(el("p").id("how-late").text(self.late_terms())),
        );
        cards.push(
            div("card")
                .child(el("h2").text("How much you can spend"))
                .child(el("p").id("how-limit").text(format!(
                "Everyone starts with a spending limit of {}. What you still owe counts against it.",
                money(self.default_limit_cents)
            ))),
        );
        self.chrome(actor, "How it works", "nav-how", cards)
    }
    fn plan_page(&self, actor: &str, id: &str, note: Option<&str>) -> Result<HttpResponse> {
        let Some(p) = self.plans.get(id).filter(|p| p.buyer == actor) else {
            return web::error(404, "no such plan");
        };
        let shop = self
            .merchants
            .get(&p.merchant)
            .map_or(p.merchant.clone(), |m| m.name.clone());
        let table = el("table")
            .id("instalments")
            .child(
                el("tr")
                    .child(el("th").text("Payment"))
                    .child(el("th").class("num").text("Amount"))
                    .child(el("th").text("Due"))
                    .child(el("th").text("State")),
            )
            .each(&p.instalments, |i| {
                el("tr")
                    .child(el("td").text(format!("{} of {}", i.n, p.instalments.len())))
                    .child(
                        el("td").class("num").child(
                            span("")
                                .id(format!("inst-{}-amount", i.n))
                                .text(money(i.amount_cents)),
                        ),
                    )
                    .child(
                        el("td").child(
                            span("")
                                .id(format!("inst-{}-due", i.n))
                                .text(time::pretty(time::day_of(i.due))),
                        ),
                    )
                    .child(el("td").child(badge(format!("inst-{}-state", i.n), &i.state)))
            });
        let fee = (p.fee_owed() - self.fee_in_flight(id)).max(0);
        let due_now = p.next_due().map_or(0, |i| i.amount_cents) + fee;
        let mut summary = div("card")
            .child(
                el("p")
                    .id("plan-merchant")
                    .text(format!("{} at {shop}", plan_name(&p.kind))),
            )
            .child(
                el("p")
                    .id("plan-total")
                    .class("big")
                    .text(money(p.amount_cents)),
            )
            .child(el("p").child(badge("plan-status".into(), &p.status)));
        if p.late_fee_cents > 0 {
            summary = summary.child(el("p").id("plan-fee").text(format!(
                "Late fees: {} charged, {} still owed.",
                money(p.late_fee_cents),
                money(p.fee_owed())
            )));
        }
        if p.refunded_cents > 0 {
            summary = summary.child(el("p").id("plan-refunded").text(format!(
                "Refunded by the shop: {}, of which {} went back to your bank account.",
                money(p.refunded_cents),
                money(p.returned_cents)
            )));
        }
        if p.held() > 0 {
            summary = summary.child(el("p").id("plan-held").text(format!(
                "{} of the refund waits for a payment that is on its way: it goes back to your bank account once that payment is final, and is taken off the payment if your bank returns it.",
                money(p.held())
            )));
        }
        let mut main = vec![
            div("head")
                .child(el("h1").id("lead").text(format!("Plan {}", p.id)))
                .child(el("p").class("sub").text(format!(
                    "Started {}.",
                    time::pretty(time::day_of(p.created))
                ))),
            summary.maybe(note.map(|n| el("p").id("notice").text(n))),
            div("card").child(el("h2").text("Payments")).child(table),
        ];
        if due_now > 0 && p.status != "cancelled" {
            main.push(
                div("card").child(el("h2").text("Pay early")).child(
                    form("pay-now", format!("/plans/{}/pay", p.id), "post")
                        .child(button("pay-now-go", format!("Pay now: {}", money(due_now)))),
                ),
            );
        }
        self.chrome(actor, &format!("Plan {}", p.id), "", main)
    }
    /// What the buyer sees once a plan exists for the merchant's payment.
    fn approved(&self, actor: &str, p: &Plan, back: Option<&str>) -> Result<HttpResponse> {
        let shop = self
            .merchants
            .get(&p.merchant)
            .map_or(p.merchant.clone(), |m| m.name.clone());
        let bank = self.linked(actor);
        let first = p.instalments.first().cloned().unwrap_or_default();
        let when = if first.due <= p.created {
            "today".to_owned()
        } else {
            format!("on {}", time::pretty(time::day_of(first.due)))
        };
        let back = back
            .map(str::to_owned)
            .or_else(|| (!p.return_url.is_empty()).then(|| p.return_url.clone()));
        let card = div("card done")
            .child(
                el("p")
                    .id("approved")
                    .class("verdict good")
                    .text("Approved"),
            )
            .child(el("p").id("approved-plan").text(format!(
                "Plan {}: {} for {} at {shop}. {} pays {shop} in full.",
                p.id,
                plan_name(&p.kind),
                money(p.amount_cents),
                self.brand
            )))
            .child(el("p").id("approved-first").text(format!(
                "First payment: {} {when}, from your bank account ending {}.",
                money(first.amount_cents),
                last4(&bank.account_number)
            )))
            .child(el("ul").class("steps").each(&p.instalments, |i| {
                el("li")
                    .child(span("").text(time::pretty(time::day_of(i.due))))
                    .child(span("").text(money(i.amount_cents)))
            }))
            .maybe(
                back.map(|b| el("p").child(link("checkout-return", b, "Return to the merchant"))),
            )
            .child(el("p").child(link(
                "approved-open",
                format!("/plans/{}", p.id),
                "See this plan",
            )));
        self.chrome(
            actor,
            "Approved",
            "",
            vec![
                Self::head(
                    &format!("Pay later with {}", self.brand),
                    format!("Your purchase at {shop}."),
                ),
                card,
            ],
        )
    }
    fn refused_page(&self, actor: &str, why: &str, back: Option<&str>) -> Result<HttpResponse> {
        let why = why.trim_start_matches("conflict: ");
        let mut r =
            self.chrome(
                actor,
                "Not approved",
                "",
                vec![
                    Self::head(
                        &format!("Pay later with {}", self.brand),
                        "This purchase was not approved.",
                    ),
                    div("card error")
                        .id("refused")
                        .child(
                            el("p")
                                .id("refused-verdict")
                                .class("verdict bad")
                                .text("Not approved"),
                        )
                        .child(el("p").id("refused-reason").text(why))
                        .maybe(back.map(|b| {
                            el("p").child(link("checkout-back", b, "Back to the merchant"))
                        }))
                        .child(el("p").child(link("refused-home", "/", "See your purchases"))),
                ],
            )?;
        r.status = 400;
        Ok(r)
    }
    fn checkout_page(&self, actor: &str, c: &Checkout) -> Result<HttpResponse> {
        if actor.is_empty() {
            return self.signed_out(&format!("Pay later with {}", self.brand), "");
        }
        if let Some(p) = self
            .plan_by_ref(&c.merchant, &c.reference)
            .filter(|p| p.buyer == actor)
        {
            return self.approved(actor, p, c.back());
        }
        let amount = match c.cents() {
            Ok(a) => a,
            Err(e) => return self.refused_page(actor, &e, c.back()),
        };
        if let Some(why) = self.refusal(actor, &c.merchant, &c.reference, amount) {
            return self.refused_page(actor, &why, c.back());
        }
        let shop = self.merchants[&c.merchant].name.clone();
        let mut main = vec![
            Self::head(
                &format!("Pay later with {}", self.brand),
                format!("{shop} is paid in full today. You pay {} back.", self.brand),
            ),
            div("card")
                .child(el("p").id("checkout-merchant").text(shop))
                .child(
                    el("p")
                        .id("checkout-amount")
                        .class("big")
                        .text(money(amount)),
                )
                .child(
                    el("p")
                        .id("checkout-ref")
                        .class("muted")
                        .text(format!("Payment {}", c.reference)),
                )
                .child(
                    el("p")
                        .id("checkout-available")
                        .class("muted")
                        .text(format!(
                            "You can spend {} now.",
                            money(self.available(actor))
                        )),
                ),
        ];
        let bank = self.linked(actor);
        if bank.is_empty() {
            main.push(
                div("card")
                    .child(el("h2").text("Link your bank account"))
                    .child(el("p").id("link-first").text(
                        "Your payments are taken from a bank account. Link one, then choose a plan.",
                    ))
                    .child(self.bank_form(actor, Some(c))),
            );
            return self.chrome(actor, "Checkout", "", main);
        }
        for kind in &self.offers {
            let plan = schedule(kind, amount, 0);
            let first = &plan[0];
            let label = if kind == PAY30 {
                format!(
                    "{}: {} in {PAY30_DAYS} days",
                    plan_name(kind),
                    money(first.amount_cents)
                )
            } else {
                format!("{}: {} today", plan_name(kind), money(first.amount_cents))
            };
            main.push(
                div("card")
                    .child(el("h2").text(plan_name(kind)))
                    .child(
                        el("p")
                            .id(format!("plan-{kind}-terms"))
                            .text(self.terms(kind)),
                    )
                    .child(el("p").class("muted").text(format!(
                        "From your bank account ending {}.",
                        last4(&bank.account_number)
                    )))
                    .child(
                        c.carry(form(&format!("plan-{kind}"), "/checkout", "post"))
                            .child(hidden("plan", kind))
                            .child(button(&format!("plan-{kind}-go"), label)),
                    ),
            );
        }
        self.chrome(actor, "Checkout", "", main)
    }
}

fn done(response: HttpResponse, effects: Vec<ServiceEffect>) -> Result<ServiceTransition> {
    Ok(ServiceTransition { response, effects })
}
fn cents_of(b: &Value) -> std::result::Result<i64, String> {
    match b.get("amount_cents") {
        Some(v) => v
            .as_i64()
            .or_else(|| v.as_str()?.trim().parse().ok())
            .ok_or_else(|| "amount_cents must be a whole number of cents".to_owned()),
        None => parse_money(&web::text(b, "amount")),
    }
}

impl BnplService {
    fn route(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        r: &HttpRequest,
    ) -> Result<ServiceTransition> {
        let mut s: BnplState = web::load(state)?;
        let path = web::path(r);
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let method = r.method.to_ascii_uppercase();
        if let ["api", "merchant", rest @ ..] = parts.as_slice() {
            return Self::merchant_routes(state, &mut s, c, r, rest);
        }
        // Everything else is a person's own account; a service has none.
        if c.acting_service().is_some() {
            return done(
                web::error(403, format!("{} has no account here", c.actor))?,
                vec![],
            );
        }
        let actor = c.actor.as_str();
        if method == "GET" {
            return done(
                match parts.as_slice() {
                    [""] => s.home(actor)?,
                    ["bank"] => s.bank_page(actor, None)?,
                    ["how"] => s.how(actor)?,
                    ["plans", id] => s.plan_page(actor, id, None)?,
                    ["checkout"] => s.checkout_page(
                        actor,
                        &Checkout::read(|k| web::query(r, k).unwrap_or_default()),
                    )?,
                    ["api", "account"] => HttpResponse::json(200, &s.account_view(actor))?,
                    ["api", "plans"] => HttpResponse::json(
                        200,
                        &s.plans
                            .values()
                            .filter(|p| p.buyer == actor)
                            .collect::<Vec<_>>(),
                    )?,
                    ["api", "plans", id] => match s.plans.get(*id).filter(|p| p.buyer == actor) {
                        Some(p) => HttpResponse::json(200, p)?,
                        None => web::error(404, "no such plan")?,
                    },
                    _ => web::error(404, "route not found")?,
                },
                vec![],
            );
        }
        if method != "POST" {
            return done(web::error(405, "method not allowed")?, vec![]);
        }
        let b = web::body(r)?;
        let browser = kit::submitted(r);
        let route: Vec<&str> = match parts.as_slice() {
            ["api", rest @ ..] => rest.to_vec(),
            other => other.to_vec(),
        };
        if actor.is_empty() {
            return done(web::error(403, "sign in first")?, vec![]);
        }
        let mut effects = vec![];
        match route.as_slice() {
            ["bank"] => {
                let checkout = Checkout::read(|k| web::text(&b, k));
                let outcome = s.link(
                    actor,
                    &web::text(&b, "routing"),
                    &web::text(&b, "account_number"),
                    &web::text(&b, "holder"),
                );
                match outcome {
                    Ok(v) => {
                        web::save(state, &s)?;
                        let response = if !browser {
                            HttpResponse::json(200, &v)?
                        } else if checkout.merchant.is_empty() {
                            s.bank_page(actor, Some("Your bank account is linked."))?
                        } else {
                            s.checkout_page(actor, &checkout)?
                        };
                        done(response, vec![])
                    }
                    Err(e) if browser => {
                        let back = if checkout.merchant.is_empty() {
                            "/bank".to_owned()
                        } else {
                            web::html::href(
                                "/checkout",
                                &[
                                    ("merchant", checkout.merchant.as_str()),
                                    ("ref", checkout.reference.as_str()),
                                    ("amount", checkout.amount.as_str()),
                                    ("return", checkout.back.as_str()),
                                ],
                            )
                        };
                        let mut page = s.chrome(
                            actor,
                            "Bank account",
                            "",
                            vec![div("card error")
                                .id("error")
                                .child(
                                    el("h1")
                                        .id("error-title")
                                        .text("That bank account was not linked"),
                                )
                                .child(el("p").id("error-message").text(e))
                                .child(link("error-back", back, "Go back"))],
                        )?;
                        page.status = 400;
                        done(page, vec![])
                    }
                    Err(e) => done(web::error(400, e)?, vec![]),
                }
            }
            ["checkout"] => {
                let checkout = Checkout::read(|k| web::text(&b, k));
                let outcome = checkout.cents().and_then(|amount| {
                    s.approve(
                        actor,
                        &checkout.merchant,
                        &checkout.reference,
                        amount,
                        &web::text(&b, "plan"),
                        &checkout.back,
                        c.tick,
                        &mut effects,
                    )
                });
                match outcome {
                    Ok(id) => {
                        web::save(state, &s)?;
                        let response = if browser {
                            s.approved(actor, &s.plans[&id], checkout.back())?
                        } else {
                            HttpResponse::json(200, &s.plans[&id])?
                        };
                        done(response, effects)
                    }
                    Err(e) if browser => done(s.refused_page(actor, &e, checkout.back())?, vec![]),
                    Err(e) => done(web::domain::<Value>(Err(e))?, vec![]),
                }
            }
            ["plans", id, "pay"] => match s.pay_now(actor, id, c.tick, &mut effects) {
                Ok(v) => {
                    web::save(state, &s)?;
                    let response = if browser {
                        let note = format!(
                            "We are taking {} from your bank account ending {}.",
                            money(v["amount_cents"].as_i64().unwrap_or(0)),
                            last4(&s.linked(actor).account_number)
                        );
                        s.plan_page(actor, id, Some(&note))?
                    } else {
                        HttpResponse::json(200, &v)?
                    };
                    done(response, effects)
                }
                Err(e) if browser && s.plans.get(*id).is_some_and(|p| p.buyer == actor) => {
                    let mut page = s.plan_page(actor, id, Some(&e))?;
                    page.status = 400;
                    done(page, vec![])
                }
                Err(e) => done(web::domain::<Value>(Err(e))?, vec![]),
            },
            _ => done(web::error(404, "route not found")?, vec![]),
        }
    }
    /// What a merchant's own service may ask.
    fn merchant_routes(
        state: &mut Value,
        s: &mut BnplState,
        c: &ServiceContext,
        r: &HttpRequest,
        rest: &[&str],
    ) -> Result<ServiceTransition> {
        let Some(merchant) = s.merchant_of(&c.actor) else {
            return done(
                web::error(403, "only a registered merchant's own service may ask this")?,
                vec![],
            );
        };
        match (r.method.to_ascii_uppercase().as_str(), rest) {
            ("GET", ["plans", reference]) => done(
                match s.plan_by_ref(&merchant, reference) {
                    Some(p) => HttpResponse::json(200, &s.merchant_view(p))?,
                    None => web::error(404, "no plan for this payment")?,
                },
                vec![],
            ),
            ("GET", ["account"]) => {
                let m = &s.merchants[&merchant];
                done(
                    HttpResponse::json(
                        200,
                        &json!({"merchant": merchant, "name": m.name,
                            "owed_cents": m.owed_cents, "refunds": m.refunds,
                            "received_cents": m.received_cents,
                            "collections": m.collections,
                            "written_off_cents": m.written_off_cents,
                            "pay_to": {"routing": s.bank.routing,
                                       "account_number": s.bank.number,
                                       "holder": s.bank.holder}}),
                    )?,
                    vec![],
                )
            }
            ("POST", ["refunds"]) => {
                let b = web::body(r)?;
                let reference = web::text(&b, "ref");
                let Some(plan) = s.plan_by_ref(&merchant, &reference).map(|p| p.id.clone()) else {
                    return done(web::error(404, "no plan for this payment")?, vec![]);
                };
                let mut effects = vec![];
                let outcome = cents_of(&b)
                    .and_then(|amount| s.refund(&plan, amount, true, c.tick, &mut effects));
                match outcome {
                    Ok(v) => {
                        web::save(state, s)?;
                        done(HttpResponse::json(200, &v)?, effects)
                    }
                    Err(e) => done(web::error(400, e)?, vec![]),
                }
            }
            _ => done(web::error(404, "route not found")?, vec![]),
        }
    }
}

impl Service for BnplService {
    fn kind(&self) -> &str {
        "bnpl"
    }
    fn initialize(&self, initial: Value, _: &ServiceContext) -> Result<Value> {
        let gated = web::shape(
            initial,
            &[
                "theme",
                "bank",
                "merchants",
                "customers",
                "plans",
                "entries",
            ],
            &["offers"],
        )?;
        web::theme(&gated)?;
        web::variant(&gated, "skin", SKINS)?;
        let mut s: BnplState = web::load(&gated)?;
        if s.brand.is_empty() {
            s.brand = "Pay Later".into();
        }
        let afterpay = s.skin() == "afterpay";
        if s.tagline.is_empty() {
            s.tagline = "A simulated pay-later service. Every plan, limit, shop and bank account here is invented, and no real payment is made.".into();
        }
        if s.offers.is_empty() {
            s.offers = if afterpay {
                vec![PAY4.into()]
            } else {
                vec![PAY4.into(), PAY30.into()]
            };
        }
        if let Some(bad) = s.offers.iter().find(|o| *o != PAY4 && *o != PAY30) {
            return Err(cw_protocol::SimError::invalid(format!(
                "unknown plan {bad}; expected pay4 or pay30"
            )));
        }
        if s.default_limit_cents <= 0 {
            s.default_limit_cents = 200_000;
        }
        if s.late_fee_cents <= 0 {
            s.late_fee_cents = if afterpay { 800 } else { 700 };
        }
        if s.late_fee_cap_bps <= 0 {
            s.late_fee_cap_bps = 2_500;
        }
        Ok(serde_json::to_value(s)?)
    }
    fn handle(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        r: &HttpRequest,
    ) -> Result<HttpResponse> {
        Ok(self.handle_with_effects(state, c, r)?.response)
    }
    fn handle_with_effects(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        r: &HttpRequest,
    ) -> Result<ServiceTransition> {
        // A seeded plan's timers start with the first request that reaches the provider.
        let mut s: BnplState = web::load(state)?;
        let mut woke = vec![];
        s.wake(c.tick, &mut woke);
        if !woke.is_empty() {
            web::save(state, &s)?;
        }
        let mut t = self.route(state, c, r)?;
        woke.append(&mut t.effects);
        t.effects = woke;
        Ok(t)
    }
    fn on_effect(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        token: &str,
        result: &ServiceEffectResult,
    ) -> Result<Vec<ServiceEffect>> {
        let mut s: BnplState = web::load(state)?;
        let mut effects = vec![];
        let parts: Vec<&str> = token.splitn(3, ':').collect();
        match result {
            ServiceEffectResult::Timer { .. } => match parts.as_slice() {
                ["poll", at] => {
                    s.armed.remove(&format!("poll@{at}"));
                    if s.pending() && !s.bank.host.is_empty() {
                        effects.push(ServiceEffect::HttpAsService {
                            request: HttpRequest::get(format!("http://{}/api/ach", s.bank.host)),
                            reply_token: "ach".into(),
                        });
                        if s.merchants
                            .values()
                            .any(|m| m.owed_cents > 0 || m.written_off_cents > 0)
                        {
                            effects.push(ServiceEffect::HttpAsService {
                                request: HttpRequest::get(format!(
                                    "http://{}/api/feed/{}",
                                    s.bank.host, s.bank.account
                                )),
                                reply_token: "feed".into(),
                            });
                        }
                        s.arm_poll(c.tick, &mut effects);
                    }
                }
                [kind @ ("due" | "retry"), plan, n] => {
                    s.armed.remove(token);
                    let n: u32 = n.parse().unwrap_or(0);
                    let ready = s.plans.get(*plan).is_some_and(|p| {
                        p.status != "cancelled"
                            && p.instalments.iter().any(|i| {
                                i.n == n
                                    && i.amount_cents > 0
                                    && if *kind == "due" {
                                        i.state == "scheduled"
                                    } else {
                                        i.state == "failed" && i.attempts == 1
                                    }
                            })
                    });
                    if ready {
                        let _ = s.collect(plan, n, false, c.tick, &mut effects);
                    }
                }
                _ => {}
            },
            ServiceEffectResult::Http { result } => {
                let (ok, body) = match result {
                    Ok(r) => (
                        (200..300).contains(&r.status),
                        serde_json::from_slice::<Value>(&r.body).unwrap_or(Value::Null),
                    ),
                    Err(e) => (false, json!({"error": e.to_string()})),
                };
                match parts.as_slice() {
                    ["pay", entry] => s.answered(entry, ok, &body, c.tick, &mut effects),
                    ["ach"] if ok => s.read_entries(&body, c.tick, &mut effects),
                    ["feed"] if ok => s.read_feed(&body, c.tick),
                    _ => {}
                }
            }
        }
        s.wake(c.tick, &mut effects);
        web::save(state, &s)?;
        Ok(effects)
    }
    fn on_told(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        _token: &str,
        _data: &Value,
    ) -> Result<Vec<ServiceEffect>> {
        let mut s: BnplState = web::load(state)?;
        let mut effects = vec![];
        s.wake(c.tick, &mut effects);
        web::save(state, &s)?;
        Ok(effects)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn instalments_are_equal_with_the_remainder_on_the_last() {
        let four = schedule(PAY4, 117_924, 0);
        let amounts: Vec<i64> = four.iter().map(|i| i.amount_cents).collect();
        assert_eq!(amounts, [29_481, 29_481, 29_481, 29_481]);
        let odd = schedule(PAY4, 10_003, 0);
        let amounts: Vec<i64> = odd.iter().map(|i| i.amount_cents).collect();
        assert_eq!(amounts, [2_500, 2_500, 2_500, 2_503]);
        let dues: Vec<&str> = odd.iter().map(|i| i.due_date.as_str()).collect();
        assert_eq!(
            dues,
            ["2026-09-17", "2026-10-01", "2026-10-15", "2026-10-29"]
        );
        let one = schedule(PAY30, 10_003, 0);
        assert_eq!(one.len(), 1);
        assert_eq!(
            (one[0].amount_cents, one[0].due_date.as_str()),
            (10_003, "2026-10-17")
        );
    }
    #[test]
    fn a_refund_is_named_by_the_last_word_of_the_memo() {
        assert_eq!(
            refund_ref("REFUND REFUND PAY-7 trace 321080400000001").as_deref(),
            Some("PAY-7")
        );
        assert_eq!(
            refund_ref("PAYMENT REFUND A 1 trace 1").as_deref(),
            Some("A 1")
        );
        assert_eq!(refund_ref("PAYOUT PAY-7 trace 1"), None);
    }
}
