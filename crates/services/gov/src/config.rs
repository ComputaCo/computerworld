//! An agency as data. Everything an office does — the forms it takes, what it checks,
//! what it charges, how long it takes, what it issues, what it then expects back and
//! what it mails — is a `Program` in the agency's seed. The code is the clerk; the seed is
//! the statute and the procedures manual.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn yes() -> bool {
    true
}

/// One question on a form.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub hint: String,
    /// `text`, `name` (a business name), `date`, `money`, `integer`, `choice`, `ssn`,
    /// `ein`, `email`, `zip`, `phone`, `state`, `yesno`, or `record` (one of the
    /// applicant's records of the program's `against` kinds).
    pub kind: String,
    #[serde(default = "yes")]
    pub required: bool,
    pub choices: Vec<String>,
    /// Bounds for `integer` (the number) and `money` (whole dollars).
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub max_len: Option<usize>,
    /// A `name` must end with one of these designators (`LLC`, `Inc.`), compared without case.
    pub suffixes: Vec<String>,
    /// A `name` must be distinguishable from every name on the register of the kind the
    /// program issues.
    pub unique: bool,
    /// What the field starts with: `account.name`, `account.address`, `account.zip`,
    /// `account.email`, `account.phone`, or `record.<field>` once a record is chosen.
    pub prefill: String,
}

/// One document the applicant uploads, as `Key: value` lines.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Attachment {
    pub name: String,
    pub label: String,
    pub hint: String,
    #[serde(default = "yes")]
    pub required: bool,
    /// Lines the sheet must carry; a missing one is an incomplete submittal.
    pub keys: Vec<String>,
}

/// A number the office works out from the answers, in cents.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Computed {
    pub name: String,
    pub label: String,
    /// `difference` (first minus the rest, never below zero) or `rate` (`of` times `bps`).
    pub kind: String,
    pub of: Vec<String>,
    pub bps: u64,
}

/// A table keyed by another answer: the sign area a zone allows.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Lookup {
    pub field: String,
    pub table: BTreeMap<String, f64>,
}

/// A requirement the reviewer holds the submission to. The value is a field's answer, a
/// computed amount, or a line of an attachment; `reason` is what the applicant is told
/// when it is not met (`{{value}}`, `{{limit}}` and any answer can be named in it).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Rule {
    pub field: String,
    pub attachment: String,
    pub key: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub max_by: Option<Lookup>,
    pub one_of: Vec<String>,
    /// The value must not contain any of these (a P.O. box for a registered office).
    pub lacks: Vec<String>,
    /// The value must contain one of these (an address in the state).
    pub has: Vec<String>,
    /// The value must not exceed another answer (exempt sales over gross sales).
    pub max_of: String,
    /// The value must equal another field's answer.
    pub same_as: String,
    /// The value (a business name) must not be taken on the register.
    pub available: bool,
    /// The value (an SSN) must belong, in the identity records, to the person named in
    /// this field.
    pub ssn_of: String,
    /// `corrections` (the default: the applicant fixes and resubmits) or `reject`.
    pub outcome: String,
    pub reason: String,
}

/// A lookup the office makes at another office before it reviews: a revenue department
/// confirming the entity number with the Secretary of State.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Verify {
    /// `{{answer}}`s are filled in; the answer is JSON with the `expect`ed fields.
    pub url: String,
    pub expect: BTreeMap<String, String>,
    pub outcome: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Late {
    pub flat_cents: u64,
    /// A share of `Fee::field` per month or part of a month late, capped at `max_bps`.
    pub bps_per_month: u64,
    pub max_bps: u64,
    pub min_cents: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Fee {
    pub base_cents: u64,
    /// A computed amount (the tax due) the filing also pays.
    pub field: String,
    /// A share of a `money` answer (a permit's valuation), in basis points.
    pub bps_of: String,
    pub bps: u64,
    pub late: Option<Late>,
    /// `card` and/or `bank`. Empty means card.
    pub methods: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Review {
    /// `instant` (decided as it is submitted), `queue` (decided by the office's system
    /// when `business_days` have passed, or earlier by staff) or `staff` (waits for a
    /// person at the office).
    pub mode: String,
    pub business_days: u64,
    pub rules: Vec<Rule>,
    pub verify: Vec<Verify>,
    /// How long an applicant has to answer a correction notice before the file closes.
    pub corrections_days: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LetterSpec {
    pub subject: String,
    pub body: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Numbering {
    pub prefix: String,
    pub start: u64,
    pub width: usize,
    /// Put a dash after this many digits (`92-1000001`).
    pub dash_after: usize,
}

/// A filing a record owes back on a schedule: an annual report, a monthly return.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ObligationSpec {
    pub program: String,
    /// `month`, `quarter` or `year` (a year from the record's issue month, due at the end
    /// of its anniversary month).
    pub every: String,
    /// For months and quarters: the day of the month after the period that it is due.
    pub due_day: u32,
    pub grace_days: u64,
    pub notice: LetterSpec,
    /// What the record becomes once a filing is overdue (`delinquent`), and what it
    /// becomes `lapse_days` after the due date if it is still not filed.
    pub overdue_status: String,
    pub lapse_days: u64,
    pub lapse_status: String,
    pub lapse_letter: LetterSpec,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InspectionSpec {
    pub kind: String,
    /// The earliest slot is this many business days out; `window_days` are offered.
    pub lead_days: u64,
    pub window_days: u64,
    pub per_day: u64,
    /// `pass` when the office's inspector passes it on the day without a person at the
    /// office; empty when staff record the result.
    pub result: String,
    /// What the record becomes when this inspection passes (`finaled`).
    pub final_status: String,
}

/// What an approved application puts on the register.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Issue {
    pub kind: String,
    pub label: String,
    pub number: Numbering,
    pub name_field: String,
    /// Shown on the public register (`/search`).
    pub public: bool,
    pub status: String,
    pub letter: LetterSpec,
    pub obligations: Vec<ObligationSpec>,
    pub inspections: Vec<InspectionSpec>,
    /// A permit lapses this many days after issue unless finaled.
    pub expires_days: u64,
}

/// What an approved filing against a record changes.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OnApprove {
    pub record_status: String,
    /// Answers copied onto the record (a new registered agent).
    pub record_fields: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Page {
    pub title: String,
    pub intro: String,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Program {
    pub title: String,
    pub summary: String,
    pub category: String,
    pub order: u32,
    /// Needs an account whose identity is verified (most do).
    #[serde(default = "yes")]
    pub verified: bool,
    /// Filed about an existing record of one of these kinds (an annual report, a return).
    pub against: Vec<String>,
    pub pages: Vec<Page>,
    pub attachments: Vec<Attachment>,
    pub computed: Vec<Computed>,
    pub fee: Fee,
    pub review: Review,
    pub issue: Option<Issue>,
    pub on_approve: OnApprove,
    /// `approved`, `corrections`, `rejected`, `withdrawn`: what the office mails.
    pub letters: BTreeMap<String, LetterSpec>,
    /// A case number reads `<case_prefix><year>-<sequence>`.
    pub case_prefix: String,
}

/// A person the identity records know, by OS user.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Resident {
    pub name: String,
    pub dob: String,
    pub ssn: String,
    pub address: String,
    pub zip: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Identity {
    /// Another service whose seed `residents` are this office's identity records.
    pub from: String,
    /// Wrong codes before the account is locked.
    pub attempts: u32,
}
