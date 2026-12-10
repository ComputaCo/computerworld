//! The card network between issuers (the world's banks that issue cards) and acquirers
//! (payments processors). An authorization is routed by the card's BIN to its issuer and
//! the answer relayed to the acquirer; captures, refunds and reversals queue until the
//! daily 18:00 cut-off on business days, when the network clears them to issuers and
//! settles to acquirers net of interchange (1.80% + 10¢ to the issuer) and its own fee
//! (0.13%). A cardholder's dispute becomes a chargeback the acquirer must answer with
//! evidence within seven days; the network rules on the evidence three business days
//! after it arrives, and a chargeback nobody answers is lost.
//!
//! A device wallet (Apple Pay, Google Pay) is a network token. An issuer asks for one when
//! its cardholder adds a card to a wallet (`POST /tokens`); the network keeps the card
//! behind it. A merchant's acquirer registers what its buyer is about to pay
//! (`POST /wallet/intents`) and sends the buyer to the payment sheet (`/wallet/pay`),
//! which stands in for the device's: the buyer picks a card in that wallet, and the
//! network authorizes with the card behind the token, so the merchant never holds the
//! number. The answer reaches the acquirer at `/network/authorization` as for a typed
//! card, and capture, refund, reversal, clearing and disputes go by `network_ref` as ever.
//!
//! Element ids on the sheet: `lead`, `sheet-merchant`, `sheet-amount`, one form
//! `sheet-<token>` per card (its button `sheet-<token>-go`), `sheet-none` with a link
//! `sheet-bank-<bin>` to each issuer's Cards page, `sheet-missing`, and after a
//! confirmation `sheet-done` and `sheet-return`.
use cw_finance_rails::{
    self as rails, money, time, wallet_name, AuthRequest, AuthResult, Clearing, Dispute,
};
use cw_protocol::{HttpRequest, HttpResponse, PageTheme, Result, ServiceDefinition};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_business::kit::Shell;
use cw_service_common as web;
use cw_service_common::html::{button, div, el, form, hidden, link};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub struct CardnetService;

