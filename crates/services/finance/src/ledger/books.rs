//! The general ledger: the chart of accounts, posting (every entry balances, nothing posts
//! into a closed month), balances as of a day, and the reports read from them.
use super::{Company, JournalEntry, LedgerAccount, Line};
use cw_finance_rails::time;
use std::collections::BTreeMap;

/// The chart a new company starts with. Codes are what forms and the bank feed name.
pub fn chart() -> BTreeMap<String, LedgerAccount> {
    let rows: &[(&str, &str, &str, &str)] = &[
        ("1000", "Operating checking", "asset", "bank"),
        ("1100", "Accounts receivable", "asset", "ar"),
        ("1210", "ACH receipts in transit", "asset", "clearing"),
        ("1300", "Stripe balance", "asset", "clearing"),
        ("1500", "Equipment", "asset", ""),
        ("1510", "Accumulated depreciation", "asset", ""),
        ("1600", "Prepaid expenses", "asset", ""),
        ("2000", "Accounts payable", "liability", "ap"),
        ("2100", "Sales tax payable", "liability", "sales_tax"),
        (
            "2210",
            "Federal income tax withheld",
            "liability",
            "payroll",
        ),
        (
            "2220",
            "Social Security and Medicare payable",
            "liability",
            "payroll",
        ),
        ("2230", "State income tax withheld", "liability", "payroll"),
        ("2240", "Unemployment tax payable", "liability", "payroll"),
        ("2300", "Accrued expenses", "liability", ""),
        ("3000", "Owner's equity", "equity", ""),
        ("3900", "Retained earnings", "equity", ""),
        ("4000", "Sales", "income", ""),
        ("4100", "Service revenue", "income", ""),
        ("4900", "Returned item fees", "income", ""),
        ("5000", "Cost of goods sold", "expense", ""),
        ("6000", "Wages", "expense", ""),
        ("6010", "Employer payroll taxes", "expense", ""),
        ("6100", "Rent", "expense", ""),
        ("6200", "Software and subscriptions", "expense", ""),
        ("6300", "Bank fees", "expense", ""),
        ("6400", "Depreciation", "expense", ""),
        ("6500", "Merchant fees", "expense", ""),
        ("6600", "Utilities", "expense", ""),
        ("6700", "Contract manufacturing", "expense", ""),
        ("6900", "Other expenses", "expense", ""),
        ("7000", "Interest income", "income", ""),
    ];
    rows.iter()
        .map(|(code, name, kind, role)| {
            (
                (*code).to_owned(),
                LedgerAccount {
                    code: (*code).to_owned(),
                    name: (*name).to_owned(),
                    kind: (*kind).to_owned(),
                    role: (*role).to_owned(),
                    ..Default::default()
                },
            )
        })
        .collect()
}

/// Every account's balance, debit-positive, as of a day.
pub struct Balances(pub BTreeMap<String, i64>);
impl Balances {
    pub fn get(&self, code: &str) -> i64 {
        self.0.get(code).copied().unwrap_or(0)
    }
}

