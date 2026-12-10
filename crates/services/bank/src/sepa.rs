//! The bank on the SEPA rail: euro accounts with IBANs, SEPA credit transfers sent and
//! received, and the approval of a payment a provider asks for (payment initiation).
//!
//! Timing is the world clock's. An ordinary transfer waits for the bank's next cut-off
//! (the ACH cut-offs: 10:00 and 16:00 on business days unless the seed says otherwise) as a
//! hold and a pending line, goes to the SEPA operator in a file, and settles at the
//! operator's window on the next business day, when the creditor's bank credits it. An
//! instant transfer (SCT Inst) is debited at once and passed through the operator at any
//! hour: the creditor has it as soon as the two messages have crossed the network. A
//! transfer to an IBAN of this same bank posts both legs at once and touches no operator.
//! A transfer the creditor's bank cannot credit comes back as a return with a reason code
//! (`AC01` no such account, `AC04` closed, `AC06` blocked); one for a bank nobody answers
//! for is refused by the operator (`RC01`) and unwound here.
//!
//! Only the SEPA operator's node may deliver (`POST /network/sepa`).
//!
//! "SEPA transfer" (`/sepa`): `crumb-pay`, `lead`, `sepa-bank`, `sepa-off` (a bank that is
//! not on the rail), `sepa-card`, `sepa-head`, `sepa-done` (after a transfer), `sepa`
//! (`sepa-account`, `sepa-iban`, `sepa-name`, `sepa-amount`, `sepa-reference`,
//! `sepa-instant`, `sepa-go`), `sepa-numbers`, `sepa-list` with `s-<id>` rows, `s-<id>-s`
//! status and `s-<id>-r` return reason. The form's fields fill from the query string
//! (`account`, `iban`, `name`, `amount`, `reference`, `instant`).
//!
//! "Approve a payment" (`/sepa/approve`), where a pay-by-bank provider sends a buyer:
//! `lead`, `approve-ask` (what is asked), `approve-payee`, `approve-how`, `approve-invalid`
//! (a request that cannot be paid), `approve-none` (nobody's account here can pay),
//! `sepa-approve` (`approve-account`, hidden `iban`, `name`, `amount_cents`, `reference`,
//! `merchant`, `return` and `seal`, `sepa-approve-go`), `approve-accounts`,
//! `approve-cancel`, and after the payment `sepa-done` and, when the merchant gave an
//! address to go back to, `sepa-return`. The seal binds the form to the request the page
//! showed: a form whose payee, amount or reference differs is refused.
use crate::rails::{post_json, Body};
use crate::view::{field, Chrome};
use crate::{Account, BankState};
use cw_finance_rails::{iban, sepa_return_reason, time, SepaDelivery, SepaFile, SepaTransfer};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::{ServiceContext, ServiceEffect, ServiceTransition};
use cw_service_common as web;
use cw_service_common::html::{button, div, el, form, hidden, link, span, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The longest remittance reference a transfer carries.
pub const REFERENCE_CHARS: usize = 140;

/// One SEPA credit transfer as this bank keeps it, from either side.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SepaRecord {
    pub id: String,
    /// `out` (our customer sent it) or `in` (it came to our customer).
    pub direction: String,
    pub account: String,
    pub transfer: SepaTransfer,
    /// Out, ordinary: `scheduled` -> `sent` -> `settled`. Out, instant: `sent` ->
    /// `completed`. Out, either: `rejected` (the operator refused it) or `returned` (the
    /// creditor's bank sent it back). In: `received`, or `returned` (we sent it back).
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

fn open(a: &Account) -> bool {
    a.status.is_empty() || a.status == "open"
}

impl BankState {
    pub fn account_by_iban(&self, iban: &str) -> Option<&Account> {
        self.accounts
            .values()
            .find(|a| !a.iban.is_empty() && a.iban == iban)
    }
    /// Whether an IBAN is one of this bank's: its country and its bank code.
    fn iban_is_ours(&self, iban: &str) -> bool {
        !self.bank_code.is_empty()
            && iban::country(iban) == self.country
            && iban::bank_code(iban) == Some(self.bank_code.as_str())
    }
    fn sepa_line(&mut self, tx: &str, counterparty: &str) {
        if let Some(t) = self.transactions.get_mut(tx) {
            t.counterparty = counterparty.to_owned();
        }
    }
    /// One credit transfer from a customer's account to an IBAN.
    #[allow(clippy::too_many_arguments)]
    pub fn originate_sepa(
        &mut self,
        actor: &str,
        account: &str,
        to_iban: &str,
        name: &str,
        amount: i64,
        reference: &str,
        instant: bool,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<String, String> {
        if self.bic.is_empty() {
            return Err("this bank does not send SEPA transfers".into());
        }
        let a = self.account(actor, account)?.clone();
        if a.credit() {
            return Err("SEPA transfers are sent from a payment account".into());
        }
        if a.iban.is_empty() {
            return Err("this account has no IBAN to send from".into());
        }
        if !open(&a) {
            return Err(format!("the account is {}", a.status));
        }
        if amount <= 0 {
            return Err("amount must be positive".into());
        }
        let to = iban::normalize(to_iban);
        if to.is_empty() {
            return Err("enter the IBAN you are paying".into());
        }
        if !iban::valid(&to) {
            return Err(format!("{to} is not a valid IBAN"));
        }
        if to == a.iban {
            return Err("choose an account other than the one you are sending from".into());
        }
        let name = name.trim();
        if name.is_empty() {
            return Err("name the account holder you are paying".into());
        }
        if a.available_cents < amount {
            return Err("insufficient available funds".into());
        }
        let on_us = self.iban_is_ours(&to);
        let target = match on_us {
            true => Some(
                self.account_by_iban(&to)
                    .filter(|t| !t.credit() && open(t))
                    .cloned()
                    .ok_or_else(|| {
                        format!(
                            "no account {} can be paid at {}",
                            iban::pretty(&to),
                            self.brand
                        )
                    })?,
            ),
            false if self.sepa_operator.is_empty() => {
                return Err("this bank is not connected to the SEPA scheme".into())
            }
            false => None,
        };
        let n = self.take("sepa");
        let id = format!("sepa-{n}");
        let transfer = SepaTransfer {
            end_to_end: format!("{}-{n:07}", self.bic),
            amount_cents: amount,
            debtor_bic: self.bic.clone(),
            debtor_iban: a.iban.clone(),
            debtor_name: self.holder_name(&a),
            creditor_bic: if on_us {
                self.bic.clone()
            } else {
                String::new()
            },
            creditor_iban: to.clone(),
            creditor_name: name.to_owned(),
            remittance: reference.trim().chars().take(REFERENCE_CHARS).collect(),
            instant,
            ..Default::default()
        };
        let what = format!("SEPA TO {}", name.to_ascii_uppercase());
        let mut rec = SepaRecord {
            id: id.clone(),
            direction: "out".into(),
            account: account.to_owned(),
            transfer: transfer.clone(),
            created: tick,
            ..Default::default()
        };
        if let Some(target) = target {
            rec.tx = self.post_rail(
                account,
                -amount,
                &what,
                "Transfer",
                &transfer.remittance,
                "sepa",
                &transfer.end_to_end,
                tick,
            );
            self.sepa_line(&rec.tx.clone(), &to);
            rec.status = "completed".into();
            rec.sent = tick;
            rec.settled = tick;
            self.sepa.insert(id.clone(), rec);
            self.credit_sepa(&target, &transfer, tick);
        } else if instant {
            rec.tx = self.post_rail(
                account,
                -amount,
                &what,
                "Transfer",
                &transfer.remittance,
                "sepa",
                &transfer.end_to_end,
                tick,
            );
            self.sepa_line(&rec.tx.clone(), &to);
            rec.status = "sent".into();
            rec.sent = tick;
            effects.push(ServiceEffect::Http {
                request: post_json(self.sepa_operator.url("/sepa/instant"), &transfer),
                reply_token: format!("sepa:{id}"),
            });
            self.sepa.insert(id.clone(), rec);
        } else {
            rec.submit_at = time::next_at(tick, &self.cutoffs(), true);
            rec.hold = self.hold(
                account,
                amount,
                &format!("SEPA transfer {}", transfer.end_to_end),
                tick,
                0,
            );
            rec.tx = self.pending_line(
                account,
                -amount,
                &what,
                "Transfer",
                &transfer.remittance,
                "sepa",
                &transfer.end_to_end,
                tick,
            );
            self.sepa_line(&rec.tx.clone(), &to);
            rec.status = "scheduled".into();
            let at = rec.submit_at;
            self.sepa.insert(id.clone(), rec);
            self.arm(at, tick, "sepacut", effects);
        }
        Ok(id)
    }
    /// The creditor's leg: the line on the account and the record of what arrived.
    fn credit_sepa(&mut self, a: &Account, t: &SepaTransfer, tick: u64) {
        let tx = self.post_rail(
            &a.id,
            t.amount_cents,
            &format!("SEPA FROM {}", t.debtor_name.to_ascii_uppercase()),
            "Transfer",
            &t.remittance,
            "sepa",
            &t.end_to_end,
            tick,
        );
        self.sepa_line(&tx, &t.debtor_iban);
        let id = format!("sepa-{}", self.take("sepa"));
        self.sepa.insert(
            id.clone(),
            SepaRecord {
                id,
                direction: "in".into(),
                account: a.id.clone(),
                transfer: t.clone(),
                status: "received".into(),
                created: tick,
                settled: tick,
                tx,
                ..Default::default()
            },
        );
    }
    /// At a cut-off: every scheduled transfer goes to the operator in one file.
    pub fn sepa_cutoff(&mut self, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let due: Vec<String> = self
            .sepa
            .values()
            .filter(|r| r.status == "scheduled" && r.submit_at <= tick)
            .map(|r| r.id.clone())
            .collect();
        if due.is_empty() || self.sepa_operator.is_empty() {
            return;
        }
        let batch = format!("sepafile-{}", self.take("sepafile"));
        let mut transfers = vec![];
        for id in &due {
            if let Some(r) = self.sepa.get_mut(id) {
                r.status = "sent".into();
                r.sent = tick;
                r.batch = batch.clone();
                transfers.push(r.transfer.clone());
            }
        }
        let file = SepaFile {
            bic: self.bic.clone(),
            transfers,
        };
        effects.push(ServiceEffect::Http {
            request: post_json(self.sepa_operator.url("/sepa/files"), &file),
            reply_token: format!("sepafile:{batch}"),
        });
    }
    /// Takes an unsettled transfer back: the hold goes, and so does its pending line.
    fn unwind_sepa(&mut self, id: &str, status: &str, code: &str, reason: &str, tick: u64) {
        let Some(r) = self.sepa.get(id).cloned() else {
            return;
        };
        self.release(&r.hold, tick);
        if self.transactions.get(&r.tx).is_some_and(|t| t.pending) {
            self.transactions.remove(&r.tx);
        }
        let rec = self.sepa.get_mut(id).unwrap();
        rec.status = status.into();
        rec.return_code = code.into();
        rec.return_reason = reason.into();
        rec.settled = tick;
    }
    /// The operator's answer to a file: transfers it rejected are unwound; a file it
    /// refused whole waits for the next cut-off.
    pub fn sepa_file_answered(
        &mut self,
        batch: &str,
        ok: bool,
        body: &Value,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) {
        if !ok {
            let next = time::next_at(tick, &self.cutoffs(), true);
            let mut any = false;
            for r in self
                .sepa
                .values_mut()
                .filter(|r| r.batch == batch && r.status == "sent")
            {
                r.status = "scheduled".into();
                r.submit_at = next;
                any = true;
            }
            if any {
                self.arm(next, tick, "sepacut", effects);
            }
            return;
        }
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        for rejected in body
            .get("rejected")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let e2e = text(rejected, "end_to_end");
            let mine = self
                .sepa
                .values()
                .find(|r| r.batch == batch && r.status == "sent" && r.transfer.end_to_end == e2e)
                .map(|r| r.id.clone());
            if let Some(id) = mine {
                let code = text(rejected, "code");
                self.unwind_sepa(&id, "rejected", &code, sepa_return_reason(&code), tick);
            }
        }
    }
    /// The operator's answer to an instant transfer: its reference, or a refusal that
    /// puts the money back.
    pub fn sepa_answered(&mut self, id: &str, ok: bool, body: &Value, tick: u64) {
        let Some(r) = self.sepa.get(id).cloned() else {
            return;
        };
        if r.status != "sent" || !r.transfer.instant {
            return;
        }
        let text = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        if ok {
            let rec = self.sepa.get_mut(id).unwrap();
            rec.status = "completed".into();
            rec.settled = tick;
            rec.transfer.tx_id = text("tx_id");
            return;
        }
        let (code, why) = (text("code"), text("error"));
        let tx = self.post_rail(
            &r.account,
            r.transfer.amount_cents,
            "SEPA REVERSAL",
            "Transfer",
            &format!("Transfer {} refused: {why}", r.transfer.end_to_end),
            "sepa",
            &r.transfer.end_to_end,
            tick,
        );
        self.sepa_line(&tx, &r.transfer.creditor_iban);
        let rec = self.sepa.get_mut(id).unwrap();
        rec.status = "rejected".into();
        rec.return_code = code;
        rec.return_reason = why;
        rec.settled = tick;
    }
    /// What the operator delivers: our own transfers that settled, transfers for our
    /// customers, and returns of ours.
    pub fn deliver_sepa(
        &mut self,
        d: &SepaDelivery,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> Value {
        let mut settled = 0;
        for e2e in &d.settled {
            let mine = self
                .sepa
                .values()
                .find(|r| {
                    r.direction == "out" && r.status == "sent" && r.transfer.end_to_end == *e2e
                })
                .cloned();
            if let Some(r) = mine {
                self.release(&r.hold, tick);
                self.post_pending(&r.tx, -r.transfer.amount_cents, tick);
                let rec = self.sepa.get_mut(&r.id).unwrap();
                rec.status = "settled".into();
                rec.settled = tick;
                settled += 1;
            }
        }
        let (mut credited, mut returned) = (0, 0);
        for t in &d.receive {
            if t.is_return() {
                self.take_sepa_return(t, tick);
            } else if self.receive_sepa(t, tick, effects) {
                credited += 1;
            } else {
                returned += 1;
            }
        }
        json!({"settled": settled, "credited": credited, "returned": returned})
    }
    /// A transfer for one of our customers: credited, or sent back with the reason.
    fn receive_sepa(
        &mut self,
        t: &SepaTransfer,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> bool {
        // A delivery the operator repeats is credited once.
        if self.sepa.values().any(|r| {
            r.direction == "in"
                && r.transfer.end_to_end == t.end_to_end
                && r.transfer.debtor_bic == t.debtor_bic
        }) {
            return true;
        }
        let found = self
            .account_by_iban(&t.creditor_iban)
            .filter(|a| !a.credit())
            .cloned();
        let code = match &found {
            None => "AC01",
            Some(a) if a.status == "closed" => "AC04",
            Some(a) if !open(a) => "AC06",
            Some(a) => {
                self.credit_sepa(&a.clone(), t, tick);
                return true;
            }
        };
        let n = self.take("sepa");
        let id = format!("sepa-{n}");
        let back = SepaTransfer {
            end_to_end: format!("{}-{n:07}", self.bic),
            amount_cents: t.amount_cents,
            debtor_bic: self.bic.clone(),
            debtor_iban: t.creditor_iban.clone(),
            debtor_name: t.creditor_name.clone(),
            creditor_bic: t.debtor_bic.clone(),
            creditor_iban: t.debtor_iban.clone(),
            creditor_name: t.debtor_name.clone(),
            remittance: t.remittance.clone(),
            return_of: t.end_to_end.clone(),
            return_code: code.into(),
            return_reason: sepa_return_reason(code).into(),
            ..Default::default()
        };
        effects.push(ServiceEffect::Http {
            request: post_json(self.sepa_operator.url("/sepa/instant"), &back),
            reply_token: format!("separeturn:{id}"),
        });
        self.sepa.insert(
            id.clone(),
            SepaRecord {
                id,
                direction: "in".into(),
                account: found.map(|a| a.id).unwrap_or_default(),
                transfer: t.clone(),
                status: "returned".into(),
                created: tick,
                settled: tick,
                return_code: code.into(),
                return_reason: sepa_return_reason(code).into(),
                ..Default::default()
            },
        );
        false
    }
    /// A return of one of our own transfers: the money goes back where it came from.
    fn take_sepa_return(&mut self, t: &SepaTransfer, tick: u64) {
        let Some(r) = self
            .sepa
            .values()
            .find(|r| r.direction == "out" && r.transfer.end_to_end == t.return_of)
            .cloned()
        else {
            return;
        };
        if r.status == "returned" || r.status == "rejected" {
            return;
        }
        let reason = if t.return_reason.is_empty() {
            sepa_return_reason(&t.return_code).to_owned()
        } else {
            t.return_reason.clone()
        };
        if self.transactions.get(&r.tx).is_some_and(|x| x.pending) {
            self.unwind_sepa(&r.id, "returned", &t.return_code, &reason, tick);
            return;
        }
        let tx = self.post_rail(
            &r.account,
            r.transfer.amount_cents,
            &format!(
                "SEPA RETURN {}",
                r.transfer.creditor_name.to_ascii_uppercase()
            ),
            "Transfer",
            &format!("{} {reason}: {}", t.return_code, r.transfer.remittance),
            "sepa",
            &r.transfer.end_to_end,
            tick,
        );
        self.sepa_line(&tx, &r.transfer.creditor_iban);
        let rec = self.sepa.get_mut(&r.id).unwrap();
        rec.status = "returned".into();
        rec.return_code = t.return_code.clone();
        rec.return_reason = reason;
        rec.settled = tick;
    }
    /// The first of a person's accounts a SEPA transfer can leave from.
    fn sepa_source(&self, actor: &str) -> Option<&Account> {
        self.owned(actor)
            .into_iter()
            .find(|a| !a.credit() && !a.iban.is_empty())
    }
}

/// A payment a provider asks the customer to approve: everything but the paying account.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Ask {
    pub iban: String,
    pub name: String,
    pub amount_cents: i64,
    pub reference: String,
    pub merchant: String,
    /// Where the merchant wants the payer back afterwards (`return`).
    pub back: String,
    /// Why the amount could not be read, when it could not.
    bad_amount: String,
}
impl Ask {
    /// From a query string or a form: `amount` in euro (`123.45`) or `amount_cents`.
    fn read(get: impl Fn(&str) -> String) -> Ask {
        let cents = get("amount_cents").trim().parse::<i64>().unwrap_or(0);
        let (amount_cents, bad_amount) = if cents != 0 {
            (cents, String::new())
        } else {
            match cw_finance_rails::parse_money(&get("amount")) {
                Ok(v) => (v, String::new()),
                Err(e) => (0, e),
            }
        };
        Ask {
            iban: iban::normalize(&get("iban")),
            name: get("name").trim().to_owned(),
            amount_cents,
            reference: get("reference")
                .trim()
                .chars()
                .take(REFERENCE_CHARS)
                .collect(),
            merchant: get("merchant").trim().to_owned(),
            back: get("return").trim().to_owned(),
            bad_amount,
        }
    }
    fn check(&self) -> std::result::Result<(), String> {
        if !iban::valid(&self.iban) {
            return Err("the payee's IBAN is not valid".into());
        }
        if self.name.is_empty() {
            return Err("the payee is not named".into());
        }
        if !self.bad_amount.is_empty() {
            return Err(self.bad_amount.clone());
        }
        if self.amount_cents <= 0 {
            return Err("the amount must be positive".into());
        }
        Ok(())
    }
    /// Who the page says is being paid: the merchant, or the payee when none is named.
    fn payee(&self) -> &str {
        if self.merchant.is_empty() {
            &self.name
        } else {
            &self.merchant
        }
    }
    /// Binds the approval form to the request the page showed and to who was shown it
    /// (FNV-1a over the world's seed, the bank, the customer and every field).
    fn seal(&self, s: &BankState, c: &ServiceContext) -> String {
        let amount = self.amount_cents.to_string();
        let seed = c.seed.to_string();
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        for part in [
            seed.as_str(),
            s.bic.as_str(),
            c.actor.as_str(),
            self.iban.as_str(),
            self.name.as_str(),
            amount.as_str(),
            self.reference.as_str(),
            self.merchant.as_str(),
            self.back.as_str(),
        ] {
            for b in part.bytes().chain([0x1f]) {
                h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        format!("{h:016x}")
    }
}

fn done(response: HttpResponse, effects: Vec<ServiceEffect>) -> Result<Option<ServiceTransition>> {
    Ok(Some(ServiceTransition { response, effects }))
}
fn submitted(r: &HttpRequest) -> bool {
    r.header("content-type")
        .is_some_and(|h| h.starts_with("application/x-www-form-urlencoded"))
}

/// A customer's SEPA routes; `None` hands the request on.
pub(crate) fn handle(
    state: &mut Value,
    c: &ServiceContext,
    r: &HttpRequest,
    method: &str,
    parts: &[&str],
) -> Result<Option<ServiceTransition>> {
    let actor = c.actor.as_str();
    let q = |k: &str| web::query(r, k).unwrap_or_default();
    match (method, parts) {
        ("GET", ["sepa"]) => {
            let s: BankState = web::load(state)?;
            let fill = Fill {
                account: q("account"),
                iban: q("iban"),
                name: q("name"),
                amount: q("amount"),
                reference: q("reference"),
                instant: q("instant"),
            };
            done(page(&s, actor, &fill, None)?, vec![])
        }
        ("GET", ["sepa", "approve"]) => {
            let s: BankState = web::load(state)?;
            done(approve_page(&s, c, &Ask::read(q), None)?, vec![])
        }
        ("GET", ["api", "sepa"]) => {
            let s: BankState = web::load(state)?;
            let mine: Vec<_> = s
                .sepa
                .values()
                .filter(|t| s.account(actor, &t.account).is_ok())
                .collect();
            done(HttpResponse::json(200, &mine)?, vec![])
        }
        ("POST", ["api", "sepa"]) => {
            let mut s: BankState = web::load(state)?;
            let b = web::body(r)?;
            let body = Body(&b);
            let mut effects = vec![];
            let outcome = body.amount().and_then(|amount| {
                s.originate_sepa(
                    actor,
                    &body.text("account"),
                    &body.text("iban"),
                    &body.text("name"),
                    amount,
                    &body.text("reference"),
                    body.flag("instant"),
                    c.tick,
                    &mut effects,
                )
            });
            match outcome {
                Ok(id) => {
                    web::save(state, &s)?;
                    let response = if submitted(r) {
                        page(&s, actor, &Fill::default(), Some(&s.sepa[&id]))?
                    } else {
                        HttpResponse::json(200, &s.sepa[&id])?
                    };
                    done(response, effects)
                }
                Err(e) => done(web::domain::<Value>(Err(e))?, vec![]),
            }
        }
        ("POST", ["sepa", "approve"]) => {
            let mut s: BankState = web::load(state)?;
            let b = web::body(r)?;
            let body = Body(&b);
            let ask = Ask::read(|k| body.text(k));
            let mut effects = vec![];
            let outcome = ask.check().and_then(|()| {
                if body.text("seal") != ask.seal(&s, c) {
                    return Err(
                        "this is not the payment request you were shown; start again from \
                         the merchant's checkout"
                            .into(),
                    );
                }
                s.originate_sepa(
                    actor,
                    &body.text("account"),
                    &ask.iban,
                    &ask.name,
                    ask.amount_cents,
                    &ask.reference,
                    true,
                    c.tick,
                    &mut effects,
                )
            });
            match outcome {
                Ok(id) => {
                    web::save(state, &s)?;
                    let response = if submitted(r) {
                        approve_page(&s, c, &ask, Some(&s.sepa[&id]))?
                    } else {
                        HttpResponse::json(200, &s.sepa[&id])?
                    };
                    done(response, effects)
                }
                Err(e) => done(web::domain::<Value>(Err(e))?, vec![]),
            }
        }
        _ => Ok(None),
    }
}

/// What the SEPA form starts with.
#[derive(Default)]
pub(crate) struct Fill {
    account: String,
    iban: String,
    name: String,
    amount: String,
    reference: String,
    instant: String,
}

fn accounts_list(s: &BankState, id: &str, accounts: &[&Account]) -> Html {
    el("ul")
        .id(id)
        .class("refs")
        .when(accounts.is_empty(), |n| {
            n.child(el("li").text("No accounts are open in your name."))
        })
        .each(accounts.iter(), |a| {
            el("li")
                .child(el("code").text(a.id.as_str()))
                .child(span("what").text(format!(" {} ", a.name)))
                .child(span("v").text(if a.iban.is_empty() {
                    format!("available {}", s.money(a.available_cents))
                } else {
                    format!(
                        "IBAN {} · available {}",
                        iban::pretty(&a.iban),
                        s.money(a.available_cents)
                    )
                }))
        })
}

/// "SEPA transfer": send to an IBAN, and every transfer's status. `sent` is the transfer
/// just made.
pub(crate) fn page(
    s: &BankState,
    actor: &str,
    fill: &Fill,
    sent: Option<&SepaRecord>,
) -> Result<HttpResponse> {
    let p = Chrome::read(s, actor);
    let accounts = s.owned(actor);
    let first = if fill.account.is_empty() {
        s.sepa_source(actor)
            .map(|a| a.id.clone())
            .unwrap_or_default()
    } else {
        fill.account.clone()
    };
    let receipt = sent.map(|r| {
        el("p").id("sepa-done").class("done").text(format!(
            "{} {} to {}. Reference {}.",
            match r.status.as_str() {
                "scheduled" => "Scheduled",
                _ => "Sent",
            },
            s.money(r.transfer.amount_cents),
            r.transfer.creditor_name,
            r.transfer.end_to_end
        ))
    });
    let card = el("section")
        .id("sepa-card")
        .class("panel formcard")
        .child(el("h2").id("sepa-head").text("To an IBAN"))
        .maybe(receipt)
        .child(
            form("sepa", "/api/sepa", "post")
                .child(field(
                    "sepa-account",
                    "account",
                    "From account id",
                    &first,
                    "account id",
                ))
                .child(field(
                    "sepa-iban",
                    "iban",
                    "Recipient's IBAN",
                    &fill.iban,
                    "IBAN",
                ))
                .child(field(
                    "sepa-name",
                    "name",
                    "Recipient's name",
                    &fill.name,
                    "Name on the account",
                ))
                .child(field(
                    "sepa-amount",
                    "amount",
                    "Amount",
                    &fill.amount,
                    &s.money(0),
                ))
                .child(field(
                    "sepa-reference",
                    "reference",
                    "Reference",
                    &fill.reference,
                    "Shown to the recipient",
                ))
                .child(field(
                    "sepa-instant",
                    "instant",
                    "Instant (yes or no)",
                    if fill.instant.is_empty() {
                        "no"
                    } else {
                        &fill.instant
                    },
                    "no",
                ))
                .child(button("sepa-go", "Send transfer").class("btn")),
        );
    let mut mine: Vec<&SepaRecord> = s
        .sepa
        .values()
        .filter(|r| s.account(actor, &r.account).is_ok())
        .collect();
    mine.sort_by(|a, b| {
        b.created
            .cmp(&a.created)
            .then_with(|| b.id.len().cmp(&a.id.len()))
            .then_with(|| b.id.cmp(&a.id))
    });
    let table = el("table")
        .id("sepa-list")
        .class("grid-table")
        .child(
            el("tr")
                .child(el("th").text("Transfer"))
                .child(el("th").text("Account"))
                .child(el("th").text("Counterparty"))
                .child(el("th").text("Amount"))
                .child(el("th").text("Status")),
        )
        .each(mine, |r| {
            let t = &r.transfer;
            let (who, other, signed) = if r.direction == "out" {
                (&t.creditor_name, &t.creditor_iban, -t.amount_cents)
            } else {
                (&t.debtor_name, &t.debtor_iban, t.amount_cents)
            };
            el("tr")
                .id(format!("s-{}", r.id))
                .child(
                    el("td")
                        .child(el("code").text(t.end_to_end.as_str()))
                        .child(span("sub").text(format!(
                            " {}{} {}",
                            r.direction,
                            if t.instant { " instant" } else { "" },
                            t.remittance
                        ))),
                )
                .child(el("td").text(r.account.as_str()))
                .child(el("td").text(format!("{who} {}", iban::pretty(other))))
                .child(el("td").class("num").text(s.money(signed)))
                .child(
                    el("td")
                        .child(
                            span(&format!("status st-{}", r.status))
                                .id(format!("s-{}-s", r.id))
                                .text(r.status.as_str()),
                        )
                        .when(!r.return_reason.is_empty(), |n| {
                            n.child(
                                span("why")
                                    .id(format!("s-{}-r", r.id))
                                    .text(format!(" {} {}", r.return_code, r.return_reason)),
                            )
                        }),
                )
        });
    let on_rail = !s.bic.is_empty();
    let body = vec![
        el("section").class("summary").child(
            div("title")
                .child(link("crumb-pay", "/transfers", "Back to transfers").class("crumb"))
                .child(el("h1").id("lead").text("SEPA transfer"))
                .child(if on_rail {
                    el("p").id("sepa-bank").text(format!(
                        "{} BIC {} · ordinary transfers leave at 10:00 and 16:00 on business \
                         days and arrive the next business day · instant transfers arrive \
                         within seconds, at any hour",
                        s.brand, s.bic
                    ))
                } else {
                    el("p")
                        .id("sepa-off")
                        .text("This bank does not send SEPA transfers.")
                }),
        ),
        div("board")
            .child(div("col main-col").when(on_rail, |n| n.child(card)))
            .child(
                el("aside")
                    .class("panel refcard col side-col")
                    .child(el("h2").text("Your accounts"))
                    .child(accounts_list(s, "sepa-numbers", &accounts)),
            ),
        el("section")
            .class("panel")
            .child(div("panel-head").child(el("h2").text("SEPA transfers")))
            .child(table),
    ];
    p.document(
        &format!("SEPA transfer — {}", s.brand),
        "page-transfers",
        "pay",
        body,
    )
}

/// "Approve a payment": what a provider asks, and the one thing the customer chooses,
/// which account pays. `paid` is the transfer just approved.
pub(crate) fn approve_page(
    s: &BankState,
    c: &ServiceContext,
    ask: &Ask,
    paid: Option<&SepaRecord>,
) -> Result<HttpResponse> {
    let actor = c.actor.as_str();
    let p = Chrome::read(s, actor);
    let accounts = s.owned(actor);
    let refused = if s.bic.is_empty() {
        Err("this bank does not send SEPA transfers".to_owned())
    } else {
        ask.check()
    };
    let plain = |url: &str| url.starts_with("http://");
    let mut card = el("section")
        .id("approve-card")
        .class("panel formcard")
        .child(el("h2").id("approve-head").text("Payment request"));
    match (&refused, paid) {
        (Err(why), _) => {
            card = card.child(el("p").id("approve-invalid").class("hint").text(format!(
                "This payment request cannot be approved: {why}. Start again from the \
                 merchant's checkout."
            )));
        }
        (Ok(()), paid) => {
            card = card
                .child(el("p").id("approve-ask").text(format!(
                    "Pay {} {}, reference {}",
                    ask.payee(),
                    s.money(ask.amount_cents),
                    if ask.reference.is_empty() {
                        "none"
                    } else {
                        &ask.reference
                    }
                )))
                .child(el("p").id("approve-payee").class("hint").text(format!(
                    "To {}, IBAN {}",
                    ask.name,
                    iban::pretty(&ask.iban)
                )));
            if let Some(r) = paid {
                card = card
                    .child(el("p").id("sepa-done").class("done").text(format!(
                        "Paid {} to {}. Reference {}.",
                        s.money(r.transfer.amount_cents),
                        r.transfer.creditor_name,
                        r.transfer.end_to_end
                    )))
                    // Only a plain web address is offered as the way back.
                    .when(plain(&ask.back), |n| {
                        n.child(
                            link("sepa-return", ask.back.as_str(), "Return to the merchant")
                                .class("btn ghost"),
                        )
                    });
            } else if let Some(first) = s.sepa_source(actor) {
                card = card
                    .child(el("p").id("approve-how").class("hint").text(
                        "An instant SEPA transfer from your account. The payee, the amount \
                         and the reference are the merchant's and cannot be changed here.",
                    ))
                    .child(
                        form("sepa-approve", "/sepa/approve", "post")
                            .child(field(
                                "approve-account",
                                "account",
                                "Pay from account id",
                                &first.id,
                                "account id",
                            ))
                            .child(hidden("iban", &ask.iban))
                            .child(hidden("name", &ask.name))
                            .child(hidden("amount_cents", &ask.amount_cents.to_string()))
                            .child(hidden("reference", &ask.reference))
                            .child(hidden("merchant", &ask.merchant))
                            .child(hidden("return", &ask.back))
                            .child(hidden("seal", &ask.seal(s, c)))
                            .child(button("sepa-approve-go", "Approve payment").class("btn")),
                    );
            } else {
                card = card.child(el("p").id("approve-none").class("hint").text(format!(
                    "You have no account at {} that can pay this.",
                    s.brand
                )));
            }
        }
    }
    if paid.is_none() && plain(&ask.back) {
        card = card.child(
            link(
                "approve-cancel",
                ask.back.as_str(),
                "Cancel and return to the merchant",
            )
            .class("btn ghost"),
        );
    }
    let body = vec![
        el("section")
            .class("summary")
            .child(div("title").child(el("h1").id("lead").text("Approve a payment"))),
        div("board").child(div("col main-col").child(card)).child(
            el("aside")
                .class("panel refcard col side-col")
                .child(el("h2").text("Your accounts"))
                .child(accounts_list(s, "approve-accounts", &accounts)),
        ),
    ];
    p.document(
        &format!("Approve a payment — {}", s.brand),
        "page-transfers",
        "pay",
        body,
    )
}
