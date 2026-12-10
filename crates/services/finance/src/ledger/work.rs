//! Everything the books do when someone presses a button, and what they do when the bank,
//! the mail service or a timer answers.
use super::books::{cr, dr};
use super::{
    today, Bill, BillLine, BillPayment, Company, FeedLine, Invoice, InvoiceLine, LedgerState,
    PayStub, PayrollRun, ReceivedPayment, Reconciliation, TaxReturn,
};
use cw_finance_rails::{self as rails, money, time};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::{ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_business::kit;
use cw_service_common as web;
use serde_json::{json, Value};

type Outcome = std::result::Result<(Value, String), String>;

fn post_json(url: String, body: &Value) -> HttpRequest {
    let mut r = HttpRequest::get(url);
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(body).unwrap_or_default();
    r
}
fn amount(text: &str) -> std::result::Result<i64, String> {
    rails::parse_money(text)
}
fn due_after(date: &str, terms: &str) -> String {
    let day = time::parse_date(date).unwrap_or(0);
    let days = match terms {
        "net15" => 15,
        "net30" => 30,
        "net45" => 45,
        "net60" => 60,
        _ => 0,
    };
    time::date(day + days)
}

/// Annual federal income tax on `taxable` cents, from the bracket table for the status.
pub fn federal_annual(taxable: i64, married: bool) -> i64 {
    let single = [
        1_192_500, 4_847_500, 10_335_000, 19_730_000, 25_052_500, 62_635_000,
    ];
    let joint = [
        2_385_000, 9_695_000, 20_670_000, 39_460_000, 50_105_000, 75_160_000,
    ];
    let tops = if married { joint } else { single };
    let rates = [1000, 1200, 2200, 2400, 3200, 3500, 3700];
    let (mut tax, mut floor) = (0, 0);
    for (i, rate) in rates.iter().enumerate() {
        let top = tops.get(i).copied().unwrap_or(i64::MAX);
        if taxable > floor {
            tax += rails::bps(taxable.min(top) - floor, *rate);
        }
        floor = top;
    }
    tax
}
/// State income tax withholding rates, in basis points of gross.
pub fn state_bps(state: &str) -> i64 {
    match state {
        "AN" => 450,
        "CA" => 600,
        "OR" => 800,
        "NY" => 550,
        _ => 0,
    }
}
pub const SS_BPS: i64 = 620;
pub const MEDICARE_BPS: i64 = 145;
pub const SS_WAGE_BASE: i64 = 17_610_000;
pub const FUTA_BPS: i64 = 60;
pub const FUTA_BASE: i64 = 700_000;
pub const SUTA_BPS: i64 = 270;
pub const SUTA_BASE: i64 = 900_000;

/// Gross to net for one pay period, by the tables above.
pub fn pay_stub(e: &super::Employee, hours_hundredths: i64, periods: i64) -> PayStub {
    let gross = if e.pay_type == "hourly" {
        (e.hourly_rate_cents * hours_hundredths + 50) / 100
    } else {
        (e.annual_salary_cents + periods / 2) / periods
    };
    let married = e.filing_status == "married";
    let deduction = if married { 3_000_000 } else { 1_500_000 };
    let annual = (gross * periods - deduction).max(0);
    let federal = (federal_annual(annual, married) + periods / 2) / periods;
    let ss_room = (SS_WAGE_BASE - e.ytd_gross_cents).clamp(0, gross);
    let ss = rails::bps(ss_room, SS_BPS);
    let medicare = rails::bps(gross, MEDICARE_BPS);
    let state = rails::bps(gross, state_bps(&e.state));
    let futa = rails::bps((FUTA_BASE - e.ytd_gross_cents).clamp(0, gross), FUTA_BPS);
    let suta = rails::bps((SUTA_BASE - e.ytd_gross_cents).clamp(0, gross), SUTA_BPS);
    PayStub {
        employee: e.id.clone(),
        name: e.name.clone(),
        hours: hours_hundredths,
        gross_cents: gross,
        federal_cents: federal,
        social_security_cents: ss,
        medicare_cents: medicare,
        state_cents: state,
        net_cents: gross - federal - ss - medicare - state,
        employer_social_security_cents: ss,
        employer_medicare_cents: medicare,
        futa_cents: futa,
        suta_cents: suta,
        ytd_gross_cents: e.ytd_gross_cents + gross,
        trace: String::new(),
    }
}

impl Company {
    fn bank(&self, code: &str) -> std::result::Result<super::LedgerAccount, String> {
        let code = if code.is_empty() { "1000" } else { code };
        self.accounts
            .get(code)
            .filter(|a| a.role == "bank")
            .cloned()
            .ok_or_else(|| format!("{code} is not a bank account"))
    }
    /// An ACH file to the company's bank, sent through its API as `actor`.
    fn ach_file(
        &self,
        bank: &super::LedgerAccount,
        description: &str,
        entries: Vec<Value>,
        token: String,
    ) -> std::result::Result<ServiceEffect, String> {
        if bank.bank_host.is_empty() {
            return Err(format!("{} is not connected to a bank", bank.code));
        }
        let body =
            json!({"account": bank.bank_account, "description": description, "entries": entries});
        Ok(ServiceEffect::Http {
            request: post_json(format!("http://{}/api/ach/batch", bank.bank_host), &body),
            reply_token: token,
        })
    }
    fn mail(&self, to: &str, subject: &str, body: &str) -> Option<ServiceEffect> {
        if self.mail_host.is_empty() || to.is_empty() {
            return None;
        }
        Some(ServiceEffect::Http {
            request: post_json(
                format!("http://{}/api/messages", self.mail_host),
                &json!({"to": [to], "subject": subject, "body": body}),
            ),
            reply_token: "mail".into(),
        })
    }
    fn remittance(&self) -> String {
        match self.accounts.get("1000") {
            Some(a) if !a.account_number.is_empty() => format!(
                "Pay by ACH or wire to {}, routing {}, account {}, with the invoice number in the memo.",
                self.legal_name, a.routing_number, a.account_number
            ),
            _ => String::new(),
        }
    }
    fn invoice_mail(&self, inv: &Invoice, reminder: bool) -> Option<ServiceEffect> {
        let customer = self.customers.get(&inv.customer)?;
        let subject = if reminder {
            format!(
                "Reminder: invoice {} from {} is past due",
                inv.id, self.name
            )
        } else {
            format!("Invoice {} from {}", inv.id, self.name)
        };
        let mut body = format!(
            "Hi {}, {} {} for {} is due {}. Balance due: {}.",
            customer.name,
            if reminder {
                "a reminder that invoice"
            } else {
                "here is invoice"
            },
            inv.id,
            inv.lines
                .iter()
                .map(|l| l.description.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            inv.due,
            money(inv.balance_cents)
        );
        let remit = self.remittance();
        if !remit.is_empty() {
            body.push(' ');
            body.push_str(&remit);
        }
        body.push_str(&format!(" Thank you, {}", self.name));
        self.mail(&customer.email, &subject, &body)
    }

    pub(crate) fn create_invoice(
        &mut self,
        actor: &str,
        b: &Value,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let text = |k: &str| web::text(b, k).trim().to_owned();
        let customer = text("customer");
        let c = self
            .customers
            .get(&customer)
            .cloned()
            .ok_or_else(|| format!("there is no customer {customer:?}"))?;
        let date = if text("date").is_empty() {
            today(tick)
        } else {
            text("date")
        };
        time::parse_date(&date).ok_or("the invoice date is not a date")?;
        let terms = if text("terms").is_empty() {
            if c.terms.is_empty() {
                "net30".into()
            } else {
                c.terms.clone()
            }
        } else {
            text("terms")
        };
        if !matches!(
            terms.as_str(),
            "net15" | "net30" | "net45" | "net60" | "due_on_receipt"
        ) {
            return Err(format!("{terms} is not a payment term"));
        }
        let mut lines = vec![];
        for i in 1..=5 {
            let desc = text(&format!("l{i}_desc"));
            if desc.is_empty() {
                continue;
            }
            let qty: i64 = match text(&format!("l{i}_qty")).as_str() {
                "" => 1,
                q => q
                    .parse()
                    .map_err(|_| format!("line {i}: the quantity must be a whole number"))?,
            };
            let rate = amount(&text(&format!("l{i}_rate")))?;
            if qty <= 0 || rate <= 0 {
                return Err(format!("line {i} needs a quantity and a rate"));
            }
            let account = match text(&format!("l{i}_account")).as_str() {
                "" => "4000".to_owned(),
                a => a.to_owned(),
            };
            if !self
                .accounts
                .get(&account)
                .is_some_and(|a| a.kind == "income")
            {
                return Err(format!("line {i}: {account} is not an income account"));
            }
            lines.push(InvoiceLine {
                description: desc,
                quantity: qty,
                rate_cents: rate,
                amount_cents: qty * rate,
                taxable: matches!(
                    text(&format!("l{i}_taxable")).to_ascii_lowercase().as_str(),
                    "yes" | "y" | "true" | "on" | "1"
                ),
                account,
            });
        }
        if lines.is_empty() {
            return Err("an invoice needs at least one line".into());
        }
        let subtotal: i64 = lines.iter().map(|l| l.amount_cents).sum();
        let taxable: i64 = lines
            .iter()
            .filter(|l| l.taxable)
            .map(|l| l.amount_cents)
            .sum();
        let tax = rails::bps(taxable, self.sales_tax.rate_bps);
        let id = format!("INV-{}", self.take("invoice"));
        let mut je_lines = vec![dr("1100", subtotal + tax, &id)];
        for l in &lines {
            je_lines.push(cr(&l.account, l.amount_cents, &l.description));
        }
        if tax > 0 {
            je_lines.push(cr("2100", tax, &format!("Sales tax {id}")));
        }
        let je = self.post(
            &date,
            &format!("Invoice {id} to {}", c.name),
            je_lines,
            &format!("invoice:{id}"),
            actor,
            tick,
        )?;
        let inv = Invoice {
            id: id.clone(),
            customer,
            due: due_after(&date, &terms),
            date,
            terms,
            lines,
            subtotal_cents: subtotal,
            tax_cents: tax,
            total_cents: subtotal + tax,
            balance_cents: subtotal + tax,
            status: "open".into(),
            memo: text("memo"),
            created_by: actor.to_owned(),
            sent_to: c.email.clone(),
            je,
            ..Default::default()
        };
        self.log(
            tick,
            actor,
            format!("created {id} for {}", money(inv.total_cents)),
        );
        self.invoices.insert(id.clone(), inv);
        Ok(id)
    }
    fn apply(&mut self, invoice: &str, cents: i64) {
        if let Some(inv) = self.invoices.get_mut(invoice) {
            inv.paid_cents += cents;
            inv.balance_cents = inv.total_cents - inv.paid_cents;
            inv.status = if inv.balance_cents <= 0 {
                "paid"
            } else if inv.paid_cents > 0 {
                "partial"
            } else {
                "open"
            }
            .into();
        }
    }
    /// A payment against one invoice, deposited to a bank (or ACH in transit).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn receive(
        &mut self,
        actor: &str,
        invoice: &str,
        cents: i64,
        method: &str,
        reference: &str,
        date: &str,
        deposit: &str,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let inv = self
            .invoices
            .get(invoice)
            .cloned()
            .ok_or_else(|| format!("there is no invoice {invoice}"))?;
        if inv.status == "void" || inv.balance_cents <= 0 {
            return Err(format!("{invoice} has nothing left to pay"));
        }
        if cents <= 0 || cents > inv.balance_cents {
            return Err(format!(
                "a payment on {invoice} must be at most {}",
                money(inv.balance_cents)
            ));
        }
        let id = format!("PMT-{:04}", self.take("payment"));
        let je = self.post(
            date,
            &format!("Payment {id} on {invoice}"),
            vec![dr(deposit, cents, reference), cr("1100", cents, invoice)],
            &format!("payment:{id}"),
            actor,
            tick,
        )?;
        self.apply(invoice, cents);
        self.payments.insert(
            id.clone(),
            ReceivedPayment {
                id: id.clone(),
                customer: inv.customer.clone(),
                date: date.to_owned(),
                amount_cents: cents,
                method: method.to_owned(),
                reference: reference.to_owned(),
                applied: vec![(invoice.to_owned(), cents)],
                deposit_account: deposit.to_owned(),
                status: if deposit == "1210" {
                    "in_transit"
                } else {
                    "recorded"
                }
                .into(),
                je,
                created_by: actor.to_owned(),
                ..Default::default()
            },
        );
        self.log(
            tick,
            actor,
            format!("received {} on {invoice} ({method})", money(cents)),
        );
        Ok(id)
    }
    /// The bank returned a payment: it comes off the books, the invoice reopens, and a
    /// returned-item fee may be charged back to the customer.
    pub(crate) fn return_payment(
        &mut self,
        actor: &str,
        id: &str,
        code: &str,
        fee: i64,
        feed: Option<&str>,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let p = self
            .payments
            .get(id)
            .cloned()
            .ok_or_else(|| format!("there is no payment {id}"))?;
        if p.status == "returned" {
            return Err(format!("{id} was already returned"));
        }
        let date = today(tick);
        let account = if p.deposit_account == "1210" && p.status == "in_transit" {
            "1210".to_owned()
        } else {
            self.role_account_or(&p.deposit_account)
        };
        let je = self.post(
            &date,
            &format!("ACH return {code} of {id}"),
            vec![
                dr(
                    "1100",
                    p.amount_cents,
                    &format!("{code} {})", rails::return_reason(code)),
                ),
                cr(&account, p.amount_cents, &format!("Return of {id}")),
            ],
            &format!("return:{id}"),
            actor,
            tick,
        )?;
        if let Some(f) = feed {
            self.clear_line(&je, &account, f);
        }
        for (inv, cents) in &p.applied {
            self.apply(inv, -cents);
        }
        let pm = self.payments.get_mut(id).unwrap();
        pm.status = "returned".into();
        pm.return_code = code.to_owned();
        if fee > 0 {
            let fee_id = format!("INV-{}", self.take("invoice"));
            let fje = self.post(
                &date,
                &format!("Returned item fee on {id}"),
                vec![
                    dr("1100", fee, &fee_id),
                    cr("4900", fee, &format!("{code} returned item fee")),
                ],
                &format!("invoice:{fee_id}"),
                actor,
                tick,
            )?;
            self.invoices.insert(
                fee_id.clone(),
                Invoice {
                    id: fee_id.clone(),
                    customer: p.customer.clone(),
                    date: date.clone(),
                    terms: "due_on_receipt".into(),
                    due: date.clone(),
                    lines: vec![InvoiceLine {
                        description: format!("Returned item fee ({code}) on {id}"),
                        quantity: 1,
                        rate_cents: fee,
                        amount_cents: fee,
                        taxable: false,
                        account: "4900".into(),
                    }],
                    subtotal_cents: fee,
                    total_cents: fee,
                    balance_cents: fee,
                    status: "open".into(),
                    created_by: actor.to_owned(),
                    je: fje,
                    ..Default::default()
                },
            );
        }
        self.log(tick, actor, format!("recorded the {code} return of {id}"));
        Ok(je)
    }
    fn role_account_or(&self, code: &str) -> String {
        if code.is_empty() {
            "1000".into()
        } else {
            code.to_owned()
        }
    }
    fn clear_line(&mut self, je: &str, account: &str, feed: &str) {
        if let Some(j) = self.journal.get_mut(je) {
            if let Some(l) = j
                .lines
                .iter_mut()
                .find(|l| l.account == account && l.cleared.is_empty())
            {
                l.cleared = feed.to_owned();
            }
        }
    }

    pub(crate) fn create_bill(
        &mut self,
        actor: &str,
        b: &Value,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let text = |k: &str| web::text(b, k).trim().to_owned();
        let vendor = text("vendor");
        let v = self
            .vendors
            .get(&vendor)
            .cloned()
            .ok_or_else(|| format!("there is no vendor {vendor:?}"))?;
        let date = if text("date").is_empty() {
            today(tick)
        } else {
            text("date")
        };
        time::parse_date(&date).ok_or("the bill date is not a date")?;
        let due = if text("due").is_empty() {
            due_after(
                &date,
                if v.terms.is_empty() {
                    "net30"
                } else {
                    &v.terms
                },
            )
        } else {
            text("due")
        };
        time::parse_date(&due).ok_or("the due date is not a date")?;
        let mut lines = vec![];
        for i in 1..=4 {
            let a = text(&format!("l{i}_amount"));
            if a.is_empty() {
                continue;
            }
            let account = match text(&format!("l{i}_account")).as_str() {
                "" if !v.expense_account.is_empty() => v.expense_account.clone(),
                "" => "6900".to_owned(),
                x => x.to_owned(),
            };
            if !self
                .accounts
                .get(&account)
                .is_some_and(|x| matches!(x.kind.as_str(), "expense" | "asset"))
            {
                return Err(format!(
                    "line {i}: {account} is not an expense or asset account"
                ));
            }
            lines.push(BillLine {
                account,
                description: text(&format!("l{i}_desc")),
                amount_cents: amount(&a)?,
            });
        }
        if lines.is_empty() {
            return Err("a bill needs at least one line".into());
        }
        let number = text("number");
        if number.is_empty() {
            return Err("enter the vendor's invoice number".into());
        }
        if self
            .bills
            .values()
            .any(|x| x.vendor == vendor && x.number == number && x.status != "rejected")
        {
            return Err(format!("{} invoice {number} is already entered", v.name));
        }
        let total = lines.iter().map(|l| l.amount_cents).sum();
        let id = format!("BILL-{:04}", self.take("bill"));
        self.bills.insert(
            id.clone(),
            Bill {
                id: id.clone(),
                vendor,
                number,
                date,
                due,
                lines,
                total_cents: total,
                balance_cents: total,
                status: "awaiting_approval".into(),
                created_by: actor.to_owned(),
                ..Default::default()
            },
        );
        self.log(tick, actor, format!("entered {id} for {}", money(total)));
        Ok(id)
    }
    fn approver(&self, actor: &str, preparer: &str) -> std::result::Result<(), String> {
        if !self.approvers.iter().any(|a| a == actor) {
            return Err(format!("{actor} is not an approver for {}", self.name));
        }
        if actor == preparer {
            return Err("the person who entered it cannot also approve it".into());
        }
        Ok(())
    }
    pub(crate) fn approve_bill(
        &mut self,
        actor: &str,
        id: &str,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let b = self
            .bills
            .get(id)
            .cloned()
            .ok_or_else(|| format!("there is no bill {id}"))?;
        if b.status != "awaiting_approval" {
            return Err(format!("{id} is {}", b.status.replace('_', " ")));
        }
        self.approver(actor, &b.created_by)?;
        let vendor = self
            .vendors
            .get(&b.vendor)
            .map(|v| v.name.clone())
            .unwrap_or_default();
        let mut lines: Vec<_> = b
            .lines
            .iter()
            .map(|l| dr(&l.account, l.amount_cents, &l.description))
            .collect();
        lines.push(cr("2000", b.total_cents, &format!("{vendor} {}", b.number)));
        let je = self.post(
            &b.date,
            &format!("Bill {id} from {vendor} ({})", b.number),
            lines,
            &format!("bill:{id}"),
            actor,
            tick,
        )?;
        let bm = self.bills.get_mut(id).unwrap();
        bm.status = "approved".into();
        bm.approved_by = actor.to_owned();
        bm.je = je;
        self.log(tick, actor, format!("approved {id}"));
        Ok(id.to_owned())
    }
    pub(crate) fn pay_bill(
        &mut self,
        actor: &str,
        id: &str,
        b: &Value,
        tick: u64,
    ) -> std::result::Result<(String, ServiceEffect), String> {
        let bill = self
            .bills
            .get(id)
            .cloned()
            .ok_or_else(|| format!("there is no bill {id}"))?;
        if !matches!(bill.status.as_str(), "approved" | "partial") {
            return Err(format!("{id} must be approved before it is paid"));
        }
        let cents = match web::text(b, "amount").trim() {
            "" => bill.balance_cents,
            t => amount(t)?,
        };
        if cents <= 0 || cents > bill.balance_cents {
            return Err(format!("you can pay at most {}", money(bill.balance_cents)));
        }
        let v = self.vendors.get(&bill.vendor).cloned().unwrap_or_default();
        if v.routing_number.is_empty() || v.account_number.is_empty() {
            return Err(format!("{} has no bank details on file", v.name));
        }
        let bank = self.bank(&web::text(b, "bank_account"))?;
        let bp = format!("BP-{:04}", self.take("billpay"));
        let effect = self.ach_file(&bank, "PAYMENT", vec![json!({"direction": "credit", "routing": v.routing_number, "account_number": v.account_number, "name": v.name, "amount_cents": cents, "memo": format!("{} {bp}", bill.number)})], format!("billpay:{}:{bp}", self.id))?;
        let date = today(tick);
        let je = self.post(
            &date,
            &format!("{bp}: {} invoice {}", v.name, bill.number),
            vec![
                dr("2000", cents, &bill.number),
                cr(&bank.code, cents, &format!("ACH to {}", v.name)),
            ],
            &format!("billpay:{bp}"),
            actor,
            tick,
        )?;
        let bm = self.bills.get_mut(id).unwrap();
        bm.paid_cents += cents;
        bm.balance_cents -= cents;
        bm.status = if bm.balance_cents == 0 {
            "paid"
        } else {
            "partial"
        }
        .into();
        self.bill_payments.insert(
            bp.clone(),
            BillPayment {
                id: bp.clone(),
                bill: id.to_owned(),
                vendor: bill.vendor.clone(),
                date,
                amount_cents: cents,
                bank_account: bank.code.clone(),
                status: "sending".into(),
                je,
                created_by: actor.to_owned(),
                ..Default::default()
            },
        );
        self.log(tick, actor, format!("paid {} on {id} by ACH", money(cents)));
        Ok((bp, effect))
    }
    /// A bill payment the vendor's bank sent back: the bill is open again.
    pub(crate) fn return_bill_payment(
        &mut self,
        actor: &str,
        id: &str,
        code: &str,
        feed: Option<&str>,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let p = self
            .bill_payments
            .get(id)
            .cloned()
            .ok_or_else(|| format!("there is no bill payment {id}"))?;
        if matches!(p.status.as_str(), "returned" | "failed") {
            return Err(format!("{id} is already {}", p.status));
        }
        let je = self.post(
            &today(tick),
            &format!("ACH return {code} of {id}"),
            vec![
                dr(
                    &p.bank_account,
                    p.amount_cents,
                    &format!("{code} {}", rails::return_reason(code)),
                ),
                cr("2000", p.amount_cents, &p.bill),
            ],
            &format!("return:{id}"),
            actor,
            tick,
        )?;
        if let Some(f) = feed {
            self.clear_line(&je, &p.bank_account, f);
        }
        if let Some(b) = self.bills.get_mut(&p.bill) {
            b.paid_cents -= p.amount_cents;
            b.balance_cents += p.amount_cents;
            b.status = if b.paid_cents == 0 {
                "approved"
            } else {
                "partial"
            }
            .into();
        }
        let pm = self.bill_payments.get_mut(id).unwrap();
        pm.status = "returned".into();
        pm.return_code = code.to_owned();
        Ok(je)
    }

    pub(crate) fn draft_payroll(
        &mut self,
        actor: &str,
        b: &Value,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let text = |k: &str| web::text(b, k).trim().to_owned();
        let (start, end, pay) = (text("period_start"), text("period_end"), text("pay_date"));
        for d in [&start, &end, &pay] {
            time::parse_date(d).ok_or_else(|| format!("{d:?} is not a date"))?;
        }
        if start > end || pay < end {
            return Err("the period must end on or before the pay date".into());
        }
        if self
            .payroll
            .values()
            .any(|r| r.period_start == start && r.status != "failed")
        {
            return Err(format!(
                "payroll for the period starting {start} already exists"
            ));
        }
        let periods = if self.pay_frequency == "biweekly" {
            26
        } else {
            24
        };
        let mut stubs = vec![];
        for e in self.employees.values() {
            let hours = if e.pay_type == "hourly" {
                let h = text(&format!("hours_{}", e.id));
                if h.is_empty() {
                    return Err(format!("enter {}'s hours", e.name));
                }
                amount(&h).map_err(|_| format!("{h:?} is not a number of hours"))?
            } else {
                0
            };
            if e.pay_type == "hourly" && hours == 0 {
                continue;
            }
            stubs.push(pay_stub(e, hours, periods));
        }
        if stubs.is_empty() {
            return Err("nobody is paid in this run".into());
        }
        let bank = self.bank(&text("bank_account"))?;
        let id = format!("PR-{:04}", self.take("payroll"));
        let sum = |f: fn(&PayStub) -> i64| stubs.iter().map(f).sum::<i64>();
        let run = PayrollRun {
            id: id.clone(),
            period_start: start,
            period_end: end,
            pay_date: pay,
            status: "draft".into(),
            gross_cents: sum(|s| s.gross_cents),
            net_cents: sum(|s| s.net_cents),
            employee_taxes_cents: sum(|s| {
                s.federal_cents + s.social_security_cents + s.medicare_cents + s.state_cents
            }),
            employer_taxes_cents: sum(|s| {
                s.employer_social_security_cents
                    + s.employer_medicare_cents
                    + s.futa_cents
                    + s.suta_cents
            }),
            stubs,
            bank_account: bank.code,
            created_by: actor.to_owned(),
            ..Default::default()
        };
        self.log(
            tick,
            actor,
            format!("drafted {id}: gross {}", money(run.gross_cents)),
        );
        self.payroll.insert(id.clone(), run);
        Ok(id)
    }
    pub(crate) fn approve_payroll(
        &mut self,
        actor: &str,
        id: &str,
        tick: u64,
    ) -> std::result::Result<ServiceEffect, String> {
        let run = self
            .payroll
            .get(id)
            .cloned()
            .ok_or_else(|| format!("there is no payroll {id}"))?;
        if run.status != "draft" {
            return Err(format!("{id} is {}", run.status));
        }
        self.approver(actor, &run.created_by)?;
        let bank = self.bank(&run.bank_account)?;
        let mut entries = vec![];
        for s in &run.stubs {
            let e = self.employees.get(&s.employee).cloned().unwrap_or_default();
            if e.routing_number.is_empty() || e.account_number.is_empty() {
                return Err(format!("{} has no direct deposit account", e.name));
            }
            entries.push(json!({"direction": "credit", "routing": e.routing_number, "account_number": e.account_number, "name": e.name, "amount_cents": s.net_cents, "memo": format!("{id} {}", run.pay_date)}));
        }
        let effect = self.ach_file(
            &bank,
            "PAYROLL",
            entries,
            format!("payroll:{}:{id}", self.id),
        )?;
        let sum = |f: fn(&PayStub) -> i64| run.stubs.iter().map(f).sum::<i64>();
        let lines = vec![
            dr("6000", run.gross_cents, "Gross wages"),
            dr("6010", run.employer_taxes_cents, "Employer payroll taxes"),
            cr(
                "2210",
                sum(|s| s.federal_cents),
                "Federal income tax withheld",
            ),
            cr(
                "2220",
                sum(|s| {
                    s.social_security_cents
                        + s.medicare_cents
                        + s.employer_social_security_cents
                        + s.employer_medicare_cents
                }),
                "Social Security and Medicare",
            ),
            cr("2230", sum(|s| s.state_cents), "State income tax withheld"),
            cr(
                "2240",
                sum(|s| s.futa_cents + s.suta_cents),
                "FUTA and SUTA",
            ),
            cr(&bank.code, run.net_cents, &format!("Direct deposit {id}")),
        ];
        let je = self.post(
            &run.pay_date,
            &format!("Payroll {id}, {} to {}", run.period_start, run.period_end),
            lines,
            &format!("payroll:{id}"),
            actor,
            tick,
        )?;
        for s in &run.stubs {
            if let Some(e) = self.employees.get_mut(&s.employee) {
                e.ytd_gross_cents += s.gross_cents;
            }
        }
        let r = self.payroll.get_mut(id).unwrap();
        r.status = "approved".into();
        r.approved_by = actor.to_owned();
        r.je = je;
        self.log(
            tick,
            actor,
            format!(
                "approved {id}: net {} by direct deposit",
                money(run.net_cents)
            ),
        );
        Ok(effect)
    }
    pub(crate) fn file_sales_tax(
        &mut self,
        actor: &str,
        period: &str,
        b: &Value,
        tick: u64,
    ) -> std::result::Result<(String, ServiceEffect), String> {
        let (from, to) = time::month_bounds(period)
            .ok_or_else(|| format!("{period:?} is not a month like 2026-08"))?;
        let (from, to) = (time::date(from), time::date(to));
        if to >= today(tick) {
            return Err(format!("{period} is not over yet"));
        }
        let id = format!("ST-{period}");
        if self
            .tax_returns
            .get(&id)
            .is_some_and(|r| r.status != "failed")
        {
            return Err(format!("the {period} return is already filed"));
        }
        let invoices: Vec<&Invoice> = self
            .invoices
            .values()
            .filter(|i| i.status != "void" && i.date >= from && i.date <= to)
            .collect();
        let taxable: i64 = invoices
            .iter()
            .flat_map(|i| i.lines.iter())
            .filter(|l| l.taxable)
            .map(|l| l.amount_cents)
            .sum();
        let tax: i64 = invoices.iter().map(|i| i.tax_cents).sum();
        let st = self.sales_tax.clone();
        if st.routing_number.is_empty() {
            return Err("no sales tax agency payment details are set up".into());
        }
        let bank = self.bank(&web::text(b, "bank_account"))?;
        let (y, m, _) = time::ymd(time::parse_date(&to).unwrap() + 1);
        let due = format!("{y:04}-{m:02}-20");
        let effect = self.ach_file(&bank, "SALES TAX", vec![json!({"direction": "credit", "routing": st.routing_number, "account_number": st.account_number, "name": st.agency, "amount_cents": tax, "memo": format!("{} sales tax return {period}", self.legal_name)})], format!("tax:{}:{id}", self.id))?;
        let je = if tax > 0 {
            self.post(
                &today(tick),
                &format!("Sales tax return {period} to {}", st.agency),
                vec![dr("2100", tax, &id), cr(&bank.code, tax, &st.agency)],
                &format!("tax:{id}"),
                actor,
                tick,
            )?
        } else {
            String::new()
        };
        self.tax_returns.insert(
            id.clone(),
            TaxReturn {
                id: id.clone(),
                kind: "sales_tax".into(),
                period: period.to_owned(),
                agency: st.agency,
                taxable_sales_cents: taxable,
                tax_cents: tax,
                due,
                filed: today(tick),
                filed_by: actor.to_owned(),
                status: "sending".into(),
                je,
                ..Default::default()
            },
        );
        self.log(tick, actor, format!("filed {id}: {} tax", money(tax)));
        Ok((id, effect))
    }

    /// The bank's lines, imported once each; pending lines wait until they post.
    pub(crate) fn import_feed(&mut self, code: &str, feed: &Value, tick: u64) -> usize {
        let mut n = 0;
        let rows = feed
            .get("transactions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for t in rows {
            if t.get("pending").and_then(Value::as_bool).unwrap_or(false) {
                continue;
            }
            let bank_tx = t
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if bank_tx.is_empty()
                || self
                    .feed
                    .values()
                    .any(|f| f.account == code && f.bank_tx == bank_tx)
            {
                continue;
            }
            let id = format!("FL-{:04}", self.take("feed"));
            let s = |k: &str| {
                t.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            self.feed.insert(
                id.clone(),
                FeedLine {
                    id,
                    account: code.to_owned(),
                    bank_tx,
                    date: s("date"),
                    description: s("description"),
                    memo: s("memo"),
                    amount_cents: t.get("amount_cents").and_then(Value::as_i64).unwrap_or(0),
                    reference: s("reference"),
                    status: "for_review".into(),
                    je: String::new(),
                },
            );
            n += 1;
        }
        if let Some(a) = self.accounts.get_mut(code) {
            a.synced_tick = tick;
        }
        n
    }
    /// Match a bank line to what the books already know: an entry, an invoice it pays, a
    /// payment it settles or returns, a bill payment it returns.
    pub(crate) fn match_line(
        &mut self,
        actor: &str,
        line: &str,
        target: &str,
        fee: i64,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let f = self
            .feed
            .get(line)
            .cloned()
            .ok_or_else(|| format!("there is no bank line {line}"))?;
        if f.status != "for_review" {
            return Err(format!("{line} was already {}", f.status));
        }
        let code_in = |d: &str| {
            d.split_whitespace()
                .find(|w| {
                    w.len() == 3 && w.starts_with('R') && w[1..].chars().all(|c| c.is_ascii_digit())
                })
                .unwrap_or("R01")
                .to_owned()
        };
        let je = if target.starts_with("JE-") {
            let je = self
                .journal
                .get(target)
                .ok_or_else(|| format!("there is no entry {target}"))?;
            let pos = je.lines.iter().position(|l| {
                l.account == f.account
                    && l.cleared.is_empty()
                    && l.debit_cents - l.credit_cents == f.amount_cents
            });
            let Some(i) = pos else {
                return Err(format!(
                    "{target} has no uncleared {} line for {}",
                    self.account_named(&f.account),
                    money(f.amount_cents)
                ));
            };
            self.journal.get_mut(target).unwrap().lines[i].cleared = line.to_owned();
            target.to_owned()
        } else if target.starts_with("INV-") {
            if f.amount_cents <= 0 {
                return Err("only a deposit can pay an invoice".into());
            }
            let pid = self.receive(
                actor,
                target,
                f.amount_cents,
                if f.description.contains("WIRE") {
                    "wire"
                } else {
                    "ach_credit"
                },
                &f.description,
                &f.date,
                &f.account,
                tick,
            )?;
            let je = self.payments[&pid].je.clone();
            self.clear_line(&je, &f.account, line);
            je
        } else if target.starts_with("PMT-") {
            let p = self
                .payments
                .get(target)
                .cloned()
                .ok_or_else(|| format!("there is no payment {target}"))?;
            if f.amount_cents == p.amount_cents && p.status == "in_transit" {
                let je = self.post(
                    &f.date,
                    &format!("ACH settled for {target}"),
                    vec![
                        dr(&f.account, p.amount_cents, &f.description),
                        cr("1210", p.amount_cents, target),
                    ],
                    &format!("settle:{target}"),
                    actor,
                    tick,
                )?;
                self.clear_line(&je, &f.account, line);
                let pm = self.payments.get_mut(target).unwrap();
                pm.status = "recorded".into();
                pm.deposit_account = f.account.clone();
                je
            } else if f.amount_cents == -p.amount_cents {
                self.return_payment(
                    actor,
                    target,
                    &code_in(&f.description),
                    fee,
                    Some(line),
                    tick,
                )?
            } else {
                return Err(format!(
                    "{line} for {} does not match {target} for {}",
                    money(f.amount_cents),
                    money(p.amount_cents)
                ));
            }
        } else if target.starts_with("BP-") {
            let p = self
                .bill_payments
                .get(target)
                .cloned()
                .ok_or_else(|| format!("there is no bill payment {target}"))?;
            if f.amount_cents == -p.amount_cents {
                let je = p.je.clone();
                self.clear_line(&je, &f.account, line);
                je
            } else if f.amount_cents == p.amount_cents {
                self.return_bill_payment(actor, target, &code_in(&f.description), Some(line), tick)?
            } else {
                return Err(format!("{line} does not match {target}"));
            }
        } else {
            return Err(format!(
                "{target:?} is not an entry, invoice, payment or bill payment"
            ));
        };
        let fm = self.feed.get_mut(line).unwrap();
        fm.status = "matched".into();
        fm.je = je.clone();
        self.log(tick, actor, format!("matched {line} to {target}"));
        Ok(je)
    }
    /// Book a bank line nobody recorded: a fee, interest, a payout.
    pub(crate) fn add_line(
        &mut self,
        actor: &str,
        line: &str,
        account: &str,
        memo: &str,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let f = self
            .feed
            .get(line)
            .cloned()
            .ok_or_else(|| format!("there is no bank line {line}"))?;
        if f.status != "for_review" {
            return Err(format!("{line} was already {}", f.status));
        }
        if account == f.account || !self.accounts.contains_key(account) {
            return Err(format!("choose the account {line} belongs to"));
        }
        let memo = if memo.trim().is_empty() {
            f.description.clone()
        } else {
            memo.trim().to_owned()
        };
        let lines = if f.amount_cents >= 0 {
            vec![
                dr(&f.account, f.amount_cents, &f.description),
                cr(account, f.amount_cents, &memo),
            ]
        } else {
            vec![
                dr(account, -f.amount_cents, &memo),
                cr(&f.account, -f.amount_cents, &f.description),
            ]
        };
        let je = self.post(&f.date, &memo, lines, &format!("feed:{line}"), actor, tick)?;
        self.clear_line(&je, &f.account, line);
        let fm = self.feed.get_mut(line).unwrap();
        fm.status = "added".into();
        fm.je = je.clone();
        self.log(tick, actor, format!("added {line} to {}", account));
        Ok(je)
    }
    pub(crate) fn reconcile(
        &mut self,
        actor: &str,
        account: &str,
        date: &str,
        balance: i64,
        tick: u64,
    ) -> std::result::Result<String, String> {
        self.bank(account)?;
        time::parse_date(date).ok_or_else(|| format!("{date:?} is not a date"))?;
        let mut beginning = 0;
        let mut cleared = 0;
        let mut take = vec![];
        // A line clears on the day the bank posted it, not the day the books dated it: a
        // payment sent on the 31st that the bank posts on the 1st is outstanding.
        let posted = |l: &super::Line, je: &super::JournalEntry| {
            self.feed
                .get(&l.cleared)
                .map(|f| f.date.clone())
                .unwrap_or_else(|| je.date.clone())
        };
        for (je, i, l) in self.bank_lines(account) {
            let v = l.debit_cents - l.credit_cents;
            if !l.reconciled.is_empty() {
                beginning += v;
            } else if !l.cleared.is_empty() && posted(l, je).as_str() <= date {
                cleared += v;
                take.push((je.id.clone(), i));
            }
        }
        let difference = balance - beginning - cleared;
        if difference != 0 {
            return Err(format!(
                "the statement balance {} does not agree: beginning {} plus cleared {} leaves a difference of {}",
                money(balance), money(beginning), money(cleared), money(difference)
            ));
        }
        let id = format!("REC-{account}-{date}");
        for (je, i) in &take {
            self.journal.get_mut(je).unwrap().lines[*i].reconciled = id.clone();
        }
        self.reconciliations.insert(
            id.clone(),
            Reconciliation {
                id: id.clone(),
                account: account.to_owned(),
                statement_date: date.to_owned(),
                statement_balance_cents: balance,
                beginning_balance_cents: beginning,
                cleared_cents: cleared,
                difference_cents: 0,
                status: "completed".into(),
                by: actor.to_owned(),
                lines: take.len(),
            },
        );
        self.log(tick, actor, format!("reconciled {account} through {date}"));
        Ok(id)
    }
    pub(crate) fn close(
        &mut self,
        actor: &str,
        period: &str,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let (from, to) = time::month_bounds(period)
            .ok_or_else(|| format!("{period:?} is not a month like 2026-08"))?;
        let (from, to) = (time::date(from), time::date(to));
        if to >= today(tick) {
            return Err(format!("{period} is not over yet"));
        }
        if !self.closed_through.is_empty() && to.as_str() <= self.closed_through.as_str() {
            return Err(format!("{period} is already closed"));
        }
        if let Some(f) = self
            .feed
            .values()
            .find(|f| f.status == "for_review" && f.date.as_str() <= to.as_str())
        {
            return Err(format!(
                "bank line {} ({} {}) is still for review",
                f.id,
                f.description,
                money(f.amount_cents)
            ));
        }
        for a in self
            .accounts
            .values()
            .filter(|a| a.role == "bank" && !a.bank_host.is_empty())
        {
            if !self.reconciliations.values().any(|r| {
                r.account == a.code
                    && r.status == "completed"
                    && r.statement_date.as_str() >= to.as_str()
            }) {
                return Err(format!(
                    "{} is not reconciled through {to}",
                    self.account_named(&a.code)
                ));
            }
        }
        let net = self.net_income(&from, &to);
        self.closed_through = to;
        self.closes.insert(
            period.to_owned(),
            super::Close {
                period: period.to_owned(),
                closed_by: actor.to_owned(),
                closed: tick,
                net_income_cents: net,
            },
        );
        self.log(
            tick,
            actor,
            format!("closed {period} with net income {}", money(net)),
        );
        Ok(period.to_owned())
    }
}

/// Every POST: the change, the effects it sends, and whether state changed.
pub(crate) fn post(
    s: &mut LedgerState,
    c: &ServiceContext,
    r: &HttpRequest,
) -> Result<(HttpResponse, Vec<ServiceEffect>, bool)> {
    let path = web::path(r);
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let actor = c.actor.as_str();
    let b = web::body(r)?;
    let text = |k: &str| web::text(&b, k).trim().to_owned();
    let Some(cid) = s.company_id(actor) else {
        let shell = super::pages::shell(s, actor);
        return Ok((
            kit::refuse(&shell, r, "You are not on any company's books.", "/")?,
            vec![],
            false,
        ));
    };
    let tick = c.tick;
    let mut effects: Vec<ServiceEffect> = vec![];
    let mut timers: Vec<(u64, String)> = vec![];
    let co = s.companies.get_mut(&cid).unwrap();
    let outcome: Outcome = match parts.as_slice() {
        ["invoices"] => co.create_invoice(actor, &b, tick).map(|id| {
            let inv = co.invoices[&id].clone();
            effects.extend(co.invoice_mail(&inv, false));
            if let Some(day) = time::parse_date(&inv.due) {
                timers.push((time::tick_at(day + 1, 9 * 60), format!("remind~{cid}~{id}")));
            }
            (
                json!({"invoice": id, "total_cents": inv.total_cents, "due": inv.due}),
                format!("/invoices/{id}"),
            )
        }),
        ["invoices", id, "payments"] => amount(&text("amount"))
            .and_then(|cents| {
                let date = if text("date").is_empty() {
                    today(tick)
                } else {
                    text("date")
                };
                let deposit = if text("deposit_account").is_empty() {
                    "1000".to_owned()
                } else {
                    text("deposit_account")
                };
                let method = if text("method").is_empty() {
                    "check".to_owned()
                } else {
                    text("method")
                };
                co.receive(
                    actor,
                    id,
                    cents,
                    &method,
                    &text("reference"),
                    &date,
                    &deposit,
                    tick,
                )
            })
            .map(|p| (json!({"payment": p}), format!("/invoices/{id}"))),
        ["invoices", id, "remind"] => match co.invoices.get(*id).cloned() {
            Some(inv) if inv.balance_cents > 0 => {
                effects.extend(co.invoice_mail(&inv, true));
                co.invoices
                    .get_mut(*id)
                    .unwrap()
                    .reminders
                    .push(today(tick));
                Ok((json!({"invoice": id}), format!("/invoices/{id}")))
            }
            _ => Err(format!("{id} has nothing to remind about")),
        },
        ["invoices", id, "collect"] => match co.invoices.get(*id).cloned() {
            Some(inv) if inv.balance_cents > 0 => {
                let cust = co.customers.get(&inv.customer).cloned().unwrap_or_default();
                let returned = co
                    .payments
                    .values()
                    .filter(|p| p.applied.iter().any(|(i, _)| i == id) && p.status == "returned")
                    .map(|p| p.return_code.clone())
                    .collect::<Vec<_>>();
                if !cust.ach_debit_authorized || cust.routing_number.is_empty() {
                    Err(format!("{} has not authorized ACH debits", cust.name))
                } else if returned.iter().any(|code| code != "R01") {
                    Err("a debit returned for anything but insufficient funds may not be presented again".into())
                } else if returned.len() >= 2 {
                    Err("a returned debit may be presented again at most twice".into())
                } else {
                    let bank = co.bank("1000");
                    bank.and_then(|bank| {
                        let entry = json!({"direction": "debit", "routing": cust.routing_number, "account_number": cust.account_number, "name": cust.name, "amount_cents": inv.balance_cents, "memo": inv.id});
                        let desc = if returned.is_empty() { "INVOICE" } else { "RETRY PYMT" };
                        let effect = co.ach_file(&bank, desc, vec![entry], format!("collect:{cid}:{id}"))?;
                        let pid = co.receive(actor, id, inv.balance_cents, "ach_debit", &format!("ACH debit {}", inv.id), &today(tick), "1210", tick)?;
                        effects.push(effect);
                        Ok((json!({"payment": pid}), format!("/invoices/{id}")))
                    })
                }
            }
            _ => Err(format!("{id} has nothing to collect")),
        },
        ["payments", id, "return"] => {
            let fee = if text("fee").is_empty() {
                0
            } else {
                amount(&text("fee")).unwrap_or(0)
            };
            co.return_payment(actor, id, &text("code"), fee, None, tick)
                .map(|je| (json!({"je": je}), format!("/payments/{id}")))
        }
        ["bills"] => co
            .create_bill(actor, &b, tick)
            .map(|id| (json!({"bill": id}), format!("/bills/{id}"))),
        ["bills", id, "approve"] => co
            .approve_bill(actor, id, tick)
            .map(|id| (json!({"bill": id}), format!("/bills/{id}"))),
        ["bills", id, "reject"] => match co.bills.get(*id).cloned() {
            Some(bill) if bill.status == "awaiting_approval" => {
                co.approver(actor, &bill.created_by).map(|_| {
                    co.bills.get_mut(*id).unwrap().status = "rejected".into();
                    (json!({"bill": id}), format!("/bills/{id}"))
                })
            }
            _ => Err(format!("{id} is not awaiting approval")),
        },
        ["bills", id, "pay"] => co.pay_bill(actor, id, &b, tick).map(|(bp, e)| {
            effects.push(e);
            (json!({"bill_payment": bp}), format!("/bills/{id}"))
        }),
        ["payroll"] => co
            .draft_payroll(actor, &b, tick)
            .map(|id| (json!({"payroll": id}), format!("/payroll/{id}"))),
        ["payroll", id, "approve"] => co.approve_payroll(actor, id, tick).map(|e| {
            effects.push(e);
            (json!({"payroll": id}), format!("/payroll/{id}"))
        }),
        ["salestax"] => co
            .file_sales_tax(actor, &text("period"), &b, tick)
            .map(|(id, e)| {
                effects.push(e);
                (json!({"return": id}), "/salestax".into())
            }),
        ["banking", "sync"] => co.bank(&text("account")).and_then(|a| {
            if a.bank_host.is_empty() {
                return Err(format!("{} is not connected to a bank", a.code));
            }
            let mut req = HttpRequest::get(format!(
                "http://{}/api/feed/{}",
                a.bank_host, a.bank_account
            ));
            req.method = "GET".into();
            effects.push(ServiceEffect::Http {
                request: req,
                reply_token: format!("feed:{cid}:{}", a.code),
            });
            Ok((
                json!({"account": a.code, "syncing": true}),
                "/banking".into(),
            ))
        }),
        ["banking", line, "match"] => {
            let fee = if text("fee").is_empty() {
                0
            } else {
                amount(&text("fee")).unwrap_or(0)
            };
            co.match_line(actor, line, &text("target"), fee, tick)
                .map(|je| (json!({"je": je}), "/banking".into()))
        }
        ["banking", line, "add"] => co
            .add_line(actor, line, &text("account"), &text("memo"), tick)
            .map(|je| (json!({"je": je}), "/banking".into())),
        ["banking", line, "exclude"] => {
            match co.feed.get_mut(*line).filter(|f| f.status == "for_review") {
                Some(f) => {
                    f.status = "excluded".into();
                    Ok((json!({"line": line}), "/banking".into()))
                }
                None => Err(format!("{line} is not for review")),
            }
        }
        ["reconcile"] => amount(&text("statement_balance").replace('-', ""))
            .map(|v| {
                if text("statement_balance").starts_with('-') {
                    -v
                } else {
                    v
                }
            })
            .and_then(|bal| {
                co.reconcile(
                    actor,
                    &if text("account").is_empty() {
                        "1000".into()
                    } else {
                        text("account")
                    },
                    &text("statement_date"),
                    bal,
                    tick,
                )
            })
            .map(|id| (json!({"reconciliation": id}), "/reconcile".into())),
        ["journal"] => {
            let mut lines = vec![];
            let mut bad = None;
            for i in 1..=4 {
                let account = text(&format!("l{i}_account"));
                if account.is_empty() {
                    continue;
                }
                let d = text(&format!("l{i}_debit"));
                let k = text(&format!("l{i}_credit"));
                let parse = |t: &str| if t.is_empty() { Ok(0) } else { amount(t) };
                match (parse(&d), parse(&k)) {
                    (Ok(d), Ok(k)) => lines.push(super::Line {
                        account,
                        debit_cents: d,
                        credit_cents: k,
                        memo: text(&format!("l{i}_memo")),
                        ..Default::default()
                    }),
                    (Err(e), _) | (_, Err(e)) => bad = Some(e),
                }
            }
            match bad {
                Some(e) => Err(e),
                None => {
                    let date = if text("date").is_empty() {
                        today(tick)
                    } else {
                        text("date")
                    };
                    co.post(&date, &text("memo"), lines, "manual", actor, tick)
                        .map(|id| {
                            co.log(tick, actor, format!("posted journal entry {id}"));
                            (json!({"je": id}), "/journal".into())
                        })
                }
            }
        }
        ["close"] => co
            .close(actor, &text("period"), tick)
            .map(|p| (json!({"closed": p}), "/close".into())),
        _ => {
            return Ok((web::error(404, "route not found")?, vec![], false));
        }
    };
    for (at, token) in timers {
        s.arm(at, tick, &token, &mut effects);
    }
    match outcome {
        Ok((value, next)) => {
            let response = if kit::submitted(r) {
                kit::see_other(&next)
            } else {
                HttpResponse::json(200, &value)?
            };
            Ok((response, effects, true))
        }
        Err(e) => {
            let shell = super::pages::shell(s, actor);
            Ok((kit::refuse(&shell, r, &e, &path)?, vec![], false))
        }
    }
}

pub(crate) fn on_effect(
    s: &mut LedgerState,
    c: &ServiceContext,
    token: &str,
    result: &ServiceEffectResult,
) -> Vec<ServiceEffect> {
    let mut effects = vec![];
    let tick = c.tick;
    let (ok, body) = match result {
        ServiceEffectResult::Http { result: Ok(r) } => (
            (200..300).contains(&r.status),
            serde_json::from_slice::<Value>(&r.body).unwrap_or(Value::Null),
        ),
        ServiceEffectResult::Http { result: Err(e) } => (false, json!({"error": e.to_string()})),
        ServiceEffectResult::Timer { .. } => (true, Value::Null),
    };
    if let ServiceEffectResult::Timer { .. } = result {
        let (name, at) = token.rsplit_once(':').unwrap_or((token, ""));
        s.armed.remove(&format!("{name}@{at}"));
        if let Some(rest) = name.strip_prefix("remind~") {
            if let Some((cid, inv)) = rest.split_once('~') {
                if let Some(co) = s.companies.get_mut(cid) {
                    if let Some(i) = co
                        .invoices
                        .get(inv)
                        .cloned()
                        .filter(|i| i.balance_cents > 0 && i.status != "void")
                    {
                        effects.extend(co.invoice_mail(&i, true));
                        co.invoices
                            .get_mut(inv)
                            .unwrap()
                            .reminders
                            .push(today(tick));
                        co.log(tick, "", format!("sent a past-due reminder for {inv}"));
                    }
                }
            }
        }
        return effects;
    }
    let mut parts = token.splitn(3, ':');
    let (kind, cid, id) = (
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
    );
    let Some(co) = s.companies.get_mut(cid) else {
        return effects;
    };
    let traces: Vec<String> = body
        .get("traces")
        .and_then(Value::as_array)
        .map(|t| {
            t.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let effective = body
        .get("effective_date")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let error = body
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("the bank refused the file")
        .to_owned();
    match kind {
        "feed" if ok => {
            let n = co.import_feed(id, &body, tick);
            co.log(tick, "", format!("imported {n} bank lines into {id}"));
        }
        "feed" => co.log(tick, "", format!("bank feed for {id} failed: {error}")),
        "billpay" => {
            let Some(p) = co.bill_payments.get(id).cloned() else {
                return effects;
            };
            if ok {
                let pm = co.bill_payments.get_mut(id).unwrap();
                pm.status = "sent".into();
                pm.trace = traces.first().cloned().unwrap_or_default();
                pm.effective_date = effective;
            } else {
                let _ = co.reverse(
                    &p.je,
                    &today(tick),
                    &format!("{id} refused by the bank: {error}"),
                    "",
                    tick,
                );
                if let Some(b) = co.bills.get_mut(&p.bill) {
                    b.paid_cents -= p.amount_cents;
                    b.balance_cents += p.amount_cents;
                    b.status = if b.paid_cents == 0 {
                        "approved"
                    } else {
                        "partial"
                    }
                    .into();
                }
                let pm = co.bill_payments.get_mut(id).unwrap();
                pm.status = "failed".into();
                pm.return_code = error;
            }
        }
        "payroll" => {
            let Some(run) = co.payroll.get(id).cloned() else {
                return effects;
            };
            if ok {
                let r = co.payroll.get_mut(id).unwrap();
                r.effective_date = effective;
                for (stub, trace) in r.stubs.iter_mut().zip(traces) {
                    stub.trace = trace;
                }
            } else {
                let _ = co.reverse(
                    &run.je,
                    &today(tick),
                    &format!("{id} refused by the bank: {error}"),
                    "",
                    tick,
                );
                for st in &run.stubs {
                    if let Some(e) = co.employees.get_mut(&st.employee) {
                        e.ytd_gross_cents -= st.gross_cents;
                    }
                }
                co.payroll.get_mut(id).unwrap().status = "failed".into();
                co.log(tick, "", format!("{id} failed: {error}"));
            }
        }
        "tax" => {
            let Some(t) = co.tax_returns.get(id).cloned() else {
                return effects;
            };
            if ok {
                let tm = co.tax_returns.get_mut(id).unwrap();
                tm.status = "paid".into();
                tm.trace = traces.first().cloned().unwrap_or_default();
            } else {
                if !t.je.is_empty() {
                    let _ = co.reverse(
                        &t.je,
                        &today(tick),
                        &format!("{id} payment refused: {error}"),
                        "",
                        tick,
                    );
                }
                co.tax_returns.get_mut(id).unwrap().status = "failed".into();
            }
        }
        "collect" => {
            let pid = co
                .payments
                .values()
                .filter(|p| {
                    p.method == "ach_debit"
                        && p.applied.iter().any(|(i, _)| i == id)
                        && p.status == "in_transit"
                })
                .map(|p| p.id.clone())
                .next_back();
            if let Some(pid) = pid {
                if ok {
                    co.payments.get_mut(&pid).unwrap().reference = format!(
                        "ACH debit {id} trace {}",
                        traces.first().cloned().unwrap_or_default()
                    );
                } else {
                    let _ = co.return_payment("", &pid, "XX", 0, None, tick);
                    co.payments.get_mut(&pid).unwrap().return_code = error;
                }
            }
        }
        _ => {}
    }
    effects
}
