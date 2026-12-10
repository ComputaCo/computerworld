//! Small-business accounting online, as QuickBooks Online or Xero do it: a double-entry
//! general ledger every other record posts to, with invoicing (net terms, due dates,
//! reminders, partial payments, collection by ACH debit), bills with an approver who is not
//! the person who entered them, payroll (gross to net through fixed withholding tables,
//! direct deposit by ACH, pay stubs, tax deposits), sales tax collected on invoices and
//! filed monthly, a bank feed pulled from the company's bank over the network, bank
//! reconciliation against the statement, and a month-end close that locks the period.
//!
//! The ledger never moves money itself. Paying a bill, running payroll or collecting an
//! invoice sends an ACH file to the company's bank through the bank's API, as the person
//! who pressed the button; the bank's cut-offs and the operator's windows decide when it
//! settles, and the bank feed is how the books learn what really happened, returns
//! included. Every amount is integer cents and every date a day on the world clock.
//!
//! One company per team: a person sees the company whose `team` lists them. Records live at
//! `/state/services/<id>/state/companies/<company>/…` with sequential ids (`INV-1001`,
//! `BILL-0001`, `JE-0001`, `PMT-0001`, `BP-0001`, `PR-0001`, `FL-0001`).
mod books;
mod pages;
mod work;

use cw_finance_rails::time;
use cw_protocol::{HttpRequest, HttpResponse, PageTheme, Result};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_common as web;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub use books::{chart, Balances};

