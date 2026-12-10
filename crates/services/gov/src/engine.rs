//! The office itself: accounts and identity proofing, applications as cases moving
//! through intake, payment, outside checks, review, corrections and decision, the
//! register of what was issued, the filings each record then owes on the world clock,
//! inspections, and the letters all of it produces.
//!
//! Nothing here speaks HTTP; every change that has to happen later or elsewhere is
//! pushed onto `fx` as a `ServiceEffect`: a timer for a deadline or a review that takes
//! business days, a request to another office, a letter for the postal service.
use crate::cal::{self, Date};
use crate::config::*;
use crate::util::{self, money};
use cw_protocol::{HttpRequest, PageTheme};
use cw_sdk::ServiceEffect;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

type Fx = Vec<ServiceEffect>;
pub type Outcome<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AgencyState {
    pub name: String,
    pub short: String,
    pub jurisdiction: String,
    /// The banner line: `An official website of the State of Arden`.
    pub banner: String,
    pub seal: String,
    pub tagline: String,
    /// The office's own mailing address, the return address on its letters.
    pub address: String,
    pub phone: String,
    pub skin: String,
    pub theme: PageTheme,
    pub identity: Identity,
    pub residents: BTreeMap<String, Resident>,
    /// Where letters are posted: a postal service's `/api/deliver`. Empty keeps them only
    /// in the portal's correspondence.
    pub post: String,
    /// Business days a letter is in the mail.
    pub mail_days: u64,
    pub staff: Vec<String>,
    /// The convenience fee on a card payment, in basis points.
    pub card_fee_bps: u64,
    pub programs: BTreeMap<String, Program>,
    /// The public register's title (`Business entity search`); empty for none.
    pub register: String,

    pub accounts: BTreeMap<String, Account>,
    pub cases: BTreeMap<String, Case>,
    pub records: BTreeMap<String, Record>,
    pub obligations: BTreeMap<String, Obligation>,
    pub letters: BTreeMap<String, Letter>,
    pub payments: BTreeMap<String, Payment>,
    pub inspections: BTreeMap<String, Inspection>,
    pub counters: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Account {
    pub actor: String,
    pub name: String,
    pub dob: String,
    pub ssn_last4: String,
    pub address: String,
    pub zip: String,
    pub email: String,
    pub phone: String,
    pub verified: bool,
    /// `records` (matched the identity records online) or `mailed code`.
    pub method: String,
    pub code: String,
    pub attempts: u32,
    pub locked: bool,
    pub created: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Event {
    pub tick: u64,
    pub status: String,
    pub by: String,
    pub note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Case {
    pub id: String,
    pub program: String,
    pub actor: String,
    /// `draft`, `verifying`, `in_review`, `corrections_required`, `approved`, `rejected`,
    /// `withdrawn`.
    pub status: String,
    pub confirmation: String,
    /// The record a filing is about, and the obligation it answers.
    pub record: String,
    pub obligation: String,
    pub period: String,
    /// Pages whose answers passed validation.
    pub pages_done: Vec<usize>,
    pub answers: BTreeMap<String, String>,
    pub attachments: BTreeMap<String, String>,
    pub computed: BTreeMap<String, u64>,
    pub fee_cents: u64,
    pub late_cents: u64,
    pub paid_cents: u64,
    pub payment: String,
    pub signed: String,
    pub created: u64,
    pub submitted: u64,
    /// When the office's target for a decision falls.
    pub due: u64,
    pub decided: u64,
    pub response_due: u64,
    pub revision: u32,
    pub checks: BTreeMap<String, String>,
    /// What the reviewer said needs to change, newest last.
    pub comments: Vec<Event>,
    pub reasons: Vec<String>,
    pub history: Vec<Event>,
    pub issued: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Record {
    pub number: String,
    pub kind: String,
    pub label: String,
    pub program: String,
    pub name: String,
    pub status: String,
    pub owner: String,
    /// People the owner authorised to act on the record (an accountant, a contractor).
    pub team: Vec<String>,
    pub fields: BTreeMap<String, String>,
    pub issued: u64,
    /// The civil date it was issued, for a record a world seeds from before the clock
    /// began (`2019-03-04`); empty means the date `issued` falls on.
    pub since: String,
    pub case: String,
    pub history: Vec<Event>,
}
impl Record {
    pub fn date(&self) -> Date {
        cal::parse_date(&self.since).unwrap_or_else(|| cal::date(self.issued))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Obligation {
    pub id: String,
    pub record: String,
    pub program: String,
    /// Which of the issuing program's obligations this is, and which period of it.
    pub spec: usize,
    pub seq: u32,
    pub label: String,
    pub start: String,
    pub end: String,
    pub due: u64,
    /// `open`, `filed`, `overdue`.
    pub status: String,
    pub case: String,
    pub filed: u64,
    pub next_created: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Letter {
    pub id: String,
    pub to: String,
    pub name: String,
    pub address: String,
    pub kind: String,
    pub subject: String,
    pub body: String,
    pub case: String,
    pub record: String,
    pub mailed: u64,
    /// When the postal service is expected to put it in the mailbox.
    pub delivered: u64,
    /// `` (not posted), `posted`, `accepted`, `returned`.
    pub post: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Payment {
    pub id: String,
    pub case: String,
    pub actor: String,
    pub amount_cents: u64,
    pub convenience_cents: u64,
    pub method: String,
    pub last4: String,
    pub confirmation: String,
    pub tick: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Inspection {
    pub id: String,
    pub record: String,
    pub kind: String,
    pub date: String,
    pub at: u64,
    /// `scheduled`, `passed`, `failed`.
    pub status: String,
    pub result: String,
    pub by: String,
    pub requested: u64,
}

/// Fields a person submitted, by name.
pub type Form = BTreeMap<String, String>;

/// A payment as the pay page collects it.
pub struct Tender<'a> {
    pub method: &'a str,
    pub name: &'a str,
    pub card: &'a str,
    pub expiry: &'a str,
    pub cvc: &'a str,
    pub routing: &'a str,
    pub account: &'a str,
}

fn event(tick: u64, status: &str, by: &str, note: impl Into<String>) -> Event {
    Event {
        tick,
        status: status.into(),
        by: by.into(),
        note: note.into(),
    }
}

impl AgencyState {
    fn next(&mut self, key: &str) -> u64 {
        let n = self.counters.entry(key.to_owned()).or_insert(0);
        *n += 1;
        *n
    }
    pub fn account(&self, actor: &str) -> Option<&Account> {
        self.accounts.get(actor)
    }
    pub fn program(&self, id: &str) -> Outcome<&Program> {
        self.programs
            .get(id)
            .ok_or_else(|| format!("{} offers no service called {id}", self.name))
    }
    pub fn mail_due(&self, tick: u64) -> u64 {
        cal::add_business_days(tick, self.mail_days.max(1), 14)
    }

    // ------------------------------------------------------------------ accounts

    /// Opens an account and proofs the person against the identity records: a match is
    /// verified at once; anything else is mailed a code to the address on file.
    pub fn open_account(
        &mut self,
        actor: &str,
        form: &Form,
        tick: u64,
        fx: &mut Fx,
    ) -> Outcome<bool> {
        if self.accounts.contains_key(actor) {
            return Err("you already have an account; sign in instead".into());
        }
        let get = |k: &str| form.get(k).map(|s| s.trim().to_owned()).unwrap_or_default();
        let name = get("name");
        if name.split_whitespace().count() < 2 {
            return Err("enter your full legal name, first and last".into());
        }
        let dob = cal::parse_date(&get("dob")).ok_or("enter your date of birth as MM/DD/YYYY")?;
        let ssn = util::digits(&get("ssn"));
        if ssn.len() != 9 {
            return Err("a Social Security number has nine digits".into());
        }
        let address = get("address");
        if address.len() < 6 {
            return Err("enter your home street address".into());
        }
        let zip = get("zip");
        if !(zip.len() == 5 && zip.chars().all(|c| c.is_ascii_digit())) {
            return Err("a ZIP code has five digits".into());
        }
        let email = get("email");
        if !email.contains('@') || !email.split('@').nth(1).unwrap_or("").contains('.') {
            return Err("enter an email address we can reach you at".into());
        }
        let matched = self.residents.get(actor).is_some_and(|r| {
            util::same(&r.name, &name)
                && cal::parse_date(&r.dob) == Some(dob)
                && util::digits(&r.ssn) == ssn
        });
        let mut account = Account {
            actor: actor.into(),
            name: name.clone(),
            dob: dob.iso(),
            ssn_last4: ssn[5..].into(),
            address: address.clone(),
            zip: zip.clone(),
            email,
            phone: get("phone"),
            created: tick,
            ..Account::default()
        };
        if matched {
            account.verified = true;
            account.method = "records".into();
            self.accounts.insert(actor.into(), account);
            return Ok(true);
        }
        let code = util::digit_code(&[&self.name, actor, &tick.to_string(), "verify"], 6);
        account.code = code.clone();
        self.accounts.insert(actor.into(), account);
        let values = BTreeMap::from([
            ("code".to_owned(), code),
            ("name".to_owned(), name),
            ("agency".to_owned(), self.name.clone()),
        ]);
        self.mail(
            actor,
            "verification",
            "Your identity verification code",
            &util::fill(
                "Dear {{name}},\n\nSomeone, we hope you, opened an online account with the {{agency}} and we could not confirm their identity from our records. To finish verifying the account, sign in and enter this code:\n\n    {{code}}\n\nThe code was mailed to the address on the account and is good for 30 days. If you did not open this account, call us.",
                &values,
            ),
            "",
            "",
            tick,
            fx,
        );
        Ok(false)
    }
    pub fn confirm_code(&mut self, actor: &str, code: &str) -> Outcome<()> {
        let limit = if self.identity.attempts == 0 {
            3
        } else {
            self.identity.attempts
        };
        let a = self
            .accounts
            .get_mut(actor)
            .ok_or("open an account first")?;
        if a.verified {
            return Ok(());
        }
        if a.locked {
            return Err(
                "this account is locked after too many wrong codes; call us to unlock it".into(),
            );
        }
        if a.code.is_empty() || util::digits(code) != a.code {
            a.attempts += 1;
            if a.attempts >= limit {
                a.locked = true;
                return Err(
                    "that code is wrong, and the account is now locked; call us to unlock it"
                        .into(),
                );
            }
            return Err(format!(
                "that code does not match the one we mailed you ({} attempt{} left)",
                limit - a.attempts,
                if limit - a.attempts == 1 { "" } else { "s" }
            ));
        }
        a.verified = true;
        a.method = "mailed code".into();
        Ok(())
    }

    // ------------------------------------------------------------------ cases

    fn may_act(&self, actor: &str, record: &Record) -> bool {
        record.owner == actor || record.team.iter().any(|m| m == actor)
    }
    pub fn case_of(&self, actor: &str, id: &str) -> Outcome<&Case> {
        let c = self
            .cases
            .get(id)
            .ok_or_else(|| format!("there is no case {id}"))?;
        if c.actor != actor && !self.staff.iter().any(|s| s == actor) {
            return Err(format!("case {id} belongs to another account"));
        }
        Ok(c)
    }
    pub fn start(&mut self, actor: &str, program: &str, tick: u64) -> Outcome<String> {
        let p = self.program(program)?.clone();
        let account = self
            .account(actor)
            .ok_or("open an account before you apply")?
            .clone();
        if p.verified && !account.verified {
            return Err("verify your identity before you file; enter the code we mailed you on your account page".into());
        }
        let n = self.next("case");
        let year = cal::date(tick).year;
        let prefix = if p.case_prefix.is_empty() {
            self.short.clone() + "-"
        } else {
            p.case_prefix.clone()
        };
        let id = format!("{prefix}{year}-{n:06}");
        let mut answers = BTreeMap::new();
        for f in p.pages.iter().flat_map(|pg| &pg.fields) {
            let v = match f.prefill.as_str() {
                "account.name" => account.name.clone(),
                "account.address" => account.address.clone(),
                "account.zip" => account.zip.clone(),
                "account.email" => account.email.clone(),
                "account.phone" => account.phone.clone(),
                _ => continue,
            };
            answers.insert(f.name.clone(), v);
        }
        self.cases.insert(
            id.clone(),
            Case {
                id: id.clone(),
                program: program.into(),
                actor: actor.into(),
                status: "draft".into(),
                answers,
                created: tick,
                history: vec![event(tick, "draft", actor, "Application started")],
                ..Case::default()
            },
        );
        Ok(id)
    }
    fn editable(c: &Case) -> Outcome<()> {
        match c.status.as_str() {
            "draft" | "corrections_required" => Ok(()),
            s => Err(format!(
                "case {} is {} and can no longer be changed",
                c.id,
                s.replace('_', " ")
            )),
        }
    }
    /// Validates one answer, returning it in the office's own spelling.
    fn check_field(&self, actor: &str, p: &Program, f: &Field, raw: &str) -> Outcome<String> {
        let v = raw.trim();
        if v.is_empty() {
            return if f.required {
                Err(format!("{} is required", f.label))
            } else {
                Ok(String::new())
            };
        }
        let len = f.max_len.unwrap_or(200);
        if v.chars().count() > len {
            return Err(format!("{} must be {len} characters or fewer", f.label));
        }
        let bounded = |n: i64, what: &str| -> Outcome<()> {
            if let Some(min) = f.min.filter(|m| n < *m) {
                return Err(format!("{} must be at least {what}{min}", f.label));
            }
            if let Some(max) = f.max.filter(|m| n > *m) {
                return Err(format!("{} must be at most {what}{max}", f.label));
            }
            Ok(())
        };
        Ok(match f.kind.as_str() {
            "name" => {
                if !f.suffixes.is_empty()
                    && !f
                        .suffixes
                        .iter()
                        .any(|s| v.to_ascii_lowercase().ends_with(&s.to_ascii_lowercase()))
                {
                    return Err(format!(
                        "{} must end with {}",
                        f.label,
                        f.suffixes.join(", or ")
                    ));
                }
                if f.unique {
                    if let Some(kind) = p.issue.as_ref().map(|i| i.kind.as_str()) {
                        if let Some(r) = self.taken(v, kind) {
                            return Err(format!(
                                "{v} is not distinguishable from {} ({}) on the register; choose another name",
                                r.name, r.number
                            ));
                        }
                    }
                }
                v.split_whitespace().collect::<Vec<_>>().join(" ")
            }
            "date" => cal::parse_date(v)
                .ok_or_else(|| format!("{} must be a date, MM/DD/YYYY", f.label))?
                .iso(),
            "money" => {
                let cents = util::parse_money(v).map_err(|e| format!("{}: {e}", f.label))?;
                bounded((cents / 100) as i64, "$")?;
                util::dollars(cents)
            }
            "integer" => {
                let n: i64 = v
                    .replace(',', "")
                    .parse()
                    .map_err(|_| format!("{} must be a whole number", f.label))?;
                bounded(n, "")?;
                n.to_string()
            }
            "choice" => f
                .choices
                .iter()
                .find(|c| util::same(c, v))
                .cloned()
                .ok_or_else(|| format!("{} must be one of: {}", f.label, f.choices.join(", ")))?,
            "yesno" => match v.to_ascii_lowercase().as_str() {
                "yes" | "y" => "Yes".into(),
                "no" | "n" => "No".into(),
                _ => return Err(format!("{} must be Yes or No", f.label)),
            },
            "ssn" => {
                let d = util::digits(v);
                if d.len() != 9
                    || d.starts_with("000")
                    || d.starts_with("666")
                    || d.starts_with('9')
                {
                    return Err(format!("{} is not a valid Social Security number", f.label));
                }
                format!("{}-{}-{}", &d[..3], &d[3..5], &d[5..])
            }
            "ein" => {
                let d = util::digits(v);
                if d.len() != 9 {
                    return Err(format!("{} must be nine digits, as 12-3456789", f.label));
                }
                format!("{}-{}", &d[..2], &d[2..])
            }
            "email" => {
                if !v.contains('@') || !v.split('@').nth(1).unwrap_or("").contains('.') {
                    return Err(format!("{} must be an email address", f.label));
                }
                v.to_owned()
            }
            "zip" => {
                let d = util::digits(v);
                if d.len() != 5 || v.len() != 5 {
                    return Err(format!("{} must be a five-digit ZIP code", f.label));
                }
                d
            }
            "phone" => {
                let d = util::digits(v);
                if d.len() != 10 {
                    return Err(format!("{} must be a ten-digit phone number", f.label));
                }
                format!("({}) {}-{}", &d[..3], &d[3..6], &d[6..])
            }
            "state" => {
                if !(v.len() == 2 && v.chars().all(|c| c.is_ascii_alphabetic())) {
                    return Err(format!("{} must be a two-letter state code", f.label));
                }
                v.to_ascii_uppercase()
            }
            "record" => {
                let r = self
                    .records
                    .values()
                    .find(|r| util::same(&r.number, v) && p.against.contains(&r.kind))
                    .ok_or_else(|| {
                        format!("{v} is not a {} on our register", p.against.join(" or "))
                    })?;
                if !self.may_act(actor, r) {
                    return Err(format!(
                        "your account is not authorised for {}; its owner can add you",
                        r.number
                    ));
                }
                r.number.clone()
            }
            _ => v.to_owned(),
        })
    }
    /// A registered name the given one cannot be told apart from.
    pub fn taken(&self, name: &str, kind: &str) -> Option<&Record> {
        let key = util::name_key(name);
        self.records
            .values()
            .find(|r| r.kind == kind && util::name_key(&r.name) == key)
    }
    /// Kinds of record whose names share one register: an LLC and a corporation cannot
    /// both be `Northstar Press`.
    pub fn name_free(&self, name: &str) -> Option<&Record> {
        let key = util::name_key(name);
        let kinds: Vec<&str> = self
            .programs
            .values()
            .filter_map(|p| p.issue.as_ref())
            .filter(|i| i.public)
            .map(|i| i.kind.as_str())
            .collect();
        self.records
            .values()
            .find(|r| kinds.contains(&r.kind.as_str()) && util::name_key(&r.name) == key)
    }
    /// Saves one page; the errors come back by field, and the typed values are kept either way.
    pub fn save_page(
        &mut self,
        actor: &str,
        id: &str,
        page: usize,
        form: &Form,
    ) -> Outcome<Vec<(String, String)>> {
        let c = self.case_of(actor, id)?.clone();
        Self::editable(&c)?;
        let p = self.program(&c.program)?.clone();
        let pg = p.pages.get(page).ok_or("there is no such page")?;
        let mut errors = vec![];
        let mut answers = c.answers.clone();
        for f in &pg.fields {
            let raw = form.get(&f.name).cloned().unwrap_or_default();
            match self.check_field(actor, &p, f, &raw) {
                Ok(v) => {
                    answers.insert(f.name.clone(), v);
                }
                Err(e) => {
                    answers.insert(f.name.clone(), raw.trim().to_owned());
                    errors.push((f.name.clone(), e));
                }
            }
        }
        let record_field = pg
            .fields
            .iter()
            .find(|f| f.kind == "record")
            .map(|f| f.name.clone());
        let mut obligation = (c.obligation.clone(), c.period.clone(), c.record.clone());
        if let (Some(rf), true) = (record_field, errors.is_empty()) {
            let number = answers.get(&rf).cloned().unwrap_or_default();
            match self.owed(&number, &c.program) {
                Some(o) => obligation = (o.id.clone(), o.label.clone(), number.clone()),
                None if p.issue.is_none() && self.owes_anything(&c.program) => {
                    errors.push((rf.clone(), format!("nothing is due for {number} right now")));
                }
                None => obligation.2 = number.clone(),
            }
            // A field the record already knows starts filled in on the later pages.
            if let Some(r) = self.records.get(&number) {
                for f in p.pages.iter().flat_map(|pg| &pg.fields) {
                    if let Some(k) = f.prefill.strip_prefix("record.") {
                        if answers.get(&f.name).is_none_or(String::is_empty) {
                            let v = if k == "name" {
                                r.name.clone()
                            } else {
                                r.fields.get(k).cloned().unwrap_or_default()
                            };
                            answers.insert(f.name.clone(), v);
                        }
                    }
                }
            }
        }
        let c = self.cases.get_mut(id).expect("case exists");
        c.answers = answers;
        (c.obligation, c.period, c.record) = obligation;
        if errors.is_empty() {
            if !c.pages_done.contains(&page) {
                c.pages_done.push(page);
                c.pages_done.sort_unstable();
            }
        } else {
            c.pages_done.retain(|n| *n != page);
        }
        Ok(errors)
    }
    fn owes_anything(&self, program: &str) -> bool {
        self.programs
            .values()
            .filter_map(|p| p.issue.as_ref())
            .flat_map(|i| &i.obligations)
            .any(|o| o.program == program)
    }
    /// The earliest filing a record still owes under a program.
    pub fn owed(&self, record: &str, program: &str) -> Option<&Obligation> {
        self.obligations
            .values()
            .filter(|o| o.record == record && o.program == program && o.status != "filed")
            .min_by_key(|o| (o.due, o.id.clone()))
    }
    pub fn save_attachments(
        &mut self,
        actor: &str,
        id: &str,
        form: &Form,
    ) -> Outcome<Vec<(String, String)>> {
        let c = self.case_of(actor, id)?.clone();
        Self::editable(&c)?;
        let p = self.program(&c.program)?.clone();
        let mut errors = vec![];
        let c = self.cases.get_mut(id).expect("case exists");
        for a in &p.attachments {
            let text = form
                .get(&a.name)
                .map(|t| t.replace("\r\n", "\n"))
                .unwrap_or_default();
            let text = text.trim().to_owned();
            if text.is_empty() {
                c.attachments.remove(&a.name);
                if a.required {
                    errors.push((a.name.clone(), format!("{} is required", a.label)));
                }
                continue;
            }
            let lines = util::sheet(&text);
            let missing: Vec<&String> = a
                .keys
                .iter()
                .filter(|k| !lines.contains_key(&k.to_ascii_lowercase()))
                .collect();
            if !missing.is_empty() {
                errors.push((
                    a.name.clone(),
                    format!(
                        "{} is incomplete: it must show {}",
                        a.label,
                        missing
                            .iter()
                            .map(|k| format!("\"{k}:\""))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ));
            }
            c.attachments.insert(a.name.clone(), text);
        }
        Ok(errors)
    }
    pub fn compute(p: &Program, answers: &BTreeMap<String, String>) -> BTreeMap<String, u64> {
        let mut out: BTreeMap<String, u64> = BTreeMap::new();
        let cents = |k: &str, out: &BTreeMap<String, u64>| -> u64 {
            out.get(k)
                .copied()
                .or_else(|| answers.get(k).and_then(|v| util::parse_money(v).ok()))
                .unwrap_or(0)
        };
        for c in &p.computed {
            let v = match c.kind.as_str() {
                "difference" => {
                    let mut it = c.of.iter();
                    let first = it.next().map(|k| cents(k, &out)).unwrap_or(0);
                    it.fold(first, |acc, k| acc.saturating_sub(cents(k, &out)))
                }
                "rate" => {
                    let base = c.of.iter().map(|k| cents(k, &out)).sum::<u64>();
                    (base * c.bps + 5_000) / 10_000
                }
                _ => c.of.iter().map(|k| cents(k, &out)).sum(),
            };
            out.insert(c.name.clone(), v);
        }
        out
    }
    /// The fee and the late charge a filing owes if it is signed at `tick`.
    pub fn fee(&self, c: &Case, tick: u64) -> (u64, u64) {
        let Ok(p) = self.program(&c.program) else {
            return (0, 0);
        };
        let computed = Self::compute(p, &c.answers);
        let field = computed.get(&p.fee.field).copied().unwrap_or(0);
        let share = c
            .answers
            .get(&p.fee.bps_of)
            .and_then(|v| util::parse_money(v).ok())
            .map(|v| (v * p.fee.bps + 5_000) / 10_000)
            .unwrap_or(0);
        let fee = p.fee.base_cents + field + share;
        let late = match (&p.fee.late, self.obligations.get(&c.obligation)) {
            (Some(l), Some(o)) if tick > o.due => {
                let months = (tick - o.due).div_ceil(30 * cal::DAY);
                let bps = (months * l.bps_per_month).min(if l.max_bps == 0 {
                    u64::MAX
                } else {
                    l.max_bps
                });
                let pct = (field * bps + 5_000) / 10_000;
                l.flat_cents + pct.max(l.min_cents)
            }
            _ => 0,
        };
        (fee, late)
    }
    /// Every page, every attachment, and the signature; returns where the applicant goes next.
    pub fn sign(
        &mut self,
        actor: &str,
        id: &str,
        signature: &str,
        tick: u64,
        fx: &mut Fx,
    ) -> Outcome<String> {
        let c = self.case_of(actor, id)?.clone();
        Self::editable(&c)?;
        if c.status != "draft" {
            return Err(
                "this case was already submitted; use Resubmit to answer the corrections".into(),
            );
        }
        let p = self.program(&c.program)?.clone();
        for (i, pg) in p.pages.iter().enumerate() {
            if !c.pages_done.contains(&i) {
                return Err(format!(
                    "finish page {}, {}, before you sign",
                    i + 1,
                    pg.title
                ));
            }
        }
        for a in &p.attachments {
            if a.required && !c.attachments.contains_key(&a.name) {
                return Err(format!("upload the {} before you sign", a.label));
            }
        }
        let account = self.account(actor).ok_or("open an account first")?;
        if !util::same(signature, &account.name) {
            return Err(format!(
                "sign by typing your full name exactly as it is on your account ({})",
                account.name
            ));
        }
        let (fee, late) = self.fee(&c, tick);
        let computed = Self::compute(&p, &c.answers);
        let c = self.cases.get_mut(id).expect("case exists");
        c.signed = signature.trim().into();
        c.computed = computed;
        c.fee_cents = fee;
        c.late_cents = late;
        if fee + late == 0 {
            self.submit(id, tick, fx);
            return Ok(format!("/cases/{id}/confirmation"));
        }
        Ok(format!("/cases/{id}/pay"))
    }
    pub fn convenience(&self, amount: u64, method: &str) -> u64 {
        if method == "card" {
            (amount * self.card_fee_bps + 5_000) / 10_000
        } else {
            0
        }
    }
    pub fn methods(p: &Program) -> Vec<String> {
        if p.fee.methods.is_empty() {
            vec!["card".into()]
        } else {
            p.fee.methods.clone()
        }
    }
    pub fn pay(
        &mut self,
        actor: &str,
        id: &str,
        t: &Tender,
        tick: u64,
        fx: &mut Fx,
    ) -> Outcome<String> {
        let c = self.case_of(actor, id)?.clone();
        if c.status != "draft" || c.signed.is_empty() {
            return Err("sign the application before you pay".into());
        }
        let p = self.program(&c.program)?.clone();
        if !Self::methods(&p).iter().any(|m| m == t.method) {
            return Err(format!("{} does not take {} payments", p.title, t.method));
        }
        if t.name.split_whitespace().count() < 2 {
            return Err("enter the name on the account or card".into());
        }
        let amount = c.fee_cents + c.late_cents;
        let last4 = match t.method {
            "card" => {
                let d: String = t
                    .card
                    .chars()
                    .filter(|c| !c.is_whitespace() && *c != '-')
                    .collect();
                if !(13..=19).contains(&d.len())
                    || !d.chars().all(|c| c.is_ascii_digit())
                    || !util::luhn(&d)
                {
                    return Err("the card number is incomplete or invalid".into());
                }
                let (mm, yy) = t
                    .expiry
                    .trim()
                    .split_once('/')
                    .ok_or("enter the expiry as MM/YY")?;
                let (mm, yy): (u32, i64) = (
                    mm.trim()
                        .parse()
                        .map_err(|_| "the expiry month is invalid")?,
                    yy.trim()
                        .parse()
                        .map_err(|_| "the expiry year is invalid")?,
                );
                let today = cal::date(tick);
                if !(1..=12).contains(&mm) || (2000 + yy, mm) < (today.year, today.month) || yy > 99
                {
                    return Err("the card has expired or the expiry date is invalid".into());
                }
                let cvc = t.cvc.trim();
                if !(3..=4).contains(&cvc.len()) || !cvc.chars().all(|c| c.is_ascii_digit()) {
                    return Err("the card's security code is incomplete".into());
                }
                if d == "4000000000000002" {
                    return Err(
                        "the card was declined; try another card or pay from a bank account".into(),
                    );
                }
                d[d.len() - 4..].to_owned()
            }
            "bank" => {
                let routing = t.routing.trim();
                if !util::aba(routing) {
                    return Err("that is not a valid nine-digit routing number".into());
                }
                let acct = t.account.trim();
                if !(4..=17).contains(&acct.len()) || !acct.chars().all(|c| c.is_ascii_digit()) {
                    return Err("an account number is 4 to 17 digits".into());
                }
                acct[acct.len() - 4..].to_owned()
            }
            m => return Err(format!("unknown payment method {m}")),
        };
        let n = self.next("payment");
        let pid = format!("PMT-{n:06}");
        let confirmation = util::code(&[&self.name, &pid, id], 10);
        let convenience = self.convenience(amount, t.method);
        self.payments.insert(
            pid.clone(),
            Payment {
                id: pid.clone(),
                case: id.into(),
                actor: actor.into(),
                amount_cents: amount,
                convenience_cents: convenience,
                method: t.method.into(),
                last4,
                confirmation,
                tick,
            },
        );
        let c = self.cases.get_mut(id).expect("case exists");
        c.paid_cents = amount;
        c.payment = pid;
        self.submit(id, tick, fx);
        Ok(format!("/cases/{id}/confirmation"))
    }
    fn submit(&mut self, id: &str, tick: u64, fx: &mut Fx) {
        let name = self.name.clone();
        let c = self.cases.get_mut(id).expect("case exists");
        c.submitted = tick;
        c.confirmation = util::code(&[&name, id, "confirmation"], 12);
        c.history
            .push(event(tick, "submitted", &c.actor.clone(), "Submitted"));
        self.check(id, tick, fx);
    }
    /// Sends the outside checks, or goes straight to review when there are none.
    fn check(&mut self, id: &str, tick: u64, fx: &mut Fx) {
        let c = self.cases[id].clone();
        let Ok(p) = self.program(&c.program).cloned() else {
            return;
        };
        if p.review.verify.is_empty() {
            return self.enter_review(id, tick, fx);
        }
        let values = self.values(&c);
        for (i, v) in p.review.verify.iter().enumerate() {
            let url = util::fill(&v.url, &values);
            fx.push(ServiceEffect::Http {
                request: HttpRequest::get(url),
                reply_token: format!("verify:{id}:{}:{i}", c.revision),
            });
        }
        let c = self.cases.get_mut(id).expect("case exists");
        c.checks.clear();
        c.status = "verifying".into();
        c.history.push(event(
            tick,
            "verifying",
            "system",
            "Checking the details with other offices",
        ));
    }
    /// An answer from another office for one of a case's checks.
    pub fn on_verify(&mut self, token: &str, answer: Option<Value>, tick: u64, fx: &mut Fx) {
        let mut parts = token.splitn(4, ':').skip(1);
        let (Some(id), Some(rev), Some(i)) = (parts.next(), parts.next(), parts.next()) else {
            return;
        };
        let Some(c) = self.cases.get(id).cloned() else {
            return;
        };
        if c.status != "verifying" || c.revision.to_string() != rev {
            return;
        }
        let Ok(p) = self.program(&c.program).cloned() else {
            return;
        };
        let Some(v) = i.parse::<usize>().ok().and_then(|i| p.review.verify.get(i)) else {
            return;
        };
        let values = self.values(&c);
        let ok = answer.is_some_and(|a| {
            v.expect.iter().all(|(k, want)| {
                let want = util::fill(want, &values);
                let got = a.get(k).and_then(Value::as_str).unwrap_or("");
                if k == "name" {
                    util::name_key(got) == util::name_key(&want)
                } else {
                    util::same(got, &want)
                }
            })
        });
        let c = self.cases.get_mut(id).expect("case exists");
        c.checks.insert(
            i.into(),
            if ok {
                "matched".into()
            } else {
                "failed".into()
            },
        );
        if c.checks.len() == p.review.verify.len() {
            self.enter_review(id, tick, fx);
        }
    }
    fn enter_review(&mut self, id: &str, tick: u64, fx: &mut Fx) {
        let c = self.cases[id].clone();
        let Ok(p) = self.program(&c.program).cloned() else {
            return;
        };
        let mode = if p.review.mode.is_empty() {
            "instant"
        } else {
            p.review.mode.as_str()
        };
        let due = cal::add_business_days(tick, p.review.business_days, 17);
        let c = self.cases.get_mut(id).expect("case exists");
        c.status = "in_review".into();
        c.due = due;
        c.history.push(event(
            tick,
            "in_review",
            "system",
            match mode {
                "instant" => "Reviewed online".to_owned(),
                _ => format!(
                    "In the review queue; target decision {}",
                    cal::date(due).long()
                ),
            },
        ));
        match mode {
            "instant" => self.decide(id, tick, fx),
            "queue" => fx.push(ServiceEffect::Schedule {
                delay_us: due - tick,
                token: format!("review:{id}:{}", c.revision),
                data: json!({}),
            }),
            _ => {}
        }
    }
    /// What a reviewer would say: each requirement the submission does not meet.
    pub fn findings(&self, c: &Case) -> Vec<(String, String)> {
        let Ok(p) = self.program(&c.program) else {
            return vec![];
        };
        let computed = Self::compute(p, &c.answers);
        let mut values = self.values(c);
        let mut out = vec![];
        for (i, v) in p.review.verify.iter().enumerate() {
            if c.checks.get(&i.to_string()).map(String::as_str) != Some("matched") {
                out.push((outcome(&v.outcome), util::fill(&v.reason, &values)));
            }
        }
        for rule in &p.review.rules {
            let raw = if !rule.attachment.is_empty() {
                c.attachments
                    .get(&rule.attachment)
                    .and_then(|t| util::sheet(t).get(&rule.key.to_ascii_lowercase()).cloned())
            } else if let Some(cents) = computed.get(&rule.field) {
                Some(util::dollars(*cents))
            } else {
                c.answers.get(&rule.field).cloned()
            }
            .unwrap_or_default();
            let mut limit = String::new();
            let fails = if raw.trim().is_empty() {
                true
            } else if rule.available {
                p.issue
                    .as_ref()
                    .is_some_and(|_| self.name_free(&raw).is_some_and(|r| r.case != c.id))
            } else if !rule.ssn_of.is_empty() {
                let who = c.answers.get(&rule.ssn_of).cloned().unwrap_or_default();
                !self.residents.values().any(|r| {
                    util::same(&r.name, &who) && util::digits(&r.ssn) == util::digits(&raw)
                })
            } else if !rule.lacks.is_empty() {
                let low = raw.to_ascii_lowercase().replace('.', "");
                rule.lacks
                    .iter()
                    .any(|l| low.contains(&l.to_ascii_lowercase().replace('.', "")))
            } else if !rule.has.is_empty() {
                let low = raw.to_ascii_lowercase();
                !rule
                    .has
                    .iter()
                    .any(|h| low.contains(&h.to_ascii_lowercase()))
            } else if !rule.max_of.is_empty() {
                let other = c
                    .answers
                    .get(&rule.max_of)
                    .and_then(|v| util::milli(&v.replace('$', "")))
                    .unwrap_or(0);
                limit = c.answers.get(&rule.max_of).cloned().unwrap_or_default();
                util::milli(&raw.replace('$', "")).is_none_or(|n| n > other)
            } else if !rule.one_of.is_empty() {
                !rule.one_of.iter().any(|o| util::same(o, &raw))
            } else if !rule.same_as.is_empty() {
                !util::same(
                    &raw,
                    c.answers
                        .get(&rule.same_as)
                        .map(String::as_str)
                        .unwrap_or(""),
                )
            } else if rule.min.is_some() || rule.max.is_some() || rule.max_by.is_some() {
                let to_milli = |x: f64| (x * 1000.0).round() as i64;
                let max = rule.max.map(to_milli).or_else(|| {
                    let by = rule.max_by.as_ref()?;
                    let key = c.answers.get(&by.field)?;
                    by.table
                        .iter()
                        .find(|(k, _)| util::same(k, key))
                        .map(|(_, v)| to_milli(*v))
                });
                match util::milli(&raw) {
                    None => true,
                    Some(n) => {
                        if let Some(m) = max {
                            limit = util::unmilli(m);
                        }
                        let min = rule.min.map(to_milli);
                        if let Some(m) = min.filter(|m| n < *m) {
                            limit = util::unmilli(m);
                        }
                        max.is_some_and(|m| n > m) || min.is_some_and(|m| n < m)
                    }
                }
            } else {
                false
            };
            if fails {
                values.insert(
                    "value".into(),
                    if raw.trim().is_empty() {
                        "not given".into()
                    } else {
                        raw.trim().into()
                    },
                );
                values.insert("limit".into(), limit);
                out.push((outcome(&rule.outcome), util::fill(&rule.reason, &values)));
            }
        }
        out
    }
    /// What a letter about a case can say.
    pub fn values(&self, c: &Case) -> BTreeMap<String, String> {
        let mut v: BTreeMap<String, String> = c.answers.clone();
        for (k, cents) in &c.computed {
            v.insert(k.clone(), money(*cents));
        }
        let applicant = self.accounts.get(&c.actor);
        v.insert("agency".into(), self.name.clone());
        v.insert("case".into(), c.id.clone());
        v.insert("confirmation".into(), c.confirmation.clone());
        v.insert(
            "applicant".into(),
            applicant.map(|a| a.name.clone()).unwrap_or_default(),
        );
        v.insert("period".into(), c.period.clone());
        v.insert("record".into(), c.record.clone());
        v.insert("number".into(), c.issued.clone());
        v.insert("amount".into(), money(c.paid_cents));
        v.insert("date".into(), cal::date(c.decided.max(c.submitted)).long());
        if let Some(r) = self.records.get(if c.issued.is_empty() {
            &c.record
        } else {
            &c.issued
        }) {
            v.insert("record_name".into(), r.name.clone());
            v.insert("record_status".into(), r.status.clone());
        }
        if let Ok(p) = self.program(&c.program) {
            v.insert("program".into(), p.title.clone());
        }
        v.insert(
            "reasons".into(),
            c.reasons
                .iter()
                .enumerate()
                .map(|(i, r)| format!("  {}. {r}", i + 1))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        v.insert(
            "response_due".into(),
            if c.response_due > 0 {
                cal::date(c.response_due).long()
            } else {
                String::new()
            },
        );
        v
    }
    /// Staff's decision, or the system's at the end of review: approve, ask for
    /// corrections or reject, with the reasons on the letter.
    pub fn decide(&mut self, id: &str, tick: u64, fx: &mut Fx) {
        let c = self.cases[id].clone();
        let findings = self.findings(&c);
        let rejects: Vec<String> = findings
            .iter()
            .filter(|(o, _)| o == "reject")
            .map(|(_, r)| r.clone())
            .collect();
        let fixes: Vec<String> = findings
            .iter()
            .filter(|(o, _)| o != "reject")
            .map(|(_, r)| r.clone())
            .collect();
        if !rejects.is_empty() {
            self.reject(id, rejects, "system", tick, fx);
        } else if !fixes.is_empty() {
            self.corrections(id, fixes, "system", tick, fx);
        } else {
            self.approve(id, "system", tick, fx);
        }
    }
    pub fn reject(&mut self, id: &str, reasons: Vec<String>, by: &str, tick: u64, fx: &mut Fx) {
        let c = self.cases.get_mut(id).expect("case exists");
        c.status = "rejected".into();
        c.decided = tick;
        c.reasons = reasons;
        c.history
            .push(event(tick, "rejected", by, c.reasons.join(" ")));
        self.letter_for(id, "rejected", tick, fx);
    }
    pub fn corrections(
        &mut self,
        id: &str,
        reasons: Vec<String>,
        by: &str,
        tick: u64,
        fx: &mut Fx,
    ) {
        let days = self
            .program(&self.cases[id].program)
            .map(|p| {
                if p.review.corrections_days == 0 {
                    30
                } else {
                    p.review.corrections_days
                }
            })
            .unwrap_or(30);
        let due = cal::date(tick + days * cal::DAY).end();
        let c = self.cases.get_mut(id).expect("case exists");
        c.status = "corrections_required".into();
        c.decided = tick;
        c.response_due = due;
        for r in &reasons {
            c.comments.push(event(tick, "correction", by, r.clone()));
        }
        c.reasons = reasons;
        c.history.push(event(
            tick,
            "corrections_required",
            by,
            format!("{} correction(s) requested", c.reasons.len()),
        ));
        fx.push(ServiceEffect::Schedule {
            delay_us: due - tick,
            token: format!("corrections:{id}:{}", c.revision),
            data: json!({}),
        });
        self.letter_for(id, "corrections", tick, fx);
    }
    /// The applicant answered the corrections: the same case goes back through the checks.
    pub fn resubmit(&mut self, actor: &str, id: &str, tick: u64, fx: &mut Fx) -> Outcome<()> {
        let c = self.case_of(actor, id)?.clone();
        if c.status != "corrections_required" {
            return Err("only a case waiting on your corrections can be resubmitted".into());
        }
        let p = self.program(&c.program)?.clone();
        if c.pages_done.len() < p.pages.len() {
            return Err("every page must be complete before you resubmit".into());
        }
        let computed = Self::compute(&p, &c.answers);
        let c = self.cases.get_mut(id).expect("case exists");
        c.revision += 1;
        c.computed = computed;
        c.reasons.clear();
        c.history.push(event(
            tick,
            "resubmitted",
            actor,
            format!("Revision {} submitted", c.revision),
        ));
        self.check(id, tick, fx);
        Ok(())
    }
    pub fn approve(&mut self, id: &str, by: &str, tick: u64, fx: &mut Fx) {
        let c = self.cases[id].clone();
        let Ok(p) = self.program(&c.program).cloned() else {
            return;
        };
        {
            let c = self.cases.get_mut(id).expect("case exists");
            c.status = "approved".into();
            c.decided = tick;
            c.reasons.clear();
            c.history.push(event(tick, "approved", by, "Approved"));
        }
        if let Some(issue) = &p.issue {
            let n = self.next(&format!("record:{}", issue.kind));
            let raw = issue.number.start + n - 1;
            let mut digits = format!("{raw:0width$}", width = issue.number.width);
            if issue.number.dash_after > 0 && issue.number.dash_after < digits.len() {
                digits.insert(issue.number.dash_after, '-');
            }
            let number = format!("{}{digits}", issue.number.prefix);
            let name = c
                .answers
                .get(&issue.name_field)
                .cloned()
                .unwrap_or_default();
            self.records.insert(
                number.clone(),
                Record {
                    number: number.clone(),
                    kind: issue.kind.clone(),
                    label: issue.label.clone(),
                    program: c.program.clone(),
                    name,
                    status: if issue.status.is_empty() {
                        "active".into()
                    } else {
                        issue.status.clone()
                    },
                    owner: c.actor.clone(),
                    team: vec![],
                    fields: c.answers.clone(),
                    issued: tick,
                    case: id.into(),
                    since: String::new(),
                    history: vec![event(tick, "issued", by, format!("Issued on case {id}"))],
                },
            );
            self.cases.get_mut(id).expect("case exists").issued = number.clone();
            for (i, _) in issue.obligations.iter().enumerate() {
                self.create_obligation(&number, &p, i, 1, tick, fx);
            }
            if issue.expires_days > 0 {
                fx.push(ServiceEffect::Schedule {
                    delay_us: issue.expires_days * cal::DAY,
                    token: format!("expire:{number}"),
                    data: json!({}),
                });
            }
            let values = self.values(&self.cases[id]);
            let spec = issue.letter.clone();
            if !spec.subject.is_empty() {
                self.mail(
                    &c.actor,
                    "approval",
                    &util::fill(&spec.subject, &values),
                    &util::fill(&spec.body, &values),
                    id,
                    &number,
                    tick,
                    fx,
                );
            }
        } else {
            if let Some(r) = self.records.get_mut(&c.record) {
                if !p.on_approve.record_status.is_empty() {
                    r.status = p.on_approve.record_status.clone();
                }
                for k in &p.on_approve.record_fields {
                    if let Some(v) = c.answers.get(k) {
                        r.fields.insert(k.clone(), v.clone());
                    }
                }
                r.history.push(event(
                    tick,
                    &r.status.clone(),
                    by,
                    format!("{} filed on case {id}", p.title),
                ));
            }
            if let Some(o) = self.obligations.get_mut(&c.obligation) {
                o.status = "filed".into();
                o.case = id.into();
                o.filed = tick;
            }
            self.follow(&c.obligation, tick, fx);
            self.letter_for(id, "approved", tick, fx);
        }
    }
    fn letter_for(&mut self, id: &str, which: &str, tick: u64, fx: &mut Fx) {
        let c = self.cases[id].clone();
        let Ok(p) = self.program(&c.program).cloned() else {
            return;
        };
        let spec = match p.letters.get(which) {
            Some(s) => s.clone(),
            None => match which {
                "corrections" => LetterSpec {
                    subject: "Corrections required: {{program}}, case {{case}}".into(),
                    body: "Dear {{applicant}},\n\nWe reviewed your {{program}} (case {{case}}) and it cannot be approved as submitted. Please correct the following and resubmit by {{response_due}}:\n\n{{reasons}}\n\nSign in to your account, open the case, make the changes and choose Resubmit. If we do not hear from you by that date, the case will be closed.".into(),
                },
                "rejected" => LetterSpec {
                    subject: "Notice of rejection: {{program}}, case {{case}}".into(),
                    body: "Dear {{applicant}},\n\nWe are unable to approve your {{program}} (case {{case}}) for the following reasons:\n\n{{reasons}}\n\nFees paid are not refundable. You may file a new application.".into(),
                },
                "withdrawn" => LetterSpec {
                    subject: "Case closed: {{program}}, case {{case}}".into(),
                    body: "Dear {{applicant}},\n\nWe asked for corrections to your {{program}} (case {{case}}) and did not receive them by {{response_due}}, so the case has been closed. You may file a new application.".into(),
                },
                _ => return,
            },
        };
        let values = self.values(&c);
        let record = if c.issued.is_empty() {
            c.record.clone()
        } else {
            c.issued.clone()
        };
        self.mail(
            &c.actor,
            which,
            &util::fill(&spec.subject, &values),
            &util::fill(&spec.body, &values),
            id,
            &record,
            tick,
            fx,
        );
    }

    // ------------------------------------------------------------------ obligations

    fn create_obligation(
        &mut self,
        record: &str,
        p: &Program,
        spec: usize,
        seq: u32,
        tick: u64,
        fx: &mut Fx,
    ) {
        let Some(r) = self.records.get(record) else {
            return;
        };
        let Some(o) = p.issue.as_ref().and_then(|i| i.obligations.get(spec)) else {
            return;
        };
        let issued = r.date();
        let k = seq - 1;
        let (start, end, label, due) = match o.every.as_str() {
            "year" => {
                let start = issued.add_months(12 * k);
                let anniversary = issued.add_months(12 * seq);
                let end = anniversary.month_end();
                (
                    start,
                    end,
                    format!("{} annual report", anniversary.year),
                    end.end(),
                )
            }
            "quarter" => {
                let first = Date {
                    day: 1,
                    month: (issued.month - 1) / 3 * 3 + 1,
                    ..issued
                }
                .add_months(3 * k);
                let end = first.add_months(2).month_end();
                let q = (first.month - 1) / 3 + 1;
                let due_month = first.add_months(3);
                let due = Date {
                    day: o
                        .due_day
                        .clamp(1, cal::month_length(due_month.year, due_month.month)),
                    ..due_month
                };
                (first, end, format!("Q{q} {}", first.year), due.end())
            }
            _ => {
                let first = Date { day: 1, ..issued }.add_months(k);
                let end = first.month_end();
                let due_month = first.add_months(1);
                let due = Date {
                    day: o
                        .due_day
                        .clamp(1, cal::month_length(due_month.year, due_month.month)),
                    ..due_month
                };
                (
                    first,
                    end,
                    format!("{} {}", first.month_name(), first.year),
                    due.end(),
                )
            }
        };
        let n = self.next("obligation");
        let id = format!("OB-{n:06}");
        self.obligations.insert(
            id.clone(),
            Obligation {
                id: id.clone(),
                record: record.into(),
                program: o.program.clone(),
                spec,
                seq,
                label,
                start: start.iso(),
                end: end.iso(),
                due,
                status: "open".into(),
                ..Obligation::default()
            },
        );
        let at = due + o.grace_days * cal::DAY;
        fx.push(ServiceEffect::Schedule {
            delay_us: at.saturating_sub(tick).max(1),
            token: format!("due:{id}"),
            data: json!({}),
        });
    }
    /// The next period's obligation, once this one is filed or falls due, whichever is first.
    fn follow(&mut self, obligation: &str, tick: u64, fx: &mut Fx) {
        let Some(o) = self.obligations.get(obligation).cloned() else {
            return;
        };
        if o.next_created {
            return;
        }
        let Some(r) = self.records.get(&o.record).cloned() else {
            return;
        };
        if matches!(r.status.as_str(), "dissolved" | "revoked" | "closed")
            || r.status.starts_with("administratively")
        {
            return;
        }
        let Ok(p) = self.program(&r.program).cloned() else {
            return;
        };
        self.obligations
            .get_mut(obligation)
            .expect("exists")
            .next_created = true;
        self.create_obligation(&o.record, &p, o.spec, o.seq + 1, tick, fx);
    }
    /// The clock reached something the office set a timer for.
    pub fn on_timer(&mut self, token: &str, tick: u64, fx: &mut Fx) {
        let (kind, rest) = token.split_once(':').unwrap_or((token, ""));
        match kind {
            "review" => {
                let (id, rev) = rest.rsplit_once(':').unwrap_or((rest, ""));
                if self
                    .cases
                    .get(id)
                    .is_some_and(|c| c.status == "in_review" && c.revision.to_string() == rev)
                {
                    self.decide(id, tick, fx);
                }
            }
            "corrections" => {
                let (id, rev) = rest.rsplit_once(':').unwrap_or((rest, ""));
                if self.cases.get(id).is_some_and(|c| {
                    c.status == "corrections_required" && c.revision.to_string() == rev
                }) {
                    let c = self.cases.get_mut(id).expect("case exists");
                    c.status = "withdrawn".into();
                    c.decided = tick;
                    c.history.push(event(
                        tick,
                        "withdrawn",
                        "system",
                        "Closed: no response to the corrections",
                    ));
                    self.letter_for(id, "withdrawn", tick, fx);
                }
            }
            "due" => self.overdue(rest, tick, fx),
            "lapse" => self.lapse(rest, tick, fx),
            "expire" => {
                let Some(r) = self.records.get(rest).cloned() else {
                    return;
                };
                let Some(issue) = self.program(&r.program).ok().and_then(|p| p.issue.clone())
                else {
                    return;
                };
                let live = if issue.status.is_empty() {
                    "active"
                } else {
                    issue.status.as_str()
                };
                if r.status == live {
                    let rec = self.records.get_mut(rest).expect("exists");
                    rec.status = "expired".into();
                    rec.history.push(event(
                        tick,
                        "expired",
                        "system",
                        "Expired without a final inspection",
                    ));
                    let body = format!(
                        "Dear {},\n\n{} {} for {} expired on {} because it did not receive a passing final inspection within {} days of issue. Work under it must stop; apply for a new permit to continue.",
                        self.accounts.get(&r.owner).map(|a| a.name.clone()).unwrap_or_default(),
                        r.label, r.number, r.name, cal::date(tick).long(), issue.expires_days
                    );
                    self.mail(
                        &r.owner,
                        "expiration",
                        &format!("{} {} has expired", r.label, r.number),
                        &body,
                        &r.case,
                        rest,
                        tick,
                        fx,
                    );
                }
            }
            "inspection" => {
                let Some(i) = self.inspections.get(rest).cloned() else {
                    return;
                };
                if i.status != "scheduled" {
                    return;
                }
                let result = self
                    .records
                    .get(&i.record)
                    .and_then(|r| self.program(&r.program).ok())
                    .and_then(|p| p.issue.as_ref())
                    .and_then(|is| is.inspections.iter().find(|s| s.kind == i.kind))
                    .map(|s| s.result.clone())
                    .unwrap_or_default();
                if !result.is_empty() {
                    let _ = self.record_inspection(
                        rest,
                        &result,
                        "Inspector",
                        "Work matches the approved plans.",
                        tick,
                        fx,
                    );
                }
            }
            _ => {}
        }
    }
    /// Obligations past due that no timer has marked: ones a world seeded onto the office
    /// (no timer was ever set for them). Every request and timer runs this first, so a
    /// seeded filing falls overdue the first time anyone touches the office after its date.
    /// Returns whether anything changed.
    pub fn sweep(&mut self, tick: u64, fx: &mut Fx) -> bool {
        let late: Vec<String> = self
            .obligations
            .values()
            .filter(|o| o.status == "open")
            .filter(|o| {
                let grace = self
                    .records
                    .get(&o.record)
                    .and_then(|r| self.programs.get(&r.program))
                    .and_then(|p| p.issue.as_ref())
                    .and_then(|i| i.obligations.get(o.spec))
                    .map_or(0, |s| s.grace_days);
                o.due + grace * cal::DAY < tick
            })
            .map(|o| o.id.clone())
            .collect();
        for id in &late {
            self.overdue(id, tick, fx);
        }
        !late.is_empty()
    }
    fn overdue(&mut self, id: &str, tick: u64, fx: &mut Fx) {
        let Some(o) = self.obligations.get(id).cloned() else {
            return;
        };
        self.follow(id, tick, fx);
        if o.status != "open" {
            return;
        }
        let Some(r) = self.records.get(&o.record).cloned() else {
            return;
        };
        let Ok(p) = self.program(&r.program).cloned() else {
            return;
        };
        let Some(spec) = p
            .issue
            .as_ref()
            .and_then(|i| i.obligations.get(o.spec))
            .cloned()
        else {
            return;
        };
        self.obligations.get_mut(id).expect("exists").status = "overdue".into();
        if !spec.overdue_status.is_empty() {
            let rec = self.records.get_mut(&o.record).expect("exists");
            rec.status = spec.overdue_status.clone();
            rec.history.push(event(
                tick,
                &spec.overdue_status,
                "system",
                format!("{} not filed by {}", o.label, cal::date(o.due).long()),
            ));
        }
        let values = self.obligation_values(&o, &r);
        if !spec.notice.subject.is_empty() {
            self.mail(
                &r.owner,
                "notice",
                &util::fill(&spec.notice.subject, &values),
                &util::fill(&spec.notice.body, &values),
                "",
                &o.record,
                tick,
                fx,
            );
        }
        if spec.lapse_days > 0 {
            let at = o.due + spec.lapse_days * cal::DAY;
            fx.push(ServiceEffect::Schedule {
                delay_us: at.saturating_sub(tick).max(1),
                token: format!("lapse:{id}"),
                data: json!({}),
            });
        }
    }
    fn lapse(&mut self, id: &str, tick: u64, fx: &mut Fx) {
        let Some(o) = self.obligations.get(id).cloned() else {
            return;
        };
        if o.status == "filed" {
            return;
        }
        let Some(r) = self.records.get(&o.record).cloned() else {
            return;
        };
        let Ok(p) = self.program(&r.program).cloned() else {
            return;
        };
        let Some(spec) = p
            .issue
            .as_ref()
            .and_then(|i| i.obligations.get(o.spec))
            .cloned()
        else {
            return;
        };
        let rec = self.records.get_mut(&o.record).expect("exists");
        rec.status = spec.lapse_status.clone();
        rec.history.push(event(
            tick,
            &spec.lapse_status,
            "system",
            format!("{} still not filed", o.label),
        ));
        let values = self.obligation_values(&o, &r);
        if !spec.lapse_letter.subject.is_empty() {
            self.mail(
                &r.owner,
                "notice",
                &util::fill(&spec.lapse_letter.subject, &values),
                &util::fill(&spec.lapse_letter.body, &values),
                "",
                &o.record,
                tick,
                fx,
            );
        }
    }
    fn obligation_values(&self, o: &Obligation, r: &Record) -> BTreeMap<String, String> {
        let program = self
            .program(&o.program)
            .map(|p| p.title.clone())
            .unwrap_or_default();
        BTreeMap::from([
            ("agency".to_owned(), self.name.clone()),
            (
                "owner".to_owned(),
                self.accounts
                    .get(&r.owner)
                    .map(|a| a.name.clone())
                    .unwrap_or_default(),
            ),
            ("record".to_owned(), r.number.clone()),
            ("record_name".to_owned(), r.name.clone()),
            ("label".to_owned(), r.label.clone()),
            ("period".to_owned(), o.label.clone()),
            ("due".to_owned(), cal::date(o.due).long()),
            ("program".to_owned(), program),
            ("lapse_date".to_owned(), String::new()),
        ])
    }

    // ------------------------------------------------------------------ records

    pub fn add_team(&mut self, actor: &str, number: &str, member: &str, tick: u64) -> Outcome<()> {
        let r = self
            .records
            .get_mut(number)
            .ok_or_else(|| format!("there is no record {number}"))?;
        if r.owner != actor {
            return Err("only the owner of the record can authorise someone".into());
        }
        let member = member.trim().to_ascii_lowercase();
        if member.is_empty() || member.contains(char::is_whitespace) {
            return Err("enter the user ID of the person to authorise".into());
        }
        if member == r.owner || r.team.contains(&member) {
            return Err(format!("{member} can already act on {number}"));
        }
        r.team.push(member.clone());
        r.history.push(event(
            tick,
            &r.status.clone(),
            actor,
            format!("Authorised {member}"),
        ));
        Ok(())
    }
    /// Slots for an inspection: business days from `lead_days` out, with room left.
    pub fn slots(&self, number: &str, kind: &str, tick: u64) -> Vec<Date> {
        let Some(spec) = self.inspection_spec(number, kind) else {
            return vec![];
        };
        let mut out = vec![];
        let mut d = cal::date(cal::add_business_days(tick, spec.lead_days.max(1), 9));
        let mut offered = 0;
        while offered < spec.window_days.max(1) {
            if d.business() {
                offered += 1;
                let taken = self
                    .inspections
                    .values()
                    .filter(|i| i.date == d.iso() && i.status == "scheduled")
                    .count() as u64;
                if taken < spec.per_day.max(1) {
                    out.push(d);
                }
            }
            d = Date::from_index(d.index() + 1);
        }
        out
    }
    fn inspection_spec(&self, number: &str, kind: &str) -> Option<InspectionSpec> {
        let r = self.records.get(number)?;
        let p = self.program(&r.program).ok()?;
        p.issue
            .as_ref()?
            .inspections
            .iter()
            .find(|s| util::same(&s.kind, kind))
            .cloned()
    }
    pub fn schedule_inspection(
        &mut self,
        actor: &str,
        number: &str,
        kind: &str,
        date: &str,
        tick: u64,
        fx: &mut Fx,
    ) -> Outcome<String> {
        let r = self
            .records
            .get(number)
            .ok_or_else(|| format!("there is no permit {number}"))?
            .clone();
        if !self.may_act(actor, &r) {
            return Err(format!("your account is not authorised for {number}"));
        }
        let spec = self
            .inspection_spec(number, kind)
            .ok_or_else(|| format!("{number} has no inspection called {kind}"))?;
        let live = self
            .program(&r.program)
            .ok()
            .and_then(|p| p.issue.as_ref())
            .map(|i| {
                if i.status.is_empty() {
                    "active".to_owned()
                } else {
                    i.status.clone()
                }
            });
        if Some(r.status.clone()) != live {
            return Err(format!(
                "{number} is {}; inspections can only be scheduled on an issued permit",
                r.status
            ));
        }
        if self.inspections.values().any(|i| {
            i.record == number
                && util::same(&i.kind, kind)
                && matches!(i.status.as_str(), "scheduled" | "passed")
        }) {
            return Err(format!(
                "a {} is already scheduled or passed for {number}",
                spec.kind
            ));
        }
        let day = cal::parse_date(date).ok_or("choose a date, MM/DD/YYYY")?;
        if !self.slots(number, kind, tick).contains(&day) {
            return Err(format!(
                "{} is not an open inspection date; choose one of the dates listed",
                day.us()
            ));
        }
        let n = self.next("inspection");
        let id = format!("INSP-{n:06}");
        let at = day.at(10);
        self.inspections.insert(
            id.clone(),
            Inspection {
                id: id.clone(),
                record: number.into(),
                kind: spec.kind.clone(),
                date: day.iso(),
                at,
                status: "scheduled".into(),
                requested: tick,
                by: actor.into(),
                ..Inspection::default()
            },
        );
        fx.push(ServiceEffect::Schedule {
            delay_us: at.saturating_sub(tick).max(1),
            token: format!("inspection:{id}"),
            data: json!({}),
        });
        Ok(id)
    }
    pub fn record_inspection(
        &mut self,
        id: &str,
        result: &str,
        by: &str,
        note: &str,
        tick: u64,
        fx: &mut Fx,
    ) -> Outcome<()> {
        let i = self
            .inspections
            .get(id)
            .ok_or_else(|| format!("there is no inspection {id}"))?
            .clone();
        if i.status != "scheduled" {
            return Err(format!("{id} already has a result"));
        }
        let passed = match result {
            "pass" | "passed" => true,
            "fail" | "failed" => false,
            _ => return Err("the result is pass or fail".into()),
        };
        let spec = self.inspection_spec(&i.record, &i.kind);
        let ins = self.inspections.get_mut(id).expect("exists");
        ins.status = if passed { "passed" } else { "failed" }.into();
        ins.result = note.into();
        let r = self
            .records
            .get_mut(&i.record)
            .ok_or("the permit is gone")?;
        if passed {
            if let Some(s) = spec.filter(|s| !s.final_status.is_empty()) {
                r.status = s.final_status;
            }
        }
        r.history.push(event(
            tick,
            &r.status.clone(),
            by,
            format!("{} {}", i.kind, if passed { "passed" } else { "failed" }),
        ));
        let r = r.clone();
        let body = format!(
            "Dear {},\n\nThe {} for {} {} ({}) on {} {}.\n\nInspector's note: {}{}",
            self.accounts
                .get(&r.owner)
                .map(|a| a.name.clone())
                .unwrap_or_default(),
            i.kind,
            r.label,
            r.number,
            r.name,
            cal::date(i.at).long(),
            if passed { "passed" } else { "failed" },
            note,
            if passed {
                ""
            } else {
                "\n\nCorrect the work and schedule a reinspection."
            }
        );
        self.mail(
            &r.owner,
            "inspection",
            &format!(
                "Inspection result for {}: {}",
                r.number,
                if passed { "passed" } else { "failed" }
            ),
            &body,
            &r.case,
            &r.number,
            tick,
            fx,
        );
        Ok(())
    }

    // ------------------------------------------------------------------ letters

    #[allow(clippy::too_many_arguments)]
    pub fn mail(
        &mut self,
        to: &str,
        kind: &str,
        subject: &str,
        body: &str,
        case: &str,
        record: &str,
        tick: u64,
        fx: &mut Fx,
    ) {
        let n = self.next("letter");
        let id = format!("L-{n:06}");
        let (name, address) = self
            .accounts
            .get(to)
            .map(|a| (a.name.clone(), format!("{} {}", a.address, a.zip)))
            .or_else(|| {
                self.residents
                    .get(to)
                    .map(|r| (r.name.clone(), format!("{} {}", r.address, r.zip)))
            })
            .unwrap_or_default();
        let delivered = self.mail_due(tick);
        let posted = !self.post.is_empty();
        let letter = Letter {
            id: id.clone(),
            to: to.into(),
            name,
            address,
            kind: kind.into(),
            subject: subject.into(),
            body: body.into(),
            case: case.into(),
            record: record.into(),
            mailed: tick,
            delivered,
            post: if posted {
                "posted".into()
            } else {
                String::new()
            },
        };
        if posted {
            if let Ok(request) = HttpRequest::json(
                "POST",
                &self.post,
                &json!({
                    "id": id,
                    "to": letter.to,
                    "name": letter.name,
                    "address": letter.address,
                    "from": self.name,
                    "return_address": self.address,
                    "subject": letter.subject,
                    "body": letter.body,
                    "reference": if case.is_empty() { record } else { case },
                    "delivered": delivered,
                }),
            ) {
                fx.push(ServiceEffect::Http {
                    request,
                    reply_token: format!("post:{id}"),
                });
            }
        }
        self.letters.insert(id, letter);
    }
}

fn outcome(o: &str) -> String {
    if o == "reject" {
        "reject".into()
    } else {
        "corrections".into()
    }
}