impl Company {
    /// Seeded books must already balance, entry by entry.
    pub(crate) fn check(&self) -> Result<(), String> {
        for je in self.journal.values() {
            let (d, c) = je.totals();
            if d != c {
                return Err(format!(
                    "{} does not balance: {d} debits, {c} credits",
                    je.id
                ));
            }
            for l in &je.lines {
                if !self.accounts.contains_key(&l.account) {
                    return Err(format!("{} posts to unknown account {}", je.id, l.account));
                }
            }
        }
        Ok(())
    }
    pub fn account_named(&self, code: &str) -> String {
        self.accounts
            .get(code)
            .map(|a| format!("{code} {}", a.name))
            .unwrap_or_else(|| code.to_owned())
    }
    pub fn role_account(&self, role: &str) -> String {
        self.accounts
            .values()
            .find(|a| a.role == role)
            .map(|a| a.code.clone())
            .unwrap_or_default()
    }
    /// Post a balanced entry; refused if it does not balance, names an unknown account,
    /// or is dated in a closed month.
    pub(crate) fn post(
        &mut self,
        date: &str,
        memo: &str,
        lines: Vec<Line>,
        source: &str,
        actor: &str,
        tick: u64,
    ) -> Result<String, String> {
        let day = time::parse_date(date).ok_or_else(|| format!("{date:?} is not a date"))?;
        if !self.closed_through.is_empty() && date <= self.closed_through.as_str() {
            return Err(format!(
                "the books are closed through {}; date the entry after it",
                self.closed_through
            ));
        }
        let lines: Vec<Line> = lines
            .into_iter()
            .filter(|l| l.debit_cents != 0 || l.credit_cents != 0)
            .collect();
        if lines.len() < 2 {
            return Err("an entry needs at least two lines".into());
        }
        for l in &lines {
            if !self.accounts.contains_key(&l.account) {
                return Err(format!("there is no account {}", l.account));
            }
            if l.debit_cents < 0 || l.credit_cents < 0 {
                return Err("amounts are positive; use the other column".into());
            }
        }
        let je = JournalEntry {
            id: format!("JE-{:04}", self.take("je")),
            date: time::date(day),
            memo: memo.trim().to_owned(),
            lines,
            source: source.to_owned(),
            created_by: actor.to_owned(),
            created: tick,
            ..Default::default()
        };
        let (d, c) = je.totals();
        if d != c {
            self.next.entry("je".into()).and_modify(|n| *n -= 1);
            return Err(format!(
                "debits {} and credits {} must be equal",
                cw_finance_rails::money(d),
                cw_finance_rails::money(c)
            ));
        }
        let id = je.id.clone();
        self.journal.insert(id.clone(), je);
        Ok(id)
    }
    /// The mirror image of an entry, dated `date`.
    pub(crate) fn reverse(
        &mut self,
        je: &str,
        date: &str,
        memo: &str,
        actor: &str,
        tick: u64,
    ) -> Result<String, String> {
        let original = self.journal.get(je).cloned().ok_or("no such entry")?;
        let lines = original
            .lines
            .iter()
            .map(|l| Line {
                account: l.account.clone(),
                debit_cents: l.credit_cents,
                credit_cents: l.debit_cents,
                memo: l.memo.clone(),
                ..Default::default()
            })
            .collect();
        let id = self.post(date, memo, lines, &format!("reversal:{je}"), actor, tick)?;
        self.journal.get_mut(je).unwrap().reversed_by = id.clone();
        self.journal.get_mut(&id).unwrap().reverses = je.to_owned();
        Ok(id)
    }
    pub fn balances(&self, through: &str) -> Balances {
        let mut out: BTreeMap<String, i64> = BTreeMap::new();
        for je in self.journal.values().filter(|j| j.date.as_str() <= through) {
            for l in &je.lines {
                *out.entry(l.account.clone()).or_default() += l.debit_cents - l.credit_cents;
            }
        }
        Balances(out)
    }
    /// Income less expenses for entries dated within `[from, to]`.
    pub fn net_income(&self, from: &str, to: &str) -> i64 {
        let mut net = 0;
        for je in self
            .journal
            .values()
            .filter(|j| j.date.as_str() >= from && j.date.as_str() <= to)
        {
            for l in &je.lines {
                match self.accounts.get(&l.account).map(|a| a.kind.as_str()) {
                    Some("income") | Some("expense") => net += l.credit_cents - l.debit_cents,
                    _ => {}
                }
            }
        }
        net
    }
    /// Lines on a bank account, oldest first, with their entry.
    pub fn bank_lines(&self, account: &str) -> Vec<(&JournalEntry, usize, &Line)> {
        let mut out = vec![];
        for je in self.journal.values() {
            for (i, l) in je.lines.iter().enumerate() {
                if l.account == account {
                    out.push((je, i, l));
                }
            }
        }
        out.sort_by(|a, b| {
            (a.0.date.as_str(), a.0.id.as_str()).cmp(&(b.0.date.as_str(), b.0.id.as_str()))
        });
        out
    }
    /// Trial balance as CSV: code, name, debit, credit.
    pub fn trial_balance_csv(&self, through: &str) -> String {
        let b = self.balances(through);
        let mut out = String::from("Account,Name,Debit,Credit\n");
        for (code, a) in &self.accounts {
            let v = b.get(code);
            if v == 0 {
                continue;
            }
            let (d, c) = if v > 0 { (v, 0) } else { (0, -v) };
            out.push_str(&format!(
                "{code},\"{}\",{}.{:02},{}.{:02}\n",
                a.name,
                d / 100,
                d % 100,
                c / 100,
                c % 100
            ));
        }
        out
    }
}
impl JournalEntry {
    pub fn totals(&self) -> (i64, i64) {
        self.lines
            .iter()
            .fold((0, 0), |(d, c), l| (d + l.debit_cents, c + l.credit_cents))
    }
}

/// A debit line.
pub(crate) fn dr(account: &str, cents: i64, memo: &str) -> Line {
    Line {
        account: account.to_owned(),
        debit_cents: cents,
        memo: memo.to_owned(),
        ..Default::default()
    }
}
/// A credit line.
pub(crate) fn cr(account: &str, cents: i64, memo: &str) -> Line {
    Line {
        account: account.to_owned(),
        credit_cents: cents,
        memo: memo.to_owned(),
        ..Default::default()
    }
}