pub const CUTOFF: u32 = 18 * 60;
pub const EVIDENCE_DAYS: u64 = 7;
pub const REVIEW_BUSINESS_DAYS: u32 = 3;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Member {
    pub name: String,
    pub host: String,
    pub node: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NetAuth {
    pub network_ref: String,
    pub bin: String,
    pub last4: String,
    pub amount_cents: i64,
    pub merchant: String,
    pub acquirer: String,
    pub acquirer_ref: String,
    /// `pending` (at the issuer), `approved`, `declined`.
    pub status: String,
    pub code: String,
    pub created: u64,
    pub captured_cents: i64,
    pub refunded_cents: i64,
    /// `apple` or `google` when a wallet's token paid; empty for a typed card.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub wallet: String,
}
/// A card in a device wallet: the token stands for the card, which only the network and
/// the issuer know.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Token {
    pub id: String,
    /// `apple` or `google`.
    pub wallet: String,
    /// The cardholder who added the card: the only actor the sheet offers it to.
    pub holder: String,
    pub bin: String,
    pub pan: String,
    pub expiry: String,
    pub last4: String,
    /// The issuer's own id for the card.
    pub card: String,
    /// `active` or `removed`.
    pub status: String,
}
/// What an acquirer's buyer is about to confirm on the payment sheet.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Intent {
    pub acquirer: String,
    pub acquirer_ref: String,
    pub wallet: String,
    pub amount_cents: i64,
    pub merchant: String,
    pub created: u64,
    /// `open`, then `confirmed` once the buyer has paid with a token.
    pub status: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ClearItem {
    pub id: String,
    pub clearing: Clearing,
    pub bin: String,
    pub acquirer: String,
    /// `queued`, then `cleared` at a cut-off.
    pub status: String,
    pub queued: u64,
    pub cleared: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NetDispute {
    pub dispute: Dispute,
    pub bin: String,
    pub acquirer: String,
    /// `needs_response`, `under_review`, then `won` or `lost` (for the merchant).
    pub status: String,
    pub opened: u64,
    pub evidence_at: u64,
    pub decided: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CardnetState {
    pub brand: String,
    pub theme: PageTheme,
    pub interchange_bps: i64,
    pub interchange_fixed_cents: i64,
    pub network_bps: i64,
    /// Issuers by BIN, acquirers by host.
    pub issuers: BTreeMap<String, Member>,
    pub acquirers: BTreeMap<String, Member>,
    pub authorizations: BTreeMap<String, NetAuth>,
    pub clearing: BTreeMap<String, ClearItem>,
    pub disputes: BTreeMap<String, NetDispute>,
    /// Wallet tokens by id, and payment-sheet intents by `"<acquirer host>|<acquirer ref>"`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tokens: BTreeMap<String, Token>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub intents: BTreeMap<String, Intent>,
    pub armed: BTreeSet<String>,
    pub next: BTreeMap<String, u64>,
}

fn intent_key(acquirer: &str, acquirer_ref: &str) -> String {
    format!("{acquirer}|{acquirer_ref}")
}
fn post_json(url: String, body: &impl Serialize) -> HttpRequest {
    let mut r = HttpRequest::get(url);
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(body).unwrap_or_default();
    r
}

impl CardnetState {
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
    fn acquirer_at(&self, node: &str) -> Option<String> {
        self.acquirers
            .iter()
            .find(|(_, m)| !m.node.is_empty() && m.node == node)
            .map(|(h, _)| h.clone())
    }
    fn issuer_at(&self, node: &str) -> Option<String> {
        self.issuers
            .iter()
            .find(|(_, m)| !m.node.is_empty() && m.node == node)
            .map(|(b, _)| b.clone())
    }
    pub fn authorize(
        &mut self,
        acquirer: &str,
        r: &AuthRequest,
        now: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> Value {
        let pan = rails::routing::pan_digits(&r.pan);
        let network_ref = format!("nw{:010}", self.take("auth"));
        let bin: String = pan.chars().take(6).collect();
        let mut rec = NetAuth {
            network_ref: network_ref.clone(),
            bin: bin.clone(),
            last4: rails::last4(&pan),
            amount_cents: r.amount_cents,
            merchant: r.merchant.clone(),
            acquirer: acquirer.to_owned(),
            acquirer_ref: r.acquirer_ref.clone(),
            status: "pending".into(),
            created: now,
            wallet: r.wallet.clone(),
            ..Default::default()
        };
        match self.issuers.get(&bin) {
            Some(issuer) if rails::routing::luhn(&pan) => {
                let mut forward = r.clone();
                forward.network_ref = network_ref.clone();
                effects.push(ServiceEffect::Http {
                    request: post_json(
                        format!("http://{}/network/authorize", issuer.host),
                        &forward,
                    ),
                    reply_token: format!("auth:{network_ref}"),
                });
            }
            _ => {
                rec.status = "declined".into();
                rec.code = "14".into();
                let answer = AuthResult {
                    network_ref: network_ref.clone(),
                    acquirer_ref: r.acquirer_ref.clone(),
                    approved: false,
                    code: "14".into(),
                    message: rails::response_message("14").into(),
                    ..Default::default()
                };
                effects.push(self.to_acquirer(acquirer, "/network/authorization", &answer));
            }
        }
        self.authorizations.insert(network_ref.clone(), rec);
        json!({"network_ref": network_ref})
    }
    /// An issuer's cardholder added a card to a wallet. Asking again for the same card in
    /// the same wallet answers the token it already has.
    pub fn tokenize(&mut self, bin: &str, b: &Value) -> std::result::Result<Value, String> {
        let text = |k: &str| b.get(k).and_then(Value::as_str).unwrap_or_default().trim();
        let (wallet, holder, card) = (text("wallet"), text("holder"), text("card"));
        let pan = rails::routing::pan_digits(text("pan"));
        if wallet_name(wallet).is_none() {
            return Err("unknown wallet: apple or google".into());
        }
        if holder.is_empty() || card.is_empty() {
            return Err("a token names its cardholder and the issuer's card".into());
        }
        if !pan.starts_with(bin) || !rails::routing::luhn(&pan) {
            return Err("an issuer tokenizes its own cards only".into());
        }
        let existing = self.tokens.values().find(|t| {
            t.status == "active"
                && t.bin == bin
                && t.card == card
                && t.wallet == wallet
                && t.holder == holder
        });
        let token = match existing {
            Some(t) => t.clone(),
            None => {
                let t = Token {
                    id: format!("tok-{}", self.take("token")),
                    wallet: wallet.to_owned(),
                    holder: holder.to_owned(),
                    bin: bin.to_owned(),
                    last4: rails::last4(&pan),
                    pan,
                    expiry: text("expiry").to_owned(),
                    card: card.to_owned(),
                    status: "active".into(),
                };
                self.tokens.insert(t.id.clone(), t.clone());
                t
            }
        };
        Ok(json!({"token": token.id, "last4": token.last4}))
    }
    /// The issuer took the card out of the wallet: the token pays nothing from now on.
    pub fn remove_token(&mut self, bin: &str, id: &str) -> std::result::Result<Value, String> {
        let t = self
            .tokens
            .get_mut(id)
            .filter(|t| t.bin == bin)
            .ok_or("no such token")?;
        t.status = "removed".into();
        Ok(json!({"token": id, "status": "removed"}))
    }
    /// An acquirer says what its buyer is about to confirm on the sheet. Posting again
    /// for the same reference replaces an intent nobody has confirmed yet.
    pub fn register_intent(
        &mut self,
        acquirer: &str,
        b: &Value,
        now: u64,
    ) -> std::result::Result<Value, String> {
        let text = |k: &str| b.get(k).and_then(Value::as_str).unwrap_or_default().trim();
        let (acquirer_ref, wallet) = (text("acquirer_ref"), text("wallet"));
        let amount = b.get("amount_cents").and_then(Value::as_i64).unwrap_or(0);
        if acquirer_ref.is_empty() {
            return Err("an intent names the acquirer's reference".into());
        }
        if wallet_name(wallet).is_none() {
            return Err("unknown wallet: apple or google".into());
        }
        if amount <= 0 {
            return Err("an intent's amount must be positive".into());
        }
        let key = intent_key(acquirer, acquirer_ref);
        if self.intents.get(&key).is_some_and(|i| i.status != "open") {
            return Err("this payment was already confirmed".into());
        }
        self.intents.insert(
            key.clone(),
            Intent {
                acquirer: acquirer.to_owned(),
                acquirer_ref: acquirer_ref.to_owned(),
                wallet: wallet.to_owned(),
                amount_cents: amount,
                merchant: text("merchant").to_owned(),
                created: now,
                status: "open".into(),
            },
        );
        Ok(json!({"intent": key}))
    }
    /// The buyer pressed Pay on the sheet: authorize the card behind the token, exactly as
    /// a typed card is, with the intent's amount and merchant.
    pub fn confirm(
        &mut self,
        actor: &str,
        key: &str,
        token: &str,
        now: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Intent, String> {
        let intent = self
            .intents
            .get(key)
            .filter(|i| i.status == "open")
            .cloned()
            .ok_or("There is no payment waiting to be confirmed here.")?;
        let t = self
            .tokens
            .get(token)
            .filter(|t| !actor.is_empty() && t.holder == actor)
            .cloned()
            .ok_or("That card is not in your wallet.")?;
        let name = wallet_name(&intent.wallet).unwrap_or("this wallet");
        if t.status != "active" {
            return Err(format!("That card was removed from {name}."));
        }
        if t.wallet != intent.wallet {
            return Err(format!("This payment is confirmed with {name}."));
        }
        let request = AuthRequest {
            pan: t.pan,
            expiry: t.expiry,
            amount_cents: intent.amount_cents,
            merchant: intent.merchant.clone(),
            acquirer: intent.acquirer.clone(),
            acquirer_ref: intent.acquirer_ref.clone(),
            wallet: intent.wallet.clone(),
            ..Default::default()
        };
        self.authorize(&intent.acquirer, &request, now, effects);
        if let Some(i) = self.intents.get_mut(key) {
            i.status = "confirmed".into();
        }
        Ok(intent)
    }
    fn to_acquirer(&self, acquirer: &str, path: &str, body: &impl Serialize) -> ServiceEffect {
        ServiceEffect::Http {
            request: post_json(format!("http://{acquirer}{path}"), body),
            reply_token: "notify".into(),
        }
    }
    /// The issuer answered (or could not be reached): tell the acquirer.
    pub fn answered(
        &mut self,
        network_ref: &str,
        result: Option<AuthResult>,
        effects: &mut Vec<ServiceEffect>,
    ) {
        let Some(a) = self.authorizations.get_mut(network_ref) else {
            return;
        };
        let mut answer = result.unwrap_or_else(|| AuthResult {
            code: "91".into(),
            message: rails::response_message("91").into(),
            ..Default::default()
        });
        answer.network_ref = network_ref.to_owned();
        answer.acquirer_ref = a.acquirer_ref.clone();
        a.code = answer.code.clone();
        a.status = if answer.approved {
            "approved"
        } else {
            "declined"
        }
        .into();
        let acquirer = a.acquirer.clone();
        effects.push(self.to_acquirer(&acquirer, "/network/authorization", &answer));
    }
    /// A capture, refund or reversal, queued for the next cut-off.
    pub fn queue(
        &mut self,
        acquirer: &str,
        kind: &str,
        b: &Value,
        now: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Value, String> {
        let network_ref = b
            .get("network_ref")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let amount = b.get("amount_cents").and_then(Value::as_i64).unwrap_or(0);
        let item = b
            .get("item")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let a = self
            .authorizations
            .get_mut(network_ref)
            .filter(|a| a.acquirer == acquirer)
            .ok_or("no such authorization")?;
        if a.status != "approved" {
            return Err("the authorization was not approved".into());
        }
        match kind {
            "sale" => {
                if amount <= 0 || a.captured_cents + amount > a.amount_cents {
                    return Err("a capture cannot exceed what was authorized".into());
                }
                a.captured_cents += amount;
            }
            "refund" => {
                if amount <= 0 || a.refunded_cents + amount > a.captured_cents {
                    return Err("a refund cannot exceed what was captured".into());
                }
                a.refunded_cents += amount;
            }
            _ => {
                if a.captured_cents > 0 {
                    return Err("a captured payment is refunded, not reversed".into());
                }
            }
        }
        let (bin, merchant, acquirer_ref, amount) = (
            a.bin.clone(),
            a.merchant.clone(),
            a.acquirer_ref.clone(),
            if kind == "reversal" {
                a.amount_cents
            } else {
                amount
            },
        );
        let id = format!("clr-{}", self.take("clearing"));
        self.clearing.insert(
            id.clone(),
            ClearItem {
                id: id.clone(),
                clearing: Clearing {
                    network_ref: network_ref.to_owned(),
                    kind: kind.into(),
                    amount_cents: amount,
                    merchant,
                    acquirer_ref,
                    item,
                    ..Default::default()
                },
                bin,
                acquirer: acquirer.to_owned(),
                status: "queued".into(),
                queued: now,
                cleared: 0,
            },
        );
        let at = time::next_at(now, &[CUTOFF], true);
        self.arm(at, now, "cutoff", effects);
        Ok(json!({"clearing": id, "clears_at": at}))
    }
    /// The daily cut-off: clear to issuers, settle to acquirers next business day.
    pub fn cutoff(&mut self, now: u64, effects: &mut Vec<ServiceEffect>) {
        let settlement = time::date(time::next_business_day(time::day_of(now)));
        let mut to_issuers: BTreeMap<String, Vec<Clearing>> = BTreeMap::new();
        let mut to_acquirers: BTreeMap<String, Vec<Clearing>> = BTreeMap::new();
        let (bps, fixed, net_bps) = (
            self.interchange_bps,
            self.interchange_fixed_cents,
            self.network_bps,
        );
        for item in self
            .clearing
            .values_mut()
            .filter(|i| i.status == "queued" && i.queued <= now)
        {
            let c = &mut item.clearing;
            match c.kind.as_str() {
                "sale" => {
                    c.interchange_cents = rails::bps(c.amount_cents, bps) + fixed;
                    c.network_fee_cents = rails::bps(c.amount_cents, net_bps);
                    c.net_cents = c.amount_cents - c.interchange_cents - c.network_fee_cents;
                }
                "refund" => c.net_cents = -c.amount_cents,
                _ => c.net_cents = 0,
            }
            c.settlement_date = settlement.clone();
            item.status = "cleared".into();
            item.cleared = now;
            to_issuers
                .entry(item.bin.clone())
                .or_default()
                .push(c.clone());
            if c.kind != "reversal" {
                to_acquirers
                    .entry(item.acquirer.clone())
                    .or_default()
                    .push(c.clone());
            }
        }
        for (bin, items) in to_issuers {
            if let Some(i) = self.issuers.get(&bin) {
                effects.push(ServiceEffect::Http {
                    request: post_json(format!("http://{}/network/clear", i.host), &items),
                    reply_token: "notify".into(),
                });
            }
        }
        for (acquirer, items) in to_acquirers {
            effects.push(self.to_acquirer(&acquirer, "/network/settlement", &items));
        }
    }
    /// An issuer files a chargeback for its cardholder.
    pub fn open_dispute(
        &mut self,
        bin: &str,
        d: &Dispute,
        now: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Value, String> {
        let a = self
            .authorizations
            .get(&d.network_ref)
            .filter(|a| a.bin == bin)
            .ok_or("no such transaction on this network")?
            .clone();
        if rails::dispute_reason(&d.reason_code).is_none() {
            return Err("unknown reason code".into());
        }
        let id = format!("cbk-{}", self.take("dispute"));
        let mut dispute = d.clone();
        dispute.id = id.clone();
        dispute.acquirer_ref = a.acquirer_ref.clone();
        dispute.amount_cents = d
            .amount_cents
            .min(a.captured_cents - a.refunded_cents)
            .max(0);
        dispute.evidence_due = now + EVIDENCE_DAYS * time::US_PER_DAY;
        effects.push(self.to_acquirer(&a.acquirer, "/network/disputes", &dispute));
        self.arm(dispute.evidence_due, now, &format!("due-{id}"), effects);
        self.disputes.insert(
            id.clone(),
            NetDispute {
                dispute,
                bin: bin.to_owned(),
                acquirer: a.acquirer.clone(),
                status: "needs_response".into(),
                opened: now,
                ..Default::default()
            },
        );
        Ok(json!({"id": id}))
    }
    pub fn evidence(
        &mut self,
        acquirer: &str,
        id: &str,
        evidence: BTreeMap<String, String>,
        now: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Value, String> {
        let d = self
            .disputes
            .get_mut(id)
            .filter(|d| d.acquirer == acquirer)
            .ok_or("no such dispute")?;
        if d.status != "needs_response" {
            return Err("this dispute is no longer accepting evidence".into());
        }
        if now > d.dispute.evidence_due {
            return Err("the evidence deadline has passed".into());
        }
        d.dispute.evidence = evidence;
        d.status = "under_review".into();
        d.evidence_at = now;
        let at = time::tick_at(
            time::add_business_days(time::day_of(now), REVIEW_BUSINESS_DAYS),
            10 * 60,
        );
        self.arm(at, now, &format!("review-{id}"), effects);
        Ok(json!({"id": id, "status": "under_review", "decision_at": at}))
    }
    /// The ruling, to both sides.
    pub fn decide(
        &mut self,
        id: &str,
        missed_deadline: bool,
        now: u64,
        effects: &mut Vec<ServiceEffect>,
    ) {
        let Some(d) = self.disputes.get_mut(id) else {
            return;
        };
        let expected = if missed_deadline {
            "needs_response"
        } else {
            "under_review"
        };
        if d.status != expected {
            return;
        }
        let won =
            !missed_deadline && rails::compelling(&d.dispute.reason_code, &d.dispute.evidence);
        d.status = if won { "won" } else { "lost" }.into();
        d.dispute.outcome = d.status.clone();
        d.decided = now;
        let (msg, bin, acquirer) = (d.dispute.clone(), d.bin.clone(), d.acquirer.clone());
        if let Some(i) = self.issuers.get(&bin) {
            effects.push(ServiceEffect::Http {
                request: post_json(format!("http://{}/network/disputes", i.host), &msg),
                reply_token: "notify".into(),
            });
        }
        effects.push(self.to_acquirer(&acquirer, "/network/disputes/outcome", &msg));
    }
}

impl Service for CardnetService {
    fn kind(&self) -> &str {
        "cardnet"
    }
    fn initialize(&self, initial: Value, _: &ServiceContext) -> Result<Value> {
        let gated = web::shape(initial, &["theme", "issuers", "acquirers"], &[])?;
        web::theme(&gated)?;
        let explicit = gated.get("interchange_bps").is_some();
        let mut s: CardnetState = web::load(&gated)?;
        if s.brand.is_empty() {
            s.brand = "Card Network".into();
        }
        if !explicit {
            s.interchange_bps = 180;
            s.interchange_fixed_cents = 10;
            s.network_bps = 13;
        }
        Ok(serde_json::to_value(s)?)
    }
    /// Issuers are the world's banks with a BIN; acquirers its payments processors.
    fn initialize_in(
        &self,
        initial: Value,
        context: &ServiceContext,
        world: &[ServiceDefinition],
    ) -> Result<Value> {
        let state = self.initialize(initial, context)?;
        let mut s: CardnetState = web::load(&state)?;
        for d in world {
            let brand = d
                .initial_state
                .get("brand")
                .and_then(Value::as_str)
                .unwrap_or(&d.id)
                .to_owned();
            let host = d.domains.first().cloned().unwrap_or_default();
            let member = Member {
                name: brand,
                host: host.clone(),
                node: d.node.clone(),
            };
            let bin = d
                .initial_state
                .get("bin")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if d.kind == "bank" && bin.len() == 6 {
                s.issuers.entry(bin.to_owned()).or_insert(member);
            } else if d.kind == "payments" && !host.is_empty() {
                s.acquirers.entry(host).or_insert(member);
            }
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
        let mut s: CardnetState = web::load(state)?;
        let path = web::path(r);
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let done = |response| {
            Ok(ServiceTransition {
                response,
                effects: vec![],
            })
        };
        if r.method == "GET" {
            return done(match parts.as_slice() {
                [""] => home(&s, &c.actor, c.tick)?,
                ["wallet", "pay"] => {
                    let q = |k: &str| web::query(r, k).unwrap_or_default();
                    sheet(&s, &c.actor, &q("acquirer"), &q("ref"), &q("return"))?
                }
                ["api", "disputes", id] => match s.disputes.get(*id) {
                    Some(d) => HttpResponse::json(200, d)?,
                    None => web::error(404, "no such dispute")?,
                },
                _ => web::error(404, "route not found")?,
            });
        }
        if r.method != "POST" {
            return done(web::error(405, "method not allowed")?);
        }
        let mut effects = vec![];
        // The sheet's form comes from the buyer's browser, not from a member's node.
        if parts.as_slice() == ["wallet", "pay"] {
            let b = web::body(r)?;
            let field = |k: &str| web::text(&b, k);
            let (acquirer, acquirer_ref, back) = (field("acquirer"), field("ref"), field("return"));
            let key = intent_key(&acquirer, &acquirer_ref);
            return match s.confirm(&c.actor, &key, &field("token"), c.tick, &mut effects) {
                Ok(intent) => {
                    web::save(state, &s)?;
                    Ok(ServiceTransition {
                        response: confirmed(&s, &c.actor, &intent, &back)?,
                        effects,
                    })
                }
                Err(e) => done(shell(&s, &c.actor).refused(
                    &e,
                    &web::html::href(
                        "/wallet/pay",
                        &[
                            ("acquirer", acquirer.as_str()),
                            ("ref", acquirer_ref.as_str()),
                            ("return", back.as_str()),
                        ],
                    ),
                )?),
            };
        }
        let body: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
        let acquirer = s.acquirer_at(&c.source);
        let issuer = s.issuer_at(&c.source);
        let outcome: std::result::Result<Value, String> = match (parts.as_slice(), acquirer, issuer)
        {
            (["authorize"], Some(a), _) => {
                let mut req: AuthRequest = serde_json::from_value(body).unwrap_or_default();
                // Only a token confirmed on the sheet pays as a wallet: an acquirer that
                // holds a card number cannot have the issuer skip its security code.
                req.wallet.clear();
                Ok(s.authorize(&a, &req, c.tick, &mut effects))
            }
            (["capture"], Some(a), _) => s.queue(&a, "sale", &body, c.tick, &mut effects),
            (["refund"], Some(a), _) => s.queue(&a, "refund", &body, c.tick, &mut effects),
            (["reverse"], Some(a), _) => s.queue(&a, "reversal", &body, c.tick, &mut effects),
            (["disputes", id, "evidence"], Some(a), _) => {
                let evidence: BTreeMap<String, String> = body
                    .get("evidence")
                    .and_then(|e| serde_json::from_value(e.clone()).ok())
                    .unwrap_or_default();
                s.evidence(&a, id, evidence, c.tick, &mut effects)
            }
            (["wallet", "intents"], Some(a), _) => s.register_intent(&a, &body, c.tick),
            (["tokens"], _, Some(bin)) => s.tokenize(&bin, &body),
            (["tokens", id, "remove"], _, Some(bin)) => s.remove_token(&bin, id),
            (["disputes"], _, Some(bin)) => {
                let d: Dispute = serde_json::from_value(body).unwrap_or_default();
                s.open_dispute(&bin, &d, c.tick, &mut effects)
            }
            _ => return done(web::error(403, "not a member of this network")?),
        };
        match outcome {
            Ok(v) => {
                web::save(state, &s)?;
                Ok(ServiceTransition {
                    response: HttpResponse::json(200, &v)?,
                    effects,
                })
            }
            Err(e) => done(web::error(400, e)?),
        }
    }
    fn on_effect(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        token: &str,
        result: &ServiceEffectResult,
    ) -> Result<Vec<ServiceEffect>> {
        let mut s: CardnetState = web::load(state)?;
        let mut effects = vec![];
        let (name, arg) = token.rsplit_once(':').unwrap_or((token, ""));
        match result {
            ServiceEffectResult::Timer { .. } => {
                s.armed.remove(&format!("{name}@{arg}"));
                if name == "cutoff" {
                    s.cutoff(c.tick, &mut effects);
                } else if let Some(id) = name.strip_prefix("due-") {
                    s.decide(id, true, c.tick, &mut effects);
                } else if let Some(id) = name.strip_prefix("review-") {
                    s.decide(id, false, c.tick, &mut effects);
                }
            }
            ServiceEffectResult::Http { result } => {
                if name == "auth" {
                    let answer = match result {
                        Ok(r) if (200..300).contains(&r.status) => {
                            serde_json::from_slice::<AuthResult>(&r.body).ok()
                        }
                        _ => None,
                    };
                    s.answered(arg, answer, &mut effects);
                }
            }
        }
        web::save(state, &s)?;
        Ok(effects)
    }
}

fn shell<'a>(s: &'a CardnetState, actor: &'a str) -> Shell<'a> {
    Shell(cw_service_common::desk::Shell {
        brand: &s.brand,
        mark: "N",
        skin: "cardnet",
        theme: &s.theme,
        actor,
        nav: vec![("nav-home", "/".into(), "Network")],
    })
}

/// The payment sheet: what the buyer is paying, and one button per card of theirs in the
/// intent's wallet. Nothing to type: the card's number never leaves the network.
fn sheet(
    s: &CardnetState,
    actor: &str,
    acquirer: &str,
    acquirer_ref: &str,
    back: &str,
) -> Result<HttpResponse> {
    let shell = shell(s, actor);
    let Some(intent) = s
        .intents
        .get(&intent_key(acquirer, acquirer_ref))
        .filter(|i| i.status == "open")
    else {
        return shell.page(
            "Wallet payment",
            "",
            vec![div("card")
                .child(el("h1").id("lead").text("Wallet payment"))
                .child(el("p").id("sheet-missing").text(
                    "There is no payment waiting to be confirmed here. Start again from the \
                     merchant's checkout.",
                ))],
        );
    };
    let name = wallet_name(&intent.wallet).unwrap_or("Wallet");
    let amount = money(intent.amount_cents);
    let mine: Vec<&Token> = s
        .tokens
        .values()
        .filter(|t| {
            !actor.is_empty()
                && t.holder == actor
                && t.wallet == intent.wallet
                && t.status == "active"
        })
        .collect();
    let card = div("card")
        .child(el("h2").text("Pay with"))
        .when(mine.is_empty(), |n| {
            n.child(el("p").id("sheet-none").text(format!(
                "You have no card in {name}. Add one on the Cards page of the bank that \
                 issued your card, then come back to this page."
            )))
            .child(el("p").class("muted").each(&s.issuers, |(bin, m)| {
                el("span")
                    .child(link(
                        &format!("sheet-bank-{bin}"),
                        format!("http://{}/cards", m.host),
                        format!("{} Cards", m.name),
                    ))
                    .text(" ")
            }))
        })
        .each(mine, |t| {
            let id = format!("sheet-{}", t.id);
            form(&id, "/wallet/pay", "post")
                .child(hidden("acquirer", acquirer))
                .child(hidden("ref", acquirer_ref))
                .child(hidden("token", &t.id))
                .child(hidden("return", back))
                .child(button(
                    &format!("{id}-go"),
                    format!("Pay {amount} with {name}, card ending {}", t.last4),
                ))
        });
    shell.page(
        name,
        "",
        vec![
            div("head").child(
                div("")
                    .child(el("h1").id("lead").text(name))
                    .child(
                        el("p")
                            .class("sub")
                            .id("sheet-merchant")
                            .text(format!("Paying {}", intent.merchant)),
                    )
                    .child(
                        el("p")
                            .class("sub")
                            .id("sheet-amount")
                            .text(amount.as_str()),
                    ),
            ),
            card,
        ],
    )
}

/// What the buyer reads after pressing Pay: the merchant, not this page, shows the result.
fn confirmed(s: &CardnetState, actor: &str, intent: &Intent, back: &str) -> Result<HttpResponse> {
    let name = wallet_name(&intent.wallet).unwrap_or("Wallet");
    shell(s, actor).page(
        name,
        "",
        vec![
            div("head").child(
                div("")
                    .child(el("h1").id("lead").text(name))
                    .child(
                        el("p")
                            .class("sub")
                            .id("sheet-merchant")
                            .text(format!("Paying {}", intent.merchant)),
                    )
                    .child(
                        el("p")
                            .class("sub")
                            .id("sheet-amount")
                            .text(money(intent.amount_cents)),
                    ),
            ),
            div("card")
                .child(el("p").id("sheet-done").text(format!(
                    "Confirmed with {name}. The merchant will show the result."
                )))
                // Only a plain web address is offered as the way back.
                .when(back.starts_with("http://"), |n| {
                    n.child(link("sheet-return", back, "Return to the merchant"))
                }),
        ],
    )
}

fn home(s: &CardnetState, actor: &str, now: u64) -> Result<HttpResponse> {
    let shell = shell(s, actor);
    let row = |cells: Vec<String>| el("tr").each(cells, |c| el("td").text(c));
    let issuers = el("table")
        .id("issuers")
        .child(
            el("tr")
                .child(el("th").text("BIN"))
                .child(el("th").text("Issuer")),
        )
        .each(&s.issuers, |(bin, m)| {
            row(vec![bin.clone(), m.name.clone()]).id(format!("bin-{bin}"))
        });
    let queued: i64 = s
        .clearing
        .values()
        .filter(|i| i.status == "queued")
        .map(|i| i.clearing.amount_cents)
        .sum();
    let open = s
        .disputes
        .values()
        .filter(|d| d.status == "needs_response" || d.status == "under_review")
        .count();
    shell.page(
        "Network",
        "nav-home",
        vec![
            div("head").child(
                div("")
                    .child(el("h1").id("title").text(s.brand.as_str()))
                    .child(el("p").class("sub").id("today").text(format!(
                        "{} · clearing cut-off 18:00 on business days · interchange {}.{:02}% + {}",
                        time::stamp(now),
                        s.interchange_bps / 100,
                        s.interchange_bps % 100,
                        money(s.interchange_fixed_cents)
                    ))),
            ),
            div("card").child(el("h2").text("Issuers")).child(issuers),
            div("card")
                .child(el("h2").text("Today"))
                .child(el("p").id("queued").text(format!(
                    "{} awaiting clearing; {} authorizations carried; {open} open chargebacks",
                    money(queued),
                    s.authorizations.len()
                ))),
        ],
    )
}
