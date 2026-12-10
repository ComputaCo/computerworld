//! The bank on the payment rails: account and routing numbers, holds, ACH origination
//! with cut-offs, receiving and returning ACH, Fedwire, a card issuer's authorizations and
//! clearing, chargebacks, overdraft rules and the bank-feed API accounting software reads.
//!
//! Timing is the world clock's. An ACH entry waits for the bank's next cut-off (10:00 and
//! 16:00 on business days unless the seed says otherwise), goes to the operator in a file,
//! and settles at the operator's window; until then the money is a hold and a pending line.
//! A wire leaves at once on a business day before 17:00 and is final. A card
//! authorization is a hold for up to seven days, until the network clears the sale.
//!
//! Every message from the rails is authenticated by the node it came from: only the
//! operator's node may deliver ACH or wires, only the card network's may authorize.
use crate::{Account, BankState, Transaction};
use cw_finance_rails::{self as rails, time, AchDelivery, AchEntry, AchFile, AuthRequest};
use cw_finance_rails::{AuthResult, Clearing, Dispute, Wire};
use cw_protocol::{HttpRequest, ServiceDefinition};
use cw_sdk::ServiceEffect;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Cut-offs when the seed names none: 10:00 and 16:00.
pub const DEFAULT_CUTOFFS: [u32; 2] = [600, 960];
/// Wires accepted for same-day sending until 17:00; Fedwire opens at 09:00 for the rest.
pub const WIRE_CUTOFF: u32 = 17 * 60;
pub const WIRE_OPEN: u32 = 9 * 60;
/// An authorization the merchant never clears falls off after seven days.
pub const AUTH_HOLD_DAYS: u64 = 7;
/// A customer may call a debit unauthorized this long after it posted.
pub const UNAUTHORIZED_DAYS: u64 = 60;
/// At most this many overdraft fees on one day, as Reg E disclosures usually promise.
pub const OVERDRAFT_FEES_PER_DAY: usize = 3;

/// Where another institution answers, and the node its messages come from.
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
    pub(crate) fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.host)
    }
}
/// One ACH entry as this bank keeps it, from either side.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AchRecord {
    pub id: String,
    /// `originated` (our customer sent it), `received` (it came to our customer), or
    /// `return` (our return of a received entry).
    pub side: String,
    pub account: String,
    pub entry: AchEntry,
    /// `scheduled` -> `sent` -> `settled`; `returned` once a return lands; `posted` or
    /// `returned` for a received entry.
    pub status: String,
    pub created: u64,
    pub submit_at: u64,
    pub sent: u64,
    pub settled: u64,
    pub return_code: String,
    pub return_reason: String,
    pub hold: String,
    pub tx: String,
    pub batch: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WireRecord {
    pub id: String,
    /// `out` or `in`.
    pub direction: String,
    pub account: String,
    pub wire: Wire,
    /// `scheduled`, `sent`, `completed`, `rejected`, `received`, `returned`.
    pub status: String,
    pub created: u64,
    pub sent: u64,
    pub fee_cents: i64,
    pub tx: String,
}
/// Money set aside from the available balance: a card authorization, an ACH credit
/// waiting to settle.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hold {
    pub id: String,
    pub account: String,
    pub amount_cents: i64,
    pub reason: String,
    pub created: u64,
    pub expires: u64,
    /// `active` or `released`.
    pub status: String,
    pub released: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Card {
    pub id: String,
    pub pan: String,
    pub account: String,
    pub holder: String,
    /// `MM/YY`.
    pub expiry: String,
    pub cvc: String,
    /// `active`, `frozen` or `closed`.
    pub status: String,
    /// The device wallets this card is in, each with the network's token for it:
    /// `apple` or `google` -> token id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub wallets: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CardAuth {
    pub id: String,
    pub card: String,
    pub account: String,
    pub network_ref: String,
    pub amount_cents: i64,
    pub merchant: String,
    pub code: String,
    pub auth_code: String,
    /// `approved`, `declined`, `cleared`, `reversed`, `expired`.
    pub status: String,
    pub created: u64,
    pub hold: String,
    pub tx: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CardDispute {
    pub id: String,
    pub account: String,
    pub tx: String,
    pub network_ref: String,
    pub network_id: String,
    pub reason_code: String,
    pub amount_cents: i64,
    /// `submitted` (with provisional credit), then `won` (the cardholder keeps the credit)
    /// or `lost` (the merchant's evidence prevailed and the credit is reversed).
    pub status: String,
    pub created: u64,
    pub decided: u64,
    pub provisional_tx: String,
}

fn opt_text(b: &Value, k: &str) -> String {
    b.get(k)
        .and_then(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| (!v.is_null()).then(|| v.to_string()))
        })
        .unwrap_or_default()
        .trim()
        .to_owned()
}
fn cents_of(b: &Value, k: &str) -> i64 {
    match b.get(k) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}
pub(crate) fn post_json(url: String, body: &impl Serialize) -> HttpRequest {
    let mut r = HttpRequest::get(url);
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(body).unwrap_or_default();
    r
}