pub struct LedgerService;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LedgerState {
    pub brand: String,
    pub theme: PageTheme,
    pub companies: BTreeMap<String, Company>,
    pub armed: BTreeSet<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Company {
    pub id: String,
    pub name: String,
    /// The name on ACH entries and invoices.
    pub legal_name: String,
    pub owner: String,
    pub team: Vec<String>,
    /// Who may approve bills and payroll; never the person who entered them.
    pub approvers: Vec<String>,
    pub address: String,
    pub email: String,
    /// The mail service invoices and reminders are sent through, as the person sending.
    pub mail_host: String,
    pub sales_tax: SalesTax,
    /// `semimonthly` (24 a year) or `biweekly` (26).
    pub pay_frequency: String,
    pub accounts: BTreeMap<String, LedgerAccount>,
    pub journal: BTreeMap<String, JournalEntry>,
    pub customers: BTreeMap<String, Party>,
    pub vendors: BTreeMap<String, Party>,
    pub invoices: BTreeMap<String, Invoice>,
    pub payments: BTreeMap<String, ReceivedPayment>,
    pub bills: BTreeMap<String, Bill>,
    pub bill_payments: BTreeMap<String, BillPayment>,
    pub employees: BTreeMap<String, Employee>,
    pub payroll: BTreeMap<String, PayrollRun>,
    pub tax_returns: BTreeMap<String, TaxReturn>,
    pub feed: BTreeMap<String, FeedLine>,
    pub reconciliations: BTreeMap<String, Reconciliation>,
    /// Entries dated on or before this day are locked: the month is closed.
    pub closed_through: String,
    pub closes: BTreeMap<String, Close>,
    pub activity: Vec<Activity>,
    pub next: BTreeMap<String, u64>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SalesTax {
    pub rate_bps: i64,
    pub agency: String,
    /// Where the agency is paid, by ACH.
    pub routing_number: String,
    pub account_number: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LedgerAccount {
    pub code: String,
    pub name: String,
    /// `asset`, `liability`, `equity`, `income`, `expense`.
    pub kind: String,
    /// `bank`, `ar`, `ap`, `sales_tax`, `payroll`, `clearing`, or empty.
    pub role: String,
    /// For a bank account: the bank's host and the account id there the feed reads, its
    /// routing and account numbers, and the last bank line already imported.
    pub bank_host: String,
    pub bank_account: String,
    pub routing_number: String,
    pub account_number: String,
    pub synced_tick: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Line {
    pub account: String,
    pub debit_cents: i64,
    pub credit_cents: i64,
    pub memo: String,
    /// A bank line's feed match, once the bank has shown it.
    pub cleared: String,
    /// The reconciliation that accepted it.
    pub reconciled: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct JournalEntry {
    pub id: String,
    pub date: String,
    pub memo: String,
    pub lines: Vec<Line>,
    /// What wrote it: `invoice:INV-1001`, `payment:PMT-0001`, `manual`, …
    pub source: String,
    pub created_by: String,
    pub created: u64,
    pub reversed_by: String,
    pub reverses: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Party {
    pub id: String,
    pub name: String,
    pub email: String,
    pub address: String,
    /// `net15`, `net30`, `due_on_receipt`.
    pub terms: String,
    pub routing_number: String,
    pub account_number: String,
    /// A customer's signed authorization to collect by ACH debit.
    pub ach_debit_authorized: bool,
    /// A vendor's usual expense account.
    pub expense_account: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InvoiceLine {
    pub description: String,
    pub quantity: i64,
    pub rate_cents: i64,
    pub amount_cents: i64,
    pub taxable: bool,
    pub account: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Invoice {
    pub id: String,
    pub customer: String,
    pub date: String,
    pub terms: String,
    pub due: String,
    pub lines: Vec<InvoiceLine>,
    pub subtotal_cents: i64,
    pub tax_cents: i64,
    pub total_cents: i64,
    pub paid_cents: i64,
    pub balance_cents: i64,
    /// `open`, `partial`, `paid`, `void`; overdue is read from the clock.
    pub status: String,
    pub memo: String,
    pub created_by: String,
    pub sent_to: String,
    pub reminders: Vec<String>,
    pub je: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ReceivedPayment {
    pub id: String,
    pub customer: String,
    pub date: String,
    pub amount_cents: i64,
    /// `ach_credit`, `ach_debit`, `check`, `wire`, `card`.
    pub method: String,
    pub reference: String,
    /// `(invoice, cents)` each payment was applied to.
    pub applied: Vec<(String, i64)>,
    /// The ledger account it was deposited to: a bank, or ACH in transit.
    pub deposit_account: String,
    /// `recorded`, `in_transit` (an ACH debit not yet settled), `returned`.
    pub status: String,
    pub return_code: String,
    pub je: String,
    pub created_by: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BillLine {
    pub account: String,
    pub description: String,
    pub amount_cents: i64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Bill {
    pub id: String,
    pub vendor: String,
    /// The vendor's own invoice number.
    pub number: String,
    pub date: String,
    pub due: String,
    pub lines: Vec<BillLine>,
    pub total_cents: i64,
    pub paid_cents: i64,
    pub balance_cents: i64,
    /// `awaiting_approval`, `approved`, `partial`, `paid`, `rejected`.
    pub status: String,
    pub created_by: String,
    pub approved_by: String,
    pub je: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BillPayment {
    pub id: String,
    pub bill: String,
    pub vendor: String,
    pub date: String,
    pub amount_cents: i64,
    pub bank_account: String,
    /// `sending` (the bank has not answered), `sent` (an ACH entry waits for its cut-off),
    /// `failed`, `returned`.
    pub status: String,
    pub trace: String,
    pub effective_date: String,
    pub return_code: String,
    pub je: String,
    pub created_by: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Employee {
    pub id: String,
    pub name: String,
    /// The person's own login, for their pay stubs.
    pub actor: String,
    /// `salary` or `hourly`.
    pub pay_type: String,
    pub annual_salary_cents: i64,
    pub hourly_rate_cents: i64,
    /// `single` or `married`.
    pub filing_status: String,
    pub state: String,
    pub routing_number: String,
    pub account_number: String,
    pub ytd_gross_cents: i64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PayStub {
    pub employee: String,
    pub name: String,
    pub hours: i64,
    pub gross_cents: i64,
    pub federal_cents: i64,
    pub social_security_cents: i64,
    pub medicare_cents: i64,
    pub state_cents: i64,
    pub net_cents: i64,
    pub employer_social_security_cents: i64,
    pub employer_medicare_cents: i64,
    pub futa_cents: i64,
    pub suta_cents: i64,
    pub ytd_gross_cents: i64,
    pub trace: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PayrollRun {
    pub id: String,
    pub period_start: String,
    pub period_end: String,
    pub pay_date: String,
    /// `draft`, `approved` (sent to the bank), `failed`.
    pub status: String,
    pub stubs: Vec<PayStub>,
    pub gross_cents: i64,
    pub net_cents: i64,
    pub employee_taxes_cents: i64,
    pub employer_taxes_cents: i64,
    pub bank_account: String,
    pub created_by: String,
    pub approved_by: String,
    pub effective_date: String,
    pub je: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TaxReturn {
    pub id: String,
    /// `sales_tax` or `payroll`.
    pub kind: String,
    pub period: String,
    pub agency: String,
    pub taxable_sales_cents: i64,
    pub tax_cents: i64,
    pub due: String,
    pub filed: String,
    pub filed_by: String,
    /// `sending`, `paid` (an ACH entry waits at the bank), `failed`.
    pub status: String,
    pub trace: String,
    pub je: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FeedLine {
    pub id: String,
    pub account: String,
    pub bank_tx: String,
    pub date: String,
    pub description: String,
    pub memo: String,
    pub amount_cents: i64,
    pub reference: String,
    /// `for_review`, `matched`, `added`, `excluded`.
    pub status: String,
    /// What it was matched to or added as: a journal entry id.
    pub je: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Reconciliation {
    pub id: String,
    pub account: String,
    pub statement_date: String,
    pub statement_balance_cents: i64,
    pub beginning_balance_cents: i64,
    pub cleared_cents: i64,
    pub difference_cents: i64,
    /// `completed`, or `out_of_balance` for an attempt the difference refused.
    pub status: String,
    pub by: String,
    pub lines: usize,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Close {
    pub period: String,
    pub closed_by: String,
    pub closed: u64,
    pub net_income_cents: i64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Activity {
    pub tick: u64,
    pub actor: String,
    pub what: String,
}

impl LedgerState {
    pub fn company_of(&self, actor: &str) -> Option<&Company> {
        self.companies
            .values()
            .find(|c| c.team.iter().any(|m| m == actor))
    }
    fn company_id(&self, actor: &str) -> Option<String> {
        self.company_of(actor).map(|c| c.id.clone())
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
}
impl Company {
    pub(crate) fn take(&mut self, counter: &str) -> u64 {
        let start = match counter {
            "invoice" => 1001,
            _ => 1,
        };
        let n = self.next.entry(counter.to_owned()).or_insert(start);
        let v = *n;
        *n += 1;
        v
    }
    fn log(&mut self, tick: u64, actor: &str, what: String) {
        self.activity.push(Activity {
            tick,
            actor: actor.to_owned(),
            what,
        });
        if self.activity.len() > 200 {
            self.activity.remove(0);
        }
    }
}

impl Service for LedgerService {
    fn kind(&self) -> &str {
        "ledger"
    }
    fn initialize(&self, initial: Value, _: &ServiceContext) -> Result<Value> {
        let gated = web::shape(initial, &["theme", "companies"], &[])?;
        web::theme(&gated)?;
        let mut s: LedgerState = web::load(&gated)?;
        if s.brand.is_empty() {
            s.brand = "Books".into();
        }
        for (id, c) in s.companies.iter_mut() {
            c.id = id.clone();
            if c.pay_frequency.is_empty() {
                c.pay_frequency = "semimonthly".into();
            }
            for (code, a) in chart() {
                c.accounts.entry(code.clone()).or_insert(a);
            }
            for (code, a) in c.accounts.iter_mut() {
                a.code = code.clone();
            }
            c.check().map_err(cw_protocol::SimError::invalid)?;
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
        let mut s: LedgerState = web::load(state)?;
        if r.method == "GET" {
            return Ok(ServiceTransition {
                response: pages::get(&s, c, r)?,
                effects: vec![],
            });
        }
        if r.method != "POST" {
            return Ok(ServiceTransition {
                response: web::error(405, "method not allowed")?,
                effects: vec![],
            });
        }
        let (response, effects, changed) = work::post(&mut s, c, r)?;
        if changed {
            web::save(state, &s)?;
        }
        Ok(ServiceTransition { response, effects })
    }
    fn on_effect(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        token: &str,
        result: &ServiceEffectResult,
    ) -> Result<Vec<ServiceEffect>> {
        let mut s: LedgerState = web::load(state)?;
        let effects = work::on_effect(&mut s, c, token, result);
        web::save(state, &s)?;
        Ok(effects)
    }
}

/// Today's date on the world clock.
pub(crate) fn today(tick: u64) -> String {
    time::date_of(tick)
}