impl BankState {
    /// The operators and card network this bank is wired to, read from the world's
    /// services when the seed does not name them.
    pub fn connect(&mut self, world: &[ServiceDefinition]) {
        let find = |kind: &str| {
            world.iter().find(|d| d.kind == kind).map(|d| Peer {
                host: d.domains.first().cloned().unwrap_or_default(),
                node: d.node.clone(),
            })
        };
        if self.sepa_operator.is_empty() && !self.bic.is_empty() {
            self.sepa_operator = find("sepa").unwrap_or_default();
        }
        if self.routing_number.is_empty() && self.bin.is_empty() {
            return;
        }
        if self.operator.is_empty() && !self.routing_number.is_empty() {
            self.operator = find("clearing").unwrap_or_default();
        }
        if self.cardnet.is_empty() && !self.bin.is_empty() {
            self.cardnet = find("cardnet").unwrap_or_default();
        }
    }
    pub fn fee(&self, name: &str) -> i64 {
        self.fees.get(name).copied().unwrap_or(match name {
            "wire_out" => 2_500,
            "wire_in" => 1_500,
            "overdraft" => 3_500,
            "nsf" => 3_500,
            _ => 0,
        })
    }
    pub(crate) fn cutoffs(&self) -> Vec<u32> {
        if self.ach_cutoffs.is_empty() {
            DEFAULT_CUTOFFS.to_vec()
        } else {
            self.ach_cutoffs.clone()
        }
    }
    pub(crate) fn take(&mut self, counter: &str) -> u64 {
        let n = self.next.entry(counter.to_owned()).or_insert(1);
        let v = *n;
        *n += 1;
        v
    }
    pub fn account_by_number(&self, number: &str) -> Option<&Account> {
        self.accounts
            .values()
            .find(|a| !a.number.is_empty() && a.number == number)
    }
    pub(crate) fn holder_name(&self, a: &Account) -> String {
        if a.holder.is_empty() {
            a.name.clone()
        } else {
            a.holder.clone()
        }
    }
    /// The name a payment between two customers shows the other side: the legal name on
    /// the account, or its owner when the account carries none.
    pub(crate) fn party_name(a: &Account) -> &str {
        if a.holder.is_empty() {
            &a.owner
        } else {
            &a.holder
        }
    }
    /// A customer of this bank by what a payer types: the account number, or its id.
    pub fn account_for_send(&self, to: &str) -> Option<&Account> {
        let to = to.trim();
        if to.is_empty() {
            return None;
        }
        self.account_by_number(to).or_else(|| self.accounts.get(to))
    }
    /// A payment to another customer of this bank ("on us"): no network carries it, so
    /// both legs post at once under one reference, or neither does.
    pub fn send(
        &mut self,
        actor: &str,
        from_account: &str,
        to: &str,
        amount: i64,
        memo: &str,
        tick: u64,
    ) -> Result<Value, String> {
        let source = self.account(actor, from_account)?.clone();
        let open = |a: &Account| a.status.is_empty() || a.status == "open";
        if !open(&source) {
            return Err(format!("the account is {}", source.status));
        }
        if amount <= 0 {
            return Err("amount must be positive".into());
        }
        let Some(target) = self.account_for_send(to).cloned() else {
            return Err(format!("no account {} at {}", to.trim(), self.brand));
        };
        if target.id == source.id {
            return Err("choose an account other than the one you are sending from".into());
        }
        if !open(&target) {
            return Err("the recipient's account cannot receive payments".into());
        }
        if source.available_cents < amount {
            return Err("insufficient available funds".into());
        }
        let reference = format!("P2P-{}", self.take("send"));
        let memo = memo.trim();
        let address = |a: &Account| {
            if a.number.is_empty() {
                a.id.clone()
            } else {
                a.number.clone()
            }
        };
        let debit = self.post_rail(
            &source.id,
            -amount,
            &format!("SENT TO {}", Self::party_name(&target).to_ascii_uppercase()),
            "Transfer",
            memo,
            "send",
            &reference,
            tick,
        );
        let credit = self.post_rail(
            &target.id,
            amount,
            &format!(
                "RECEIVED FROM {}",
                Self::party_name(&source).to_ascii_uppercase()
            ),
            "Transfer",
            memo,
            "send",
            &reference,
            tick,
        );
        for (tx, other) in [(debit, address(&target)), (credit, address(&source))] {
            if let Some(t) = self.transactions.get_mut(&tx) {
                t.counterparty = other;
            }
        }
        Ok(
            json!({"reference": reference, "from": source.id, "to": target.id,
                  "amount_cents": amount, "memo": memo}),
        )
    }
    /// Sets money aside; the available balance drops, the balance does not.
    pub fn hold(
        &mut self,
        account: &str,
        amount: i64,
        reason: &str,
        tick: u64,
        expires: u64,
    ) -> String {
        let id = format!("hold-{}", self.take("hold"));
        if let Some(a) = self.accounts.get_mut(account) {
            a.hold_cents += amount;
            a.resync();
        }
        self.holds.insert(
            id.clone(),
            Hold {
                id: id.clone(),
                account: account.to_owned(),
                amount_cents: amount,
                reason: reason.to_owned(),
                created: tick,
                expires,
                status: "active".into(),
                released: 0,
            },
        );
        id
    }
    pub fn release(&mut self, hold: &str, tick: u64) {
        let Some(h) = self.holds.get_mut(hold).filter(|h| h.status == "active") else {
            return;
        };
        h.status = "released".into();
        h.released = tick;
        let (account, amount) = (h.account.clone(), h.amount_cents);
        if let Some(a) = self.accounts.get_mut(&account) {
            a.hold_cents -= amount;
            a.resync();
        }
    }
    /// A line that shows but does not move the balance yet.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pending_line(
        &mut self,
        account: &str,
        amount: i64,
        merchant: &str,
        category: &str,
        memo: &str,
        kind: &str,
        reference: &str,
        tick: u64,
    ) -> String {
        let id = self.take_tx_id();
        self.transactions.insert(
            id.clone(),
            Transaction {
                id: id.clone(),
                account: account.to_owned(),
                tick,
                date: time::date_of(tick),
                merchant: merchant.to_owned(),
                category: category.to_owned(),
                amount_cents: amount,
                memo: memo.to_owned(),
                pending: true,
                kind: kind.to_owned(),
                reference: reference.to_owned(),
                ..Default::default()
            },
        );
        id
    }
    /// The pending line becomes a posted one, for `amount`, and the balance moves.
    pub(crate) fn post_pending(&mut self, tx: &str, amount: i64, tick: u64) {
        let Some(t) = self.transactions.get_mut(tx).filter(|t| t.pending) else {
            return;
        };
        t.pending = false;
        t.amount_cents = amount;
        t.tick = tick;
        t.date = time::date_of(tick);
        let account = t.account.clone();
        if let Some(a) = self.accounts.get_mut(&account) {
            a.balance_cents += amount;
            a.resync();
        }
    }
    /// A posted line, with what kind of movement it was and its network reference.
    #[allow(clippy::too_many_arguments)]
    pub fn post_rail(
        &mut self,
        account: &str,
        amount: i64,
        merchant: &str,
        category: &str,
        memo: &str,
        kind: &str,
        reference: &str,
        tick: u64,
    ) -> String {
        let id = self.post_leg(account, amount, merchant, category, memo, tick);
        if let Some(t) = self.transactions.get_mut(&id) {
            t.kind = kind.to_owned();
            t.reference = reference.to_owned();
        }
        id
    }
    /// An overdraft fee when a posting took a deposit account below zero, at most three a day.
    fn overdraft_check(&mut self, account: &str, tick: u64) {
        let Some(a) = self.accounts.get(account) else {
            return;
        };
        if a.credit() || a.balance_cents >= 0 {
            return;
        }
        let today = time::date_of(tick);
        let charged = self
            .transactions
            .values()
            .filter(|t| t.account == account && t.kind == "fee" && t.date == today)
            .filter(|t| t.merchant == "OVERDRAFT FEE")
            .count();
        if charged < OVERDRAFT_FEES_PER_DAY {
            let fee = self.fee("overdraft");
            self.post_rail(
                account,
                -fee,
                "OVERDRAFT FEE",
                "Fees",
                "Paid item into overdraft",
                "fee",
                "",
                tick,
            );
        }
    }
    pub(crate) fn arm(&mut self, at: u64, now: u64, token: &str, effects: &mut Vec<ServiceEffect>) {
        let key = format!("{token}@{at}");
        if self.armed.insert(key) {
            effects.push(ServiceEffect::Schedule {
                delay_us: at.saturating_sub(now),
                token: format!("{token}:{at}"),
                data: Value::Null,
            });
        }
    }
    fn trace(&mut self) -> String {
        let n = self.take("trace");
        format!(
            "{}{n:07}",
            &self.routing_number[..8.min(self.routing_number.len())]
        )
    }

    // ----- ACH origination -----
    /// One entry from a customer's account, waiting for the next cut-off.
    #[allow(clippy::too_many_arguments)]
    pub fn originate_ach(
        &mut self,
        actor: &str,
        account: &str,
        direction: &str,
        routing: &str,
        number: &str,
        name: &str,
        amount: i64,
        description: &str,
        addenda: &str,
        same_day: bool,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> Result<String, String> {
        if self.operator.is_empty() || self.routing_number.is_empty() {
            return Err("this bank does not send ACH payments".into());
        }
        let a = self.account(actor, account)?.clone();
        if a.credit() {
            return Err("ACH payments are sent from a deposit account".into());
        }
        if !a.status.is_empty() && a.status != "open" {
            return Err(format!("the account is {}", a.status));
        }
        if amount <= 0 {
            return Err("amount must be positive".into());
        }
        if !rails::routing::valid(routing) {
            return Err(format!("{routing} is not a valid routing number"));
        }
        let digits: String = number.chars().filter(|c| !c.is_whitespace()).collect();
        if digits.len() < 4 || digits.len() > 17 || !digits.chars().all(|c| c.is_ascii_digit()) {
            return Err("the account number must be 4 to 17 digits".into());
        }
        if name.trim().is_empty() {
            return Err("name the account holder you are paying".into());
        }
        let direction = match direction.trim().to_ascii_lowercase().as_str() {
            "" | "credit" | "send" | "push" => "credit",
            "debit" | "collect" | "pull" => "debit",
            other => return Err(format!("{other} is not credit or debit")),
        };
        if direction == "debit" && !a.ach_origination {
            return Err(
                "collecting by ACH debit needs an origination agreement on this account".into(),
            );
        }
        if direction == "credit" && a.available_cents < amount {
            return Err("insufficient available funds".into());
        }
        let submit_at = time::next_at(tick, &self.cutoffs(), true);
        let settle_day = time::next_business_day(time::day_of(submit_at));
        let trace = self.trace();
        let description: String = description
            .trim()
            .to_ascii_uppercase()
            .chars()
            .take(10)
            .collect();
        let entry = AchEntry {
            trace: trace.clone(),
            direction: direction.into(),
            sec: if a.ach_origination { "CCD" } else { "PPD" }.into(),
            amount_cents: amount,
            company_name: self.holder_name(&a),
            description: if description.is_empty() {
                "PAYMENT".into()
            } else {
                description
            },
            origin_routing: self.routing_number.clone(),
            origin_account: a.number.clone(),
            receiver_routing: routing.to_owned(),
            receiver_account: digits,
            receiver_name: name.trim().to_owned(),
            addenda: addenda.trim().to_owned(),
            effective_date: time::date(settle_day),
            same_day,
            ..Default::default()
        };
        let id = format!("ach-{}", self.take("ach"));
        let (hold, tx) = if direction == "credit" {
            let hold = self.hold(account, amount, &format!("ACH {trace}"), tick, 0);
            let tx = self.pending_line(
                account,
                -amount,
                &format!("ACH TO {}", entry.receiver_name.to_ascii_uppercase()),
                "Transfer",
                &format!("{} {} trace {trace}", entry.description, entry.addenda),
                "ach",
                &trace,
                tick,
            );
            (hold, tx)
        } else {
            let tx = self.pending_line(
                account,
                amount,
                &format!("ACH FROM {}", entry.receiver_name.to_ascii_uppercase()),
                "Transfer",
                &format!("{} {} trace {trace}", entry.description, entry.addenda),
                "ach",
                &trace,
                tick,
            );
            (String::new(), tx)
        };
        self.ach.insert(
            id.clone(),
            AchRecord {
                id: id.clone(),
                side: "originated".into(),
                account: account.to_owned(),
                entry,
                status: "scheduled".into(),
                created: tick,
                submit_at,
                hold,
                tx,
                ..Default::default()
            },
        );
        self.arm(submit_at, tick, "cutoff", effects);
        Ok(id)
    }
    /// At a cut-off: every scheduled entry (and every return we owe) goes in one file.
    pub fn cutoff(&mut self, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let due: Vec<String> = self
            .ach
            .values()
            .filter(|r| r.status == "scheduled" && r.submit_at <= tick)
            .map(|r| r.id.clone())
            .collect();
        if due.is_empty() || self.operator.is_empty() {
            return;
        }
        let batch = format!("file-{}", self.take("file"));
        let mut entries = vec![];
        for id in &due {
            if let Some(r) = self.ach.get_mut(id) {
                r.status = "sent".into();
                r.sent = tick;
                r.batch = batch.clone();
                entries.push(r.entry.clone());
            }
        }
        let file = AchFile {
            routing: self.routing_number.clone(),
            entries,
        };
        effects.push(ServiceEffect::Http {
            request: post_json(self.operator.url("/ach/files"), &file),
            reply_token: format!("file:{batch}"),
        });
    }
    /// The operator refused a file outright: its entries wait for the next cut-off.
    pub fn file_failed(&mut self, batch: &str, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let next = time::next_at(tick, &self.cutoffs(), true);
        let mut any = false;
        for r in self
            .ach
            .values_mut()
            .filter(|r| r.batch == batch && r.status == "sent")
        {
            r.status = "scheduled".into();
            r.submit_at = next;
            any = true;
        }
        if any {
            self.arm(next, tick, "cutoff", effects);
        }
    }
    fn record_by_trace(&self, trace: &str, side: &str) -> Option<String> {
        self.ach
            .values()
            .find(|r| r.entry.trace == trace && r.side == side)
            .map(|r| r.id.clone())
    }
    /// The operator's delivery at a settlement window.
    pub fn deliver_ach(
        &mut self,
        d: &AchDelivery,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> Value {
        let mut settled = 0;
        // A file's entries settle together; entries that share one offset line (a batch)
        // post it once, for their sum.
        let mut offsets: BTreeMap<String, i64> = BTreeMap::new();
        for trace in &d.settled {
            if let Some(id) = self.record_by_trace(trace, "originated") {
                let r = self.ach[&id].clone();
                if r.status != "sent" {
                    continue;
                }
                let amount = r.entry.amount_cents;
                if r.entry.direction == "credit" {
                    self.release(&r.hold, tick);
                    *offsets.entry(r.tx.clone()).or_default() -= amount;
                } else {
                    *offsets.entry(r.tx.clone()).or_default() += amount;
                }
                let r = self.ach.get_mut(&id).unwrap();
                r.status = "settled".into();
                r.settled = tick;
                settled += 1;
            } else if let Some(id) = self.record_by_trace(trace, "return") {
                let r = self.ach.get_mut(&id).unwrap();
                r.status = "settled".into();
                r.settled = tick;
            }
        }
        for (tx, sum) in offsets {
            self.post_pending(&tx, sum, tick);
        }
        let (mut posted, mut returned) = (0, 0);
        for e in &d.receive {
            if e.is_return() {
                self.take_return(e, tick);
                continue;
            }
            match self.receive_entry(e, tick, effects) {
                true => posted += 1,
                false => returned += 1,
            }
        }
        json!({"settled": settled, "posted": posted, "returned": returned})
    }
    /// A return of one of our own entries: the money goes back where it came from.
    fn take_return(&mut self, e: &AchEntry, tick: u64) {
        let Some(id) = self.record_by_trace(&e.return_of, "originated") else {
            return;
        };
        let r = self.ach[&id].clone();
        if r.status == "returned" {
            return;
        }
        let amount = r.entry.amount_cents;
        let reason = rails::return_reason(&e.return_code);
        let what = format!(
            "ACH RETURN {} {}",
            e.return_code,
            r.entry.receiver_name.to_ascii_uppercase()
        );
        let memo = format!(
            "{reason}: {} {} trace {}",
            r.entry.description, r.entry.addenda, r.entry.trace
        );
        if r.status == "sent" {
            // Returned before it settled (an unroutable entry): nothing posted, so the hold
            // goes, and so does its pending line, or its share of a batch's.
            self.release(&r.hold, tick);
            let shared = self.ach.values().any(|o| o.id != id && o.tx == r.tx);
            let signed = if r.entry.direction == "credit" {
                -amount
            } else {
                amount
            };
            match self.transactions.get_mut(&r.tx) {
                Some(t) if t.pending && shared => t.amount_cents -= signed,
                Some(t) if t.pending => {
                    self.transactions.remove(&r.tx);
                }
                _ => {}
            }
        } else if r.entry.direction == "credit" {
            self.post_rail(
                &r.account, amount, &what, "Transfer", &memo, "ach", &e.trace, tick,
            );
        } else {
            self.post_rail(
                &r.account, -amount, &what, "Transfer", &memo, "ach", &e.trace, tick,
            );
            self.overdraft_check(&r.account, tick);
        }
        let rec = self.ach.get_mut(&id).unwrap();
        rec.status = "returned".into();
        rec.return_code = e.return_code.clone();
        rec.return_reason = reason.into();
        rec.settled = rec.settled.max(tick);
    }
    /// An entry for one of our customers: posted, or returned with the reason.
    fn receive_entry(&mut self, e: &AchEntry, tick: u64, effects: &mut Vec<ServiceEffect>) -> bool {
        let found = self
            .account_by_number(&e.receiver_account)
            .filter(|a| !a.credit())
            .cloned();
        let code = match &found {
            None => Some("R03"),
            Some(a) if a.status == "closed" => Some("R02"),
            Some(a) if a.status == "frozen" => Some("R16"),
            Some(a)
                if e.direction == "debit"
                    && a.available_cents + a.overdraft_limit_cents < e.amount_cents =>
            {
                Some("R01")
            }
            _ => None,
        };
        let id = format!("ach-{}", self.take("ach"));
        let account = found.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        let mut rec = AchRecord {
            id: id.clone(),
            side: "received".into(),
            account: account.clone(),
            entry: e.clone(),
            created: tick,
            settled: tick,
            ..Default::default()
        };
        if let Some(code) = code {
            rec.status = "returned".into();
            rec.return_code = code.into();
            rec.return_reason = rails::return_reason(code).into();
            if code == "R01" {
                let fee = self.fee("nsf");
                if fee > 0 {
                    self.post_rail(
                        &account,
                        -fee,
                        "RETURNED ITEM FEE",
                        "Fees",
                        &format!("ACH debit from {} returned unpaid (R01)", e.company_name),
                        "fee",
                        &e.trace,
                        tick,
                    );
                }
            }
            self.ach.insert(id, rec);
            self.queue_return(e, code, tick, effects);
            return false;
        }
        let (sign, word) = if e.direction == "credit" {
            (1, "ACH CREDIT")
        } else {
            (-1, "ACH DEBIT")
        };
        rec.tx = self.post_rail(
            &account,
            sign * e.amount_cents,
            &format!("{word} {}", e.company_name.to_ascii_uppercase()),
            if e.description == "PAYROLL" {
                "Income"
            } else {
                "Transfer"
            },
            &format!("{} {} trace {}", e.description, e.addenda, e.trace).replace("  ", " "),
            "ach",
            &e.trace,
            tick,
        );
        rec.status = "posted".into();
        self.ach.insert(id, rec);
        if sign < 0 {
            self.overdraft_check(&account, tick);
        }
        true
    }
    /// A customer tells the bank a posted ACH debit was not authorized (R10), within
    /// sixty days of it: the bank puts the money back at once and returns the entry to
    /// its originator through the operator.
    pub fn dispute_debit(
        &mut self,
        actor: &str,
        tx: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> Result<String, String> {
        let t = self
            .transactions
            .get(tx)
            .cloned()
            .ok_or("no such transaction")?;
        self.account(actor, &t.account)?;
        let id = self
            .ach
            .values()
            .find(|r| r.tx == tx && r.side == "received" && r.entry.direction == "debit")
            .map(|r| r.id.clone())
            .ok_or("only an ACH debit can be disputed as unauthorized")?;
        let r = self.ach[&id].clone();
        if r.status != "posted" {
            return Err("this debit was already returned".into());
        }
        if tick > r.created + UNAUTHORIZED_DAYS * time::US_PER_DAY {
            return Err("a debit is disputed within 60 days of its posting".into());
        }
        self.post_rail(
            &r.account,
            r.entry.amount_cents,
            &format!(
                "ACH RETURN R10 {}",
                r.entry.company_name.to_ascii_uppercase()
            ),
            "Transfer",
            &format!(
                "{}: {} {} trace {}",
                rails::return_reason("R10"),
                r.entry.description,
                r.entry.addenda,
                r.entry.trace
            ),
            "ach",
            &r.entry.trace,
            tick,
        );
        let rec = self.ach.get_mut(&id).ok_or("no such entry")?;
        rec.status = "returned".into();
        rec.return_code = "R10".into();
        rec.return_reason = rails::return_reason("R10").into();
        self.queue_return(&r.entry, "R10", tick, effects);
        Ok(id)
    }
    fn queue_return(
        &mut self,
        e: &AchEntry,
        code: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) {
        let submit_at = time::next_at(tick, &self.cutoffs(), true);
        let trace = self.trace();
        let entry = AchEntry {
            trace,
            direction: e.direction.clone(),
            sec: e.sec.clone(),
            amount_cents: e.amount_cents,
            company_name: e.receiver_name.clone(),
            description: e.description.clone(),
            origin_routing: self.routing_number.clone(),
            origin_account: e.receiver_account.clone(),
            receiver_routing: e.origin_routing.clone(),
            receiver_account: e.origin_account.clone(),
            receiver_name: e.company_name.clone(),
            addenda: e.addenda.clone(),
            effective_date: time::date(time::next_business_day(time::day_of(submit_at))),
            same_day: false,
            return_of: e.trace.clone(),
            return_code: code.into(),
        };
        let id = format!("ach-{}", self.take("ach"));
        self.ach.insert(
            id.clone(),
            AchRecord {
                id,
                side: "return".into(),
                entry,
                status: "scheduled".into(),
                created: tick,
                submit_at,
                return_code: code.into(),
                return_reason: rails::return_reason(code).into(),
                ..Default::default()
            },
        );
        self.arm(submit_at, tick, "cutoff", effects);
    }

    // ----- Fedwire -----
    #[allow(clippy::too_many_arguments)]
    pub fn originate_wire(
        &mut self,
        actor: &str,
        account: &str,
        routing: &str,
        number: &str,
        name: &str,
        amount: i64,
        memo: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> Result<String, String> {
        if self.operator.is_empty() || self.routing_number.is_empty() {
            return Err("this bank does not send wires".into());
        }
        let a = self.account(actor, account)?.clone();
        if a.credit() {
            return Err("wires are sent from a deposit account".into());
        }
        if amount <= 0 {
            return Err("amount must be positive".into());
        }
        if !rails::routing::valid(routing) {
            return Err(format!("{routing} is not a valid routing number"));
        }
        if name.trim().is_empty() || number.trim().is_empty() {
            return Err("a wire needs the beneficiary's name and account number".into());
        }
        let fee = self.fee("wire_out");
        if a.available_cents < amount + fee {
            return Err(format!(
                "insufficient available funds for the wire and its {} fee",
                self.money(fee)
            ));
        }
        let id = format!("wire-{}", self.take("wire"));
        let wire = Wire {
            reference: format!("{}{}", &self.routing_number[..4], id.to_ascii_uppercase()),
            amount_cents: amount,
            sender_routing: self.routing_number.clone(),
            sender_account: a.number.clone(),
            sender_name: self.holder_name(&a),
            receiver_routing: routing.to_owned(),
            receiver_account: number.trim().to_owned(),
            receiver_name: name.trim().to_owned(),
            memo: memo.trim().to_owned(),
            ..Default::default()
        };
        let tx = self.post_rail(
            account,
            -amount,
            &format!("WIRE TO {}", wire.receiver_name.to_ascii_uppercase()),
            "Transfer",
            &format!("{} ref {}", wire.memo, wire.reference),
            "wire",
            &wire.reference,
            tick,
        );
        self.post_rail(
            account,
            -fee,
            "WIRE TRANSFER FEE",
            "Fees",
            &format!("Outgoing wire {}", wire.reference),
            "fee",
            &wire.reference,
            tick,
        );
        let day = time::day_of(tick);
        let open = time::is_business_day(day)
            && (WIRE_OPEN..WIRE_CUTOFF).contains(&time::minute_of_day(tick));
        let mut rec = WireRecord {
            id: id.clone(),
            direction: "out".into(),
            account: account.to_owned(),
            wire,
            status: "scheduled".into(),
            created: tick,
            fee_cents: fee,
            tx,
            ..Default::default()
        };
        if open {
            rec.status = "sent".into();
            rec.sent = tick;
            effects.push(ServiceEffect::Http {
                request: post_json(self.operator.url("/wires"), &rec.wire),
                reply_token: format!("wire:{id}"),
            });
        } else {
            let at = time::tick_at(time::business_day_on_or_after(day + 1), WIRE_OPEN);
            let at = if time::is_business_day(day) && time::minute_of_day(tick) < WIRE_OPEN {
                time::tick_at(day, WIRE_OPEN)
            } else {
                at
            };
            self.wires.insert(id.clone(), rec);
            self.arm(at, tick, "wires", effects);
            return Ok(id);
        }
        self.wires.insert(id.clone(), rec);
        Ok(id)
    }
    pub fn send_scheduled_wires(&mut self, tick: u64, effects: &mut Vec<ServiceEffect>) {
        for r in self.wires.values_mut().filter(|r| r.status == "scheduled") {
            r.status = "sent".into();
            r.sent = tick;
            effects.push(ServiceEffect::Http {
                request: post_json(format!("http://{}/wires", self.operator.host), &r.wire),
                reply_token: format!("wire:{}", r.id),
            });
        }
    }
    /// The operator's answer to a wire we sent: its IMAD, or a refusal that unwinds it.
    pub fn wire_answered(&mut self, id: &str, ok: bool, body: &Value, tick: u64) {
        let Some(r) = self.wires.get(id).cloned() else {
            return;
        };
        if ok {
            let w = self.wires.get_mut(id).unwrap();
            w.status = "completed".into();
            w.wire.imad = opt_text(body, "imad");
            return;
        }
        // Refused before it moved (an unknown routing number): the bank reverses it, fee too.
        self.post_rail(
            &r.account,
            r.wire.amount_cents + r.fee_cents,
            "WIRE REVERSAL",
            "Transfer",
            &format!(
                "Wire {} refused: {}",
                r.wire.reference,
                opt_text(body, "error")
            ),
            "wire",
            &r.wire.reference,
            tick,
        );
        self.wires.get_mut(id).unwrap().status = "rejected".into();
    }
    /// A wire for one of our customers, or a return of one of ours.
    pub fn receive_wire(&mut self, w: &Wire, tick: u64, effects: &mut Vec<ServiceEffect>) -> Value {
        if !w.return_of.is_empty() {
            let mine = self
                .wires
                .values()
                .find(|r| r.direction == "out" && r.wire.imad == w.return_of)
                .map(|r| r.id.clone());
            if let Some(id) = mine {
                let account = self.wires[&id].account.clone();
                self.post_rail(
                    &account,
                    w.amount_cents,
                    "WIRE RETURN",
                    "Transfer",
                    &format!("Returned: {}", w.return_reason),
                    "wire",
                    &w.imad,
                    tick,
                );
                self.wires.get_mut(&id).unwrap().status = "returned".into();
            }
            return json!({"status": "returned"});
        }
        let id = format!("wire-{}", self.take("wire"));
        let found = self
            .account_by_number(&w.receiver_account)
            .filter(|a| !a.credit() && (a.status.is_empty() || a.status == "open"))
            .cloned();
        let Some(a) = found else {
            // No such account: the wire goes back to the sender, as a new wire.
            let back = Wire {
                reference: format!("{}{}", &self.routing_number[..4], id.to_ascii_uppercase()),
                amount_cents: w.amount_cents,
                sender_routing: self.routing_number.clone(),
                sender_account: w.receiver_account.clone(),
                sender_name: w.receiver_name.clone(),
                receiver_routing: w.sender_routing.clone(),
                receiver_account: w.sender_account.clone(),
                receiver_name: w.sender_name.clone(),
                memo: w.memo.clone(),
                return_of: w.imad.clone(),
                return_reason: "No such account at the beneficiary bank".into(),
                ..Default::default()
            };
            effects.push(ServiceEffect::Http {
                request: post_json(self.operator.url("/wires"), &back),
                reply_token: format!("wire:{id}"),
            });
            self.wires.insert(
                id.clone(),
                WireRecord {
                    id,
                    direction: "in".into(),
                    wire: w.clone(),
                    status: "returned".into(),
                    created: tick,
                    ..Default::default()
                },
            );
            return json!({"status": "returned"});
        };
        let tx = self.post_rail(
            &a.id,
            w.amount_cents,
            &format!("WIRE FROM {}", w.sender_name.to_ascii_uppercase()),
            "Transfer",
            &format!("{} IMAD {}", w.memo, w.imad),
            "wire",
            &w.imad,
            tick,
        );
        let fee = self.fee("wire_in");
        if fee > 0 {
            self.post_rail(
                &a.id,
                -fee,
                "INCOMING WIRE FEE",
                "Fees",
                &format!("Wire {}", w.imad),
                "fee",
                &w.imad,
                tick,
            );
        }
        self.wires.insert(
            id.clone(),
            WireRecord {
                id,
                direction: "in".into(),
                account: a.id.clone(),
                wire: w.clone(),
                status: "received".into(),
                created: tick,
                fee_cents: fee,
                tx,
                ..Default::default()
            },
        );
        json!({"status": "credited"})
    }

    // ----- Card issuing -----
    pub fn authorize(
        &mut self,
        r: &AuthRequest,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> AuthResult {
        let pan = rails::routing::pan_digits(&r.pan);
        let card = self.cards.values().find(|c| c.pan == pan).cloned();
        let mut answer = AuthResult {
            network_ref: r.network_ref.clone(),
            acquirer_ref: r.acquirer_ref.clone(),
            issuer: self.brand.clone(),
            ..Default::default()
        };
        let code = match &card {
            None => "14",
            Some(c) if c.status != "active" => "62",
            // A wallet's token pays only while the card is in that wallet.
            Some(c) if !r.wallet.is_empty() && !c.wallets.contains_key(&r.wallet) => "62",
            Some(c) if c.expiry.replace(' ', "") != r.expiry.replace(' ', "") => "54",
            // The token stands for the security code, which a wallet never sends.
            Some(c) if r.wallet.is_empty() && c.cvc != r.cvc.trim() => "N7",
            Some(c) => match self.accounts.get(&c.account) {
                Some(a) if a.available_cents >= r.amount_cents => "00",
                Some(_) => "51",
                None => "14",
            },
        };
        answer.code = code.into();
        answer.message = rails::response_message(code).into();
        let id = format!("auth-{}", self.take("auth"));
        let mut rec = CardAuth {
            id: id.clone(),
            card: card.as_ref().map(|c| c.id.clone()).unwrap_or_default(),
            account: card.as_ref().map(|c| c.account.clone()).unwrap_or_default(),
            network_ref: r.network_ref.clone(),
            amount_cents: r.amount_cents,
            merchant: r.merchant.clone(),
            code: code.into(),
            status: "declined".into(),
            created: tick,
            ..Default::default()
        };
        if code == "00" {
            answer.approved = true;
            answer.auth_code = format!("{:06}", 100_000 + self.take("authcode") * 7_919 % 900_000);
            rec.auth_code = answer.auth_code.clone();
            rec.status = "approved".into();
            let expires = tick + AUTH_HOLD_DAYS * time::US_PER_DAY;
            rec.hold = self.hold(
                &rec.account,
                r.amount_cents,
                &format!("Card authorization {}", r.merchant),
                tick,
                expires,
            );
            rec.tx = self.pending_line(
                &rec.account,
                -r.amount_cents,
                &r.merchant.to_ascii_uppercase(),
                "Shopping",
                &format!("Card authorization {}", answer.auth_code),
                "card",
                &r.network_ref,
                tick,
            );
            self.arm(expires, tick, &format!("authexp-{id}"), effects);
        }
        self.authorizations.insert(id, rec);
        answer
    }
    fn auth_by_ref(&self, network_ref: &str) -> Option<String> {
        self.authorizations
            .values()
            .find(|a| a.network_ref == network_ref)
            .map(|a| a.id.clone())
    }
    /// The network's clearing at its cut-off: sales post, refunds credit, reversals release.
    pub fn clear(&mut self, items: &[Clearing], tick: u64) -> Value {
        let mut done = 0;
        for c in items {
            let Some(id) = self.auth_by_ref(&c.network_ref) else {
                continue;
            };
            let a = self.authorizations[&id].clone();
            match c.kind.as_str() {
                "sale" if a.status == "approved" || a.status == "expired" => {
                    self.release(&a.hold, tick);
                    if a.status == "approved" {
                        self.post_pending(&a.tx, -c.amount_cents, tick);
                    } else {
                        let tx = self.post_rail(
                            &a.account,
                            -c.amount_cents,
                            &a.merchant.to_ascii_uppercase(),
                            "Shopping",
                            "Card purchase",
                            "card",
                            &a.network_ref,
                            tick,
                        );
                        self.authorizations.get_mut(&id).unwrap().tx = tx;
                    }
                    if let Some(t) = self.transactions.get_mut(&self.authorizations[&id].tx) {
                        t.memo = format!("Card purchase, auth {}", a.auth_code);
                    }
                    self.authorizations.get_mut(&id).unwrap().status = "cleared".into();
                    done += 1;
                }
                "refund" => {
                    self.post_rail(
                        &a.account,
                        c.amount_cents,
                        &format!("REFUND {}", a.merchant.to_ascii_uppercase()),
                        "Refund",
                        &format!("Merchant refund {}", c.item),
                        "card",
                        &a.network_ref,
                        tick,
                    );
                    done += 1;
                }
                "reversal" if a.status == "approved" => {
                    self.release(&a.hold, tick);
                    self.transactions.remove(&a.tx);
                    self.authorizations.get_mut(&id).unwrap().status = "reversed".into();
                    done += 1;
                }
                _ => {}
            }
        }
        json!({"cleared": done})
    }
    pub fn expire_auth(&mut self, id: &str, tick: u64) {
        let Some(a) = self.authorizations.get(id).cloned() else {
            return;
        };
        if a.status != "approved" {
            return;
        }
        self.release(&a.hold, tick);
        self.transactions.remove(&a.tx);
        self.authorizations.get_mut(id).unwrap().status = "expired".into();
    }
    /// The cardholder disputes a posted card purchase: a provisional credit now, and the
    /// chargeback goes to the network.
    pub fn dispute(
        &mut self,
        actor: &str,
        tx: &str,
        reason: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> Result<String, String> {
        let t = self
            .transactions
            .get(tx)
            .cloned()
            .ok_or("no such transaction")?;
        self.account(actor, &t.account)?;
        if t.kind != "card" || t.pending || t.amount_cents >= 0 {
            return Err("only a posted card purchase can be disputed".into());
        }
        if rails::dispute_reason(reason).is_none() {
            return Err(format!("{reason} is not a dispute reason"));
        }
        if self.disputes.values().any(|d| d.tx == tx) {
            return Err("this purchase is already disputed".into());
        }
        if tick.saturating_sub(t.tick) > 120 * time::US_PER_DAY {
            return Err("purchases older than 120 days cannot be disputed".into());
        }
        if self.cardnet.is_empty() {
            return Err("this bank is not connected to a card network".into());
        }
        let id = format!("cb-{}", self.take("dispute"));
        let amount = -t.amount_cents;
        let provisional = self.post_rail(
            &t.account,
            amount,
            &format!("PROVISIONAL CREDIT {}", t.merchant),
            "Refund",
            &format!("Dispute {id} while the merchant responds"),
            "dispute",
            &t.reference,
            tick,
        );
        let msg = Dispute {
            network_ref: t.reference.clone(),
            issuer_ref: id.clone(),
            reason_code: reason.into(),
            amount_cents: amount,
            ..Default::default()
        };
        effects.push(ServiceEffect::Http {
            request: post_json(self.cardnet.url("/disputes"), &msg),
            reply_token: format!("dispute:{id}"),
        });
        self.disputes.insert(
            id.clone(),
            CardDispute {
                id: id.clone(),
                account: t.account.clone(),
                tx: tx.into(),
                network_ref: t.reference,
                reason_code: reason.into(),
                amount_cents: amount,
                status: "submitted".into(),
                created: tick,
                provisional_tx: provisional,
                ..Default::default()
            },
        );
        Ok(id)
    }
    /// The network's ruling: the merchant won (the credit is reversed) or lost.
    pub fn dispute_decided(&mut self, d: &Dispute, tick: u64) {
        let Some(mine) = self.disputes.get(&d.issuer_ref).cloned() else {
            return;
        };
        if mine.status != "submitted" {
            return;
        }
        let rec = self.disputes.get_mut(&d.issuer_ref).unwrap();
        rec.decided = tick;
        rec.network_id = d.id.clone();
        if d.outcome == "won" {
            rec.status = "lost".into();
            let (account, amount) = (mine.account.clone(), mine.amount_cents);
            self.post_rail(
                &account,
                -amount,
                "DISPUTE REVERSAL",
                "Refund",
                &format!("Dispute {}: the merchant's evidence was accepted", mine.id),
                "dispute",
                &mine.network_ref,
                tick,
            );
        } else {
            rec.status = "won".into();
        }
    }

    // ----- Statements and the feed -----
    /// The posted lines of a month, oldest first, with the balance after each.
    pub fn statement_lines(
        &self,
        account: &str,
        period: &str,
    ) -> (i64, Vec<(&Transaction, i64)>, i64) {
        let Some(a) = self.accounts.get(account) else {
            return (0, vec![], 0);
        };
        let mut posted: Vec<&Transaction> = self
            .transactions
            .values()
            .filter(|t| t.account == account && !t.pending)
            .collect();
        posted.sort_by(|x, y| {
            (x.date.as_str(), x.tick, x.id.len(), x.id.as_str()).cmp(&(
                y.date.as_str(),
                y.tick,
                y.id.len(),
                y.id.as_str(),
            ))
        });
        let after: i64 = posted
            .iter()
            .filter(|t| period != "all" && t.date.as_str() > period && !t.date.starts_with(period))
            .map(|t| t.amount_cents)
            .sum();
        let closing = a.balance_cents - after;
        let rows: Vec<&Transaction> = posted
            .into_iter()
            .filter(|t| period == "all" || t.date.starts_with(period))
            .collect();
        let opening = closing - rows.iter().map(|t| t.amount_cents).sum::<i64>();
        let mut running = opening;
        let lines = rows
            .into_iter()
            .map(|t| {
                running += t.amount_cents;
                (t, running)
            })
            .collect();
        (opening, lines, closing)
    }
    pub fn statement_csv(&self, account: &str, period: &str) -> String {
        let (_, lines, _) = self.statement_lines(account, period);
        let mut out = String::from("Date,Description,Memo,Category,Amount,Balance,Reference\n");
        let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        for (t, bal) in lines {
            out.push_str(&format!(
                "{},{},{},{},{:.2},{:.2},{}\n",
                t.date,
                q(&t.merchant),
                q(&t.memo),
                q(&t.category),
                t.amount_cents as f64 / 100.0,
                bal as f64 / 100.0,
                t.reference
            ));
        }
        out
    }
    pub fn statement_text(&self, account: &str, period: &str) -> String {
        let Some(a) = self.accounts.get(account) else {
            return String::new();
        };
        let (opening, lines, closing) = self.statement_lines(account, period);
        let (mut credits, mut debits, mut fees) = (0, 0, 0);
        for (t, _) in &lines {
            if t.kind == "fee" {
                fees += t.amount_cents;
            }
            if t.amount_cents >= 0 {
                credits += t.amount_cents;
            } else {
                debits += t.amount_cents;
            }
        }
        let rule = "-".repeat(78);
        let mut out = format!(
            "{}\n{}\nSTATEMENT OF ACCOUNT\n\n{}\nAccount number  ****{}\nRouting number  {}\nPeriod          {}\n\n",
            self.brand.to_ascii_uppercase(),
            rule,
            self.holder_name(a),
            rails::last4(&a.number),
            self.routing_number,
            if period == "all" { "All activity".to_owned() } else { period.to_owned() }
        );
        out.push_str(&format!(
            "Opening balance        {:>16}\nDeposits and credits   {:>16}\nWithdrawals and debits {:>16}\n  of which fees        {:>16}\nClosing balance        {:>16}\n\n{rule}\n",
            self.money(opening),
            self.money(credits),
            self.money(debits),
            self.money(fees),
            self.money(closing)
        ));
        out.push_str(&format!(
            "{:<10}  {:<38} {:>12} {:>12}\n{rule}\n",
            "Date", "Description", "Amount", "Balance"
        ));
        for (t, bal) in lines {
            let d: String = t.merchant.chars().take(38).collect();
            out.push_str(&format!(
                "{:<10}  {:<38} {:>12} {:>12}\n",
                t.date,
                d,
                self.money(t.amount_cents),
                self.money(bal)
            ));
        }
        out.push_str(&format!(
            "{rule}\nSimulated statement. No real account or institution is involved.\n"
        ));
        out
    }
    /// What a bank feed reads: every line of an account, pending ones flagged.
    pub fn feed(&self, actor: &str, account: &str) -> Result<Value, String> {
        let a = self.account(actor, account)?;
        let mut rows: Vec<&Transaction> = self
            .transactions
            .values()
            .filter(|t| t.account == account)
            .collect();
        rows.sort_by(|x, y| {
            (x.tick, x.id.len(), x.id.as_str()).cmp(&(y.tick, y.id.len(), y.id.as_str()))
        });
        let mut feed = json!({
            "bank": self.brand,
            "routing_number": self.routing_number,
            "account": a.id,
            "number": a.number,
            "name": a.name,
            "balance_cents": a.balance_cents,
            "available_cents": a.available_cents,
            "transactions": rows.iter().map(|t| json!({
                "id": t.id, "date": t.date, "tick": t.tick, "description": t.merchant,
                "memo": t.memo, "category": t.category, "amount_cents": t.amount_cents,
                "pending": t.pending, "kind": t.kind, "reference": t.reference,
                "counterparty": t.counterparty,
            })).collect::<Vec<_>>(),
        });
        // A euro account says so; a dollar account's feed is what it always was.
        for (key, value) in [
            ("currency", &self.currency),
            ("bic", &self.bic),
            ("iban", &a.iban),
        ] {
            if !value.is_empty() {
                feed[key] = json!(value);
            }
        }
        Ok(feed)
    }
}

/// What a form or a JSON client sent, read once.
pub struct Body<'a>(pub &'a Value);
impl Body<'_> {
    pub fn text(&self, k: &str) -> String {
        opt_text(self.0, k)
    }
    /// An amount given in cents (`amount_cents`) or dollars (`amount`).
    pub fn amount(&self) -> Result<i64, String> {
        let cents = cents_of(self.0, "amount_cents");
        if cents != 0 {
            return Ok(cents);
        }
        rails::parse_money(&self.text("amount"))
    }
    pub fn flag(&self, k: &str) -> bool {
        matches!(
            self.text(k).to_ascii_lowercase().as_str(),
            "true" | "1" | "yes" | "on"
        )
    }
}
