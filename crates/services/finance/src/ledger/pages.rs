//! The pages. Element ids are the agent API: `nav-<page>` tabs; on `/invoices` the
//! `invoice` form (`inv-customer`, `inv-terms`, `inv-date`, `inv-l<n>-desc|qty|rate|taxable|account`
//! for lines 1-3, `inv-memo`, `inv-submit`) and `invoice-<id>` links; on an invoice
//! `inv-status`, `inv-balance`, `inv-due`, `receive` (`receive-amount`, `receive-method`,
//! `receive-reference`, `receive-date`, `receive-submit`), `remind-submit`, `collect-submit`;
//! on a payment `return` (`return-code`, `return-fee`, `return-submit`); on `/bills` the
//! `bill` form (`bill-vendor`, `bill-number`, `bill-date`, `bill-due`, `bill-l<n>-account|desc|amount`,
//! `bill-submit`) and `bill-<id>` links; on a bill `approve-submit`, `reject-submit`, `pay`
//! (`pay-amount`, `pay-account`, `pay-submit`); on `/banking` `sync-<code>` buttons and per
//! line `fl-<id>`, `match-<id>` (`match-<id>-target`, `match-<id>-fee`, `match-<id>-go`),
//! `add-<id>` (`add-<id>-account`, `add-<id>-memo`, `add-<id>-go`), `exclude-<id>-go`; on
//! `/reconcile` `rec` (`rec-account`, `rec-date`, `rec-balance`, `rec-go`), `book-balance`;
//! on `/payroll` `run` (`run-start`, `run-end`, `run-pay`, `run-hours-<emp>`, `run-submit`)
//! and `payroll-<id>` links; on a run `approve-submit`, `stub-<emp>` rows; on `/salestax`
//! `file` (`file-period`, `file-submit`); on `/journal` `je` (`je-date`, `je-memo`,
//! `je-l<n>-account|debit|credit` for lines 1-4, `je-submit`); on `/close` `close`
//! (`close-period`, `close-submit`) and the `check-*` items.
use super::{Company, LedgerState};
use cw_finance_rails::{money, time};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::ServiceContext;
use cw_service_business::kit::{field, field_hint, stat, Shell};
use cw_service_common as web;
use cw_service_common::html::{button, div, el, form, hidden, link, span, Html};
use std::collections::BTreeMap;

const NAV: &[(&str, &str, &str)] = &[
    ("nav-home", "/", "Home"),
    ("nav-invoices", "/invoices", "Invoices"),
    ("nav-bills", "/bills", "Bills"),
    ("nav-banking", "/banking", "Banking"),
    ("nav-reconcile", "/reconcile", "Reconcile"),
    ("nav-payroll", "/payroll", "Payroll"),
    ("nav-salestax", "/salestax", "Sales tax"),
    ("nav-journal", "/journal", "Journal"),
    ("nav-reports", "/reports", "Reports"),
    ("nav-close", "/close", "Close"),
];

pub(crate) fn shell<'a>(s: &'a LedgerState, actor: &'a str) -> Shell<'a> {
    Shell(cw_service_common::desk::Shell {
        brand: &s.brand,
        mark: "B",
        skin: "ledger",
        theme: &s.theme,
        actor,
        nav: NAV
            .iter()
            .map(|(id, href, label)| (*id, (*href).to_owned(), *label))
            .collect(),
    })
}
fn head(title: &str, sub: &str) -> Html {
    div("head").child(
        div("")
            .child(el("h1").id("title").text(title))
            .child(el("p").class("sub").id("subtitle").text(sub)),
    )
}
fn table(id: &str, heads: &[&str], rows: Vec<Html>) -> Html {
    el("table")
        .id(id)
        .child(el("tr").each(heads, |h| el("th").text(*h)))
        .children(rows)
}
fn td(text: impl Into<String>) -> Html {
    el("td").text(text)
}
fn num(cents: i64) -> Html {
    el("td").class("num").text(money(cents))
}
fn badge(id: &str, status: &str) -> Html {
    span(match status {
        "paid" | "completed" | "matched" | "added" | "approved" | "recorded" | "sent" => {
            "badge good"
        }
        "open" | "partial" | "for_review" | "awaiting_approval" | "draft" | "in_transit"
        | "sending" => "badge warn",
        _ => "badge bad",
    })
    .id(id)
    .text(status.replace('_', " "))
}
fn not_found(s: &LedgerState, actor: &str, what: &str, back: &str) -> Result<HttpResponse> {
    let mut r = shell(s, actor).refused(&format!("There is no {what}."), back)?;
    r.status = 404;
    Ok(r)
}

pub(crate) fn get(s: &LedgerState, c: &ServiceContext, r: &HttpRequest) -> Result<HttpResponse> {
    let path = web::path(r);
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let actor = c.actor.as_str();
    if parts.as_slice() == ["paystubs"] {
        return paystubs(s, actor);
    }
    let Some(co) = s.company_of(actor) else {
        return shell(s, actor).page("Welcome", "nav-home", vec![
            head(&s.brand, "Accounting for small businesses"),
            div("card").id("no-company").child(el("p").text("You are not on any company's books. Ask your company's owner to add you to the team.")),
        ]);
    };
    let today = super::today(c.tick);
    match parts.as_slice() {
        [""] => home(s, co, actor, &today),
        ["invoices"] => invoices(s, co, actor, &today),
        ["invoices", id] => match co.invoices.get(*id) {
            Some(_) => invoice(s, co, actor, id, &today),
            None => not_found(s, actor, &format!("invoice {id}"), "/invoices"),
        },
        ["payments", id] => match co.payments.get(*id) {
            Some(_) => payment(s, co, actor, id),
            None => not_found(s, actor, &format!("payment {id}"), "/invoices"),
        },
        ["bills"] => bills(s, co, actor),
        ["bills", id] => match co.bills.get(*id) {
            Some(_) => bill(s, co, actor, id),
            None => not_found(s, actor, &format!("bill {id}"), "/bills"),
        },
        ["banking"] => banking(s, co, actor),
        ["banking", line] => match co.feed.get(*line) {
            Some(_) => banking_line(s, co, actor, line),
            None => not_found(s, actor, &format!("bank line {line}"), "/banking"),
        },
        ["reconcile"] => reconcile(s, co, actor, &today),
        ["payroll"] => payroll(s, co, actor),
        ["payroll", id] => match co.payroll.get(*id) {
            Some(_) => run(s, co, actor, id),
            None => not_found(s, actor, &format!("payroll {id}"), "/payroll"),
        },
        ["salestax"] => salestax(s, co, actor, &today),
        ["journal"] => journal(s, co, actor),
        ["reports"] => reports(
            s,
            co,
            actor,
            &web::query(r, "period").unwrap_or_else(|| today[..7].to_owned()),
            &today,
        ),
        ["reports", "trial-balance.csv"] => Ok(HttpResponse {
            status: 200,
            headers: BTreeMap::from([
                ("content-type".into(), "text/csv; charset=utf-8".into()),
                (
                    "content-disposition".into(),
                    format!("attachment; filename=\"trial-balance-{today}.csv\""),
                ),
            ]),
            body: co
                .trial_balance_csv(&web::query(r, "through").unwrap_or(today.clone()))
                .into_bytes(),
        }),
        ["close"] => close(s, co, actor, &today),
        ["api", "company"] => HttpResponse::json(200, co),
        _ => web::error(404, "route not found"),
    }
}

fn home(s: &LedgerState, co: &Company, actor: &str, today: &str) -> Result<HttpResponse> {
    let b = co.balances(today);
    let banks: Vec<_> = co.accounts.values().filter(|a| a.role == "bank").collect();
    let cash: i64 = banks.iter().map(|a| b.get(&a.code)).sum();
    let overdue = co
        .invoices
        .values()
        .filter(|i| i.balance_cents > 0 && i.status != "void" && i.due.as_str() < today)
        .count();
    let review = co
        .feed
        .values()
        .filter(|f| f.status == "for_review")
        .count();
    let waiting = co
        .bills
        .values()
        .filter(|b| b.status == "awaiting_approval")
        .count();
    shell(s, actor).page(
        "Home",
        "nav-home",
        vec![
            head(
                &co.name,
                &format!(
                    "{} · books closed through {}",
                    today,
                    if co.closed_through.is_empty() {
                        "nothing yet"
                    } else {
                        &co.closed_through
                    }
                ),
            ),
            div("stats")
                .child(stat("cash", "Cash in the books", money(cash)))
                .child(stat("receivable", "Owed to you", money(b.get("1100"))))
                .child(stat("payable", "You owe", money(-b.get("2000"))))
                .child(stat("overdue", "Overdue invoices", overdue.to_string()))
                .child(stat(
                    "for-review",
                    "Bank lines to review",
                    review.to_string(),
                ))
                .child(stat("to-approve", "Bills to approve", waiting.to_string())),
            div("card").child(el("h2").text("Recent activity")).child(
                el("ul").id("activity").class("list").each(
                    co.activity.iter().rev().take(12),
                    |a| {
                        el("li").text(format!(
                            "{} {} {}",
                            time::stamp(a.tick),
                            if a.actor.is_empty() {
                                "system"
                            } else {
                                &a.actor
                            },
                            a.what
                        ))
                    },
                ),
            ),
        ],
    )
}

fn invoices(s: &LedgerState, co: &Company, actor: &str, today: &str) -> Result<HttpResponse> {
    let rows = co
        .invoices
        .values()
        .rev()
        .map(|i| {
            let status = if i.balance_cents > 0 && i.status != "void" && i.due.as_str() < today {
                "overdue"
            } else {
                i.status.as_str()
            };
            el("tr")
                .child(el("td").child(link(
                    &format!("invoice-{}", i.id),
                    format!("/invoices/{}", i.id),
                    i.id.as_str(),
                )))
                .child(td(co
                    .customers
                    .get(&i.customer)
                    .map(|c| c.name.clone())
                    .unwrap_or_default()))
                .child(td(i.date.as_str()))
                .child(td(i.due.as_str()))
                .child(num(i.total_cents))
                .child(num(i.balance_cents))
                .child(el("td").child(badge(&format!("invoice-{}-status", i.id), status)))
        })
        .collect();
    let customers = co
        .customers
        .values()
        .map(|c| format!("{} ({})", c.id, c.name))
        .collect::<Vec<_>>()
        .join(", ");
    let mut f = form("invoice", "/invoices", "post")
        .child(field_hint(
            "inv-customer",
            "customer",
            "Customer id",
            "",
            &customers,
        ))
        .child(
            div("row")
                .child(field_hint(
                    "inv-terms",
                    "terms",
                    "Terms",
                    "",
                    "net15, net30, net45, net60 or due_on_receipt",
                ))
                .child(field_hint(
                    "inv-date",
                    "date",
                    "Invoice date",
                    "",
                    "YYYY-MM-DD; today when blank",
                )),
        );
    for n in 1..=3 {
        f = f.child(
            div("row")
                .child(field(
                    &format!("inv-l{n}-desc"),
                    &format!("l{n}_desc"),
                    &format!("Line {n} description"),
                    "",
                ))
                .child(field(
                    &format!("inv-l{n}-qty"),
                    &format!("l{n}_qty"),
                    "Qty",
                    "",
                ))
                .child(field(
                    &format!("inv-l{n}-rate"),
                    &format!("l{n}_rate"),
                    "Rate",
                    "",
                ))
                .child(field(
                    &format!("inv-l{n}-taxable"),
                    &format!("l{n}_taxable"),
                    "Taxable (yes/no)",
                    "",
                ))
                .child(field(
                    &format!("inv-l{n}-account"),
                    &format!("l{n}_account"),
                    "Income account",
                    "",
                )),
        );
    }
    f = f
        .child(field("inv-memo", "memo", "Message on invoice", ""))
        .child(button("inv-submit", "Save and send"));
    shell(s, actor).page(
        "Invoices",
        "nav-invoices",
        vec![
            head(
                "Invoices",
                &format!(
                    "Sales tax {}.{:02}% on taxable lines",
                    co.sales_tax.rate_bps / 100,
                    co.sales_tax.rate_bps % 100
                ),
            ),
            div("card").child(el("h2").text("New invoice")).child(f),
            div("card").child(if co.invoices.is_empty() {
                el("p")
                    .id("invoices-empty")
                    .class("empty")
                    .text("No invoices yet.")
            } else {
                table(
                    "invoices",
                    &[
                        "Invoice", "Customer", "Date", "Due", "Total", "Balance", "Status",
                    ],
                    rows,
                )
            }),
        ],
    )
}

fn invoice(
    s: &LedgerState,
    co: &Company,
    actor: &str,
    id: &str,
    today: &str,
) -> Result<HttpResponse> {
    let i = &co.invoices[id];
    let cust = co.customers.get(&i.customer).cloned().unwrap_or_default();
    let status = if i.balance_cents > 0 && i.status != "void" && i.due.as_str() < today {
        "overdue"
    } else {
        i.status.as_str()
    };
    let lines = i
        .lines
        .iter()
        .enumerate()
        .map(|(n, l)| {
            el("tr")
                .id(format!("line-{}", n + 1))
                .child(td(l.description.as_str()))
                .child(td(l.quantity.to_string()))
                .child(num(l.rate_cents))
                .child(td(if l.taxable { "Taxable" } else { "" }))
                .child(num(l.amount_cents))
        })
        .collect();
    let payments: Vec<Html> = co
        .payments
        .values()
        .filter(|p| p.applied.iter().any(|(x, _)| x == id))
        .map(|p| {
            el("li")
                .child(link(
                    &format!("payment-{}", p.id),
                    format!("/payments/{}", p.id),
                    p.id.as_str(),
                ))
                .child(span("").text(format!(
                    " {} {} {} ",
                    p.date,
                    p.method.replace('_', " "),
                    money(p.amount_cents)
                )))
                .child(badge(&format!("payment-{}-status", p.id), &p.status))
        })
        .collect();
    let open = i.balance_cents > 0 && i.status != "void";
    shell(s, actor).page(
        id,
        "nav-invoices",
        vec![
            head(
                &format!("Invoice {id}"),
                &format!("{} · {}", cust.name, cust.email),
            ),
            div("card")
                .id("inv-facts")
                .child(
                    el("p")
                        .child(span("cap").text("Status "))
                        .child(badge("inv-status", status)),
                )
                .child(
                    el("p")
                        .id("inv-dates")
                        .text(format!(
                            "Issued {} · terms {} · ",
                            i.date,
                            i.terms.replace('_', " ")
                        ))
                        .child(span("").id("inv-due").text(format!("due {}", i.due))),
                )
                .child(table(
                    "inv-lines",
                    &["Description", "Qty", "Rate", "Tax", "Amount"],
                    lines,
                ))
                .child(el("p").id("inv-totals").text(format!(
                    "Subtotal {} · Sales tax {} · Total {} · Paid {}",
                    money(i.subtotal_cents),
                    money(i.tax_cents),
                    money(i.total_cents),
                    money(i.paid_cents)
                )))
                .child(
                    el("p")
                        .class("big")
                        .id("inv-balance")
                        .text(format!("Balance due {}", money(i.balance_cents))),
                )
                .when(!i.reminders.is_empty(), |n| {
                    n.child(
                        el("p")
                            .id("inv-reminders")
                            .text(format!("Reminders sent {}", i.reminders.join(", "))),
                    )
                })
                .child(el("ul").id("inv-payments").class("list").children(payments)),
            if open {
                div("cols")
                    .child(
                        div("card").child(el("h2").text("Receive payment")).child(
                            form("receive", format!("/invoices/{id}/payments"), "post")
                                .child(field_hint(
                                    "receive-amount",
                                    "amount",
                                    "Amount",
                                    "",
                                    &format!("Up to {}", money(i.balance_cents)),
                                ))
                                .child(field_hint(
                                    "receive-method",
                                    "method",
                                    "Method",
                                    "",
                                    "check, ach_credit, wire or card",
                                ))
                                .child(field("receive-reference", "reference", "Reference", ""))
                                .child(field_hint(
                                    "receive-date",
                                    "date",
                                    "Date",
                                    "",
                                    "today when blank",
                                ))
                                .child(button("receive-submit", "Record payment")),
                        ),
                    )
                    .child(
                        div("card")
                            .child(el("h2").text("Follow up"))
                            .child(
                                form("remind", format!("/invoices/{id}/remind"), "post")
                                    .child(button("remind-submit", "Send reminder").class("quiet")),
                            )
                            .when(cust.ach_debit_authorized, |n| {
                                n.child(el("p").class("hint").text(format!(
                                    "{} authorized ACH debits from the account ending {}.",
                                    cust.name,
                                    cw_finance_rails::last4(&cust.account_number)
                                )))
                                .child(
                                    form("collect", format!("/invoices/{id}/collect"), "post")
                                        .child(button(
                                            "collect-submit",
                                            format!(
                                                "Collect {} by ACH debit",
                                                money(i.balance_cents)
                                            ),
                                        )),
                                )
                            }),
                    )
            } else {
                div("card")
                    .id("inv-closed")
                    .child(el("p").text("Nothing is due on this invoice."))
            },
        ],
    )
}

fn payment(s: &LedgerState, co: &Company, actor: &str, id: &str) -> Result<HttpResponse> {
    let p = &co.payments[id];
    let cust = co
        .customers
        .get(&p.customer)
        .map(|c| c.name.clone())
        .unwrap_or_default();
    shell(s, actor).page(id, "nav-invoices", vec![
        head(&format!("Payment {id}"), &format!("{} from {cust}", money(p.amount_cents))),
        div("card").id("pmt-facts")
            .child(el("p").child(span("cap").text("Status ")).child(badge("pmt-status", &p.status)))
            .child(el("p").id("pmt-method").text(format!("{} on {} · {}", p.method.replace('_', " "), p.date, p.reference)))
            .child(el("p").id("pmt-applied").text(p.applied.iter().map(|(i, c)| format!("{i} {}", money(*c))).collect::<Vec<_>>().join(", ")))
            .child(el("p").id("pmt-deposit").text(format!("Deposited to {}", co.account_named(&p.deposit_account))))
            .when(!p.return_code.is_empty(), |n| n.child(el("p").id("pmt-return").text(format!("Returned {} {}", p.return_code, cw_finance_rails::return_reason(&p.return_code))))),
        if p.status != "returned" {
            div("card").child(el("h2").text("The bank returned this payment")).child(form("return", format!("/payments/{id}/return"), "post")
                .child(field_hint("return-code", "code", "Return reason code", "", "R01 insufficient funds, R02 account closed, R03 no account, R10 unauthorized"))
                .child(field_hint("return-fee", "fee", "Returned item fee to charge", "", "Blank for none"))
                .child(button("return-submit", "Record the return")))
        } else {
            div("")
        },
    ])
}

fn bills(s: &LedgerState, co: &Company, actor: &str) -> Result<HttpResponse> {
    let rows = co
        .bills
        .values()
        .rev()
        .map(|b| {
            el("tr")
                .child(el("td").child(link(
                    &format!("bill-{}", b.id),
                    format!("/bills/{}", b.id),
                    b.id.as_str(),
                )))
                .child(td(co
                    .vendors
                    .get(&b.vendor)
                    .map(|v| v.name.clone())
                    .unwrap_or_default()))
                .child(td(b.number.as_str()))
                .child(td(b.due.as_str()))
                .child(num(b.total_cents))
                .child(num(b.balance_cents))
                .child(el("td").child(badge(&format!("bill-{}-status", b.id), &b.status)))
        })
        .collect();
    let vendors = co
        .vendors
        .values()
        .map(|v| format!("{} ({})", v.id, v.name))
        .collect::<Vec<_>>()
        .join(", ");
    let mut f = form("bill", "/bills", "post")
        .child(field_hint(
            "bill-vendor",
            "vendor",
            "Vendor id",
            "",
            &vendors,
        ))
        .child(
            div("row")
                .child(field(
                    "bill-number",
                    "number",
                    "Vendor's invoice number",
                    "",
                ))
                .child(field("bill-date", "date", "Bill date", ""))
                .child(field("bill-due", "due", "Due date", "")),
        );
    for n in 1..=3 {
        f = f.child(
            div("row")
                .child(field(
                    &format!("bill-l{n}-account"),
                    &format!("l{n}_account"),
                    &format!("Line {n} account"),
                    "",
                ))
                .child(field(
                    &format!("bill-l{n}-desc"),
                    &format!("l{n}_desc"),
                    "Description",
                    "",
                ))
                .child(field(
                    &format!("bill-l{n}-amount"),
                    &format!("l{n}_amount"),
                    "Amount",
                    "",
                )),
        );
    }
    shell(s, actor).page(
        "Bills",
        "nav-bills",
        vec![
            head("Bills", &format!("Approvers: {}", co.approvers.join(", "))),
            div("card").child(if co.bills.is_empty() {
                el("p")
                    .id("bills-empty")
                    .class("empty")
                    .text("No bills yet.")
            } else {
                table(
                    "bills",
                    &[
                        "Bill", "Vendor", "Number", "Due", "Total", "Balance", "Status",
                    ],
                    rows,
                )
            }),
            div("card")
                .child(el("h2").text("Enter a bill"))
                .child(f.child(button("bill-submit", "Save for approval"))),
        ],
    )
}

fn bill(s: &LedgerState, co: &Company, actor: &str, id: &str) -> Result<HttpResponse> {
    let b = &co.bills[id];
    let v = co.vendors.get(&b.vendor).cloned().unwrap_or_default();
    let lines = b
        .lines
        .iter()
        .map(|l| {
            el("tr")
                .child(td(co.account_named(&l.account)))
                .child(td(l.description.as_str()))
                .child(num(l.amount_cents))
        })
        .collect();
    let paid: Vec<Html> = co
        .bill_payments
        .values()
        .filter(|p| p.bill == id)
        .map(|p| {
            el("li")
                .id(format!("bp-{}", p.id))
                .child(span("").text(format!(
                    "{} {} {} trace {} effective {} ",
                    p.id,
                    p.date,
                    money(p.amount_cents),
                    p.trace,
                    p.effective_date
                )))
                .child(badge(&format!("bp-{}-status", p.id), &p.status))
        })
        .collect();
    shell(s, actor).page(
        id,
        "nav-bills",
        vec![
            head(
                &format!("Bill {id}"),
                &format!("{} invoice {}", v.name, b.number),
            ),
            div("card")
                .id("bill-facts")
                .child(
                    el("p")
                        .child(span("cap").text("Status "))
                        .child(badge("bill-status", &b.status)),
                )
                .child(el("p").id("bill-dates").text(format!(
                    "Dated {} · due {} · entered by {}{}",
                    b.date,
                    b.due,
                    b.created_by,
                    if b.approved_by.is_empty() {
                        String::new()
                    } else {
                        format!(" · approved by {}", b.approved_by)
                    }
                )))
                .child(table(
                    "bill-lines",
                    &["Account", "Description", "Amount"],
                    lines,
                ))
                .child(el("p").class("big").id("bill-balance").text(format!(
                    "Total {} · balance {}",
                    money(b.total_cents),
                    money(b.balance_cents)
                )))
                .child(
                    el("p")
                        .id("bill-bank")
                        .text(if v.account_number.is_empty() {
                            "No bank details on file for this vendor.".to_owned()
                        } else {
                            format!(
                                "Pays to {} routing {} account ending {}",
                                v.name,
                                v.routing_number,
                                cw_finance_rails::last4(&v.account_number)
                            )
                        }),
                )
                .child(el("ul").id("bill-payments").class("list").children(paid)),
            match b.status.as_str() {
                "awaiting_approval" => div("card")
                    .child(el("h2").text("Approval"))
                    .child(
                        form("approve", format!("/bills/{id}/approve"), "post")
                            .child(button("approve-submit", "Approve")),
                    )
                    .child(
                        form("reject", format!("/bills/{id}/reject"), "post")
                            .child(button("reject-submit", "Reject").class("quiet")),
                    ),
                "approved" | "partial" => div("card").child(el("h2").text("Pay by ACH")).child(
                    form("pay", format!("/bills/{id}/pay"), "post")
                        .child(field_hint(
                            "pay-amount",
                            "amount",
                            "Amount",
                            "",
                            &format!("Blank pays the balance, {}", money(b.balance_cents)),
                        ))
                        .child(field_hint(
                            "pay-account",
                            "bank_account",
                            "From bank account",
                            "1000",
                            "The ledger code of the bank account",
                        ))
                        .child(button("pay-submit", "Pay bill")),
                ),
                _ => div(""),
            },
        ],
    )
}

fn banking(s: &LedgerState, co: &Company, actor: &str) -> Result<HttpResponse> {
    let banks: Vec<_> = co.accounts.values().filter(|a| a.role == "bank").collect();
    let sync = div("card").child(el("h2").text("Bank accounts")).child(
        el("ul").class("list").id("bank-accounts").each(banks, |a| {
            el("li")
                .child(span("").text(format!(
                    "{} {} · {} account {} · last synced {} ",
                    a.code,
                    a.name,
                    a.bank_host,
                    if a.account_number.is_empty() {
                        "—".into()
                    } else {
                        format!("…{}", cw_finance_rails::last4(&a.account_number))
                    },
                    if a.synced_tick == 0 && co.feed.is_empty() {
                        "never".into()
                    } else {
                        time::stamp(a.synced_tick)
                    }
                )))
                .when(!a.bank_host.is_empty(), |n| {
                    n.child(
                        form(&format!("sync-{}", a.code), "/banking/sync", "post")
                            .class("inline")
                            .child(hidden("account", &a.code))
                            .child(button(&format!("sync-{}-go", a.code), "Update")),
                    )
                })
        }),
    );
    let review: Vec<_> = co
        .feed
        .values()
        .filter(|f| f.status == "for_review")
        .collect();
    let candidates = |amount: i64| -> String {
        let mut out = vec![];
        if amount > 0 {
            out.extend(
                co.invoices
                    .values()
                    .filter(|i| i.balance_cents >= amount && i.status != "void")
                    .map(|i| i.id.clone()),
            );
        }
        out.extend(
            co.payments
                .values()
                .filter(|p| {
                    (p.amount_cents == amount && p.status == "in_transit")
                        || (p.amount_cents == -amount && p.status != "returned")
                })
                .map(|p| p.id.clone()),
        );
        out.extend(
            co.bill_payments
                .values()
                .filter(|p| {
                    (p.amount_cents == -amount || p.amount_cents == amount)
                        && p.status != "returned"
                })
                .map(|p| p.id.clone()),
        );
        for je in co.journal.values() {
            if je.lines.iter().any(|l| {
                co.accounts
                    .get(&l.account)
                    .is_some_and(|a| a.role == "bank")
                    && l.cleared.is_empty()
                    && l.debit_cents - l.credit_cents == amount
            }) {
                out.push(je.id.clone());
            }
        }
        if out.is_empty() {
            "nothing in the books matches; add it".into()
        } else {
            format!("possible matches: {}", out.join(", "))
        }
    };
    let rows: Vec<Html> = review
        .iter()
        .map(|f| {
            let id = &f.id;
            div("card feed")
                .id(format!("fl-{id}"))
                .child(
                    el("p")
                        .child(link(
                            &format!("fl-{id}-open"),
                            format!("/banking/{id}"),
                            format!("{id} {} ", f.date),
                        ))
                        .child(
                            span("")
                                .id(format!("fl-{id}-desc"))
                                .text(f.description.as_str()),
                        )
                        .child(
                            span("num")
                                .id(format!("fl-{id}-amount"))
                                .text(format!(" {}", money(f.amount_cents))),
                        ),
                )
                .child(el("p").class("hint").text(format!(
                    "{} · {}",
                    f.memo,
                    candidates(f.amount_cents)
                )))
                .child(
                    div("row")
                        .child(
                            form(
                                &format!("match-{id}"),
                                format!("/banking/{id}/match"),
                                "post",
                            )
                            .child(field(
                                &format!("match-{id}-target"),
                                "target",
                                "Match to (JE-, INV-, PMT-, BP-)",
                                "",
                            ))
                            .child(field(
                                &format!("match-{id}-fee"),
                                "fee",
                                "Returned item fee (returns only)",
                                "",
                            ))
                            .child(button(&format!("match-{id}-go"), "Match")),
                        )
                        .child(
                            form(&format!("add-{id}"), format!("/banking/{id}/add"), "post")
                                .child(field(
                                    &format!("add-{id}-account"),
                                    "account",
                                    "Add to account",
                                    "",
                                ))
                                .child(field(&format!("add-{id}-memo"), "memo", "Memo", ""))
                                .child(button(&format!("add-{id}-go"), "Add")),
                        )
                        .child(
                            form(
                                &format!("exclude-{id}"),
                                format!("/banking/{id}/exclude"),
                                "post",
                            )
                            .child(button(&format!("exclude-{id}-go"), "Exclude").class("quiet")),
                        ),
                )
        })
        .collect();
    let done: Vec<Html> = co
        .feed
        .values()
        .rev()
        .filter(|f| f.status != "for_review")
        .take(25)
        .map(|f| {
            el("tr")
                .child(td(f.id.as_str()))
                .child(td(f.date.as_str()))
                .child(td(f.description.as_str()))
                .child(num(f.amount_cents))
                .child(el("td").child(badge(&format!("fl-{}-status", f.id), &f.status)))
                .child(td(f.je.as_str()))
        })
        .collect();
    let mut main = vec![
        head(
            "Banking",
            &format!("{} bank lines for review", review.len()),
        ),
        sync,
    ];
    if review.is_empty() {
        main.push(
            div("card").child(
                el("p")
                    .id("review-empty")
                    .class("empty")
                    .text("Nothing to review. Update to pull the latest lines from the bank."),
            ),
        );
    } else {
        main.extend(rows);
    }
    main.push(div("card").child(el("h2").text("Reviewed")).child(table(
        "reviewed",
        &["Line", "Date", "Description", "Amount", "Status", "Entry"],
        done,
    )));
    main.push(
        div("card").child(el("h2").text("Accounts")).child(
            el("p").class("hint").id("chart-hint").text(
                co.accounts
                    .values()
                    .map(|a| format!("{} {}", a.code, a.name))
                    .collect::<Vec<_>>()
                    .join(" · "),
            ),
        ),
    );
    shell(s, actor).page("Banking", "nav-banking", main)
}

/// One bank line under review, with its forms at the top of the page.
fn banking_line(s: &LedgerState, co: &Company, actor: &str, line: &str) -> Result<HttpResponse> {
    let f = &co.feed[line];
    let open = f.status == "for_review";
    shell(s, actor).page(line, "nav-banking", vec![
        head(&format!("{} {}", f.description, money(f.amount_cents)), &format!("{line} · posted {} · {}", f.date, f.memo)),
        div("card").id("line-facts")
            .child(el("p").child(span("cap").text("Status ")).child(badge("line-status", &f.status)))
            .when(!f.je.is_empty(), |n| n.child(el("p").id("line-je").text(format!("Booked as {}", f.je))))
            .child(el("p").class("hint").id("line-reference").text(format!("Bank reference {}", f.reference))),
        if open {
            div("cols")
                .child(div("card").child(el("h2").text("Match")).child(form("match", format!("/banking/{line}/match"), "post")
                    .child(field_hint("match-target", "target", "Match to", "", "An entry (JE-), invoice (INV-), payment (PMT-) or bill payment (BP-)"))
                    .child(field_hint("match-fee", "fee", "Returned item fee", "", "For a returned payment only; blank for none"))
                    .child(button("match-go", "Match"))))
                .child(div("card").child(el("h2").text("Add")).child(form("add", format!("/banking/{line}/add"), "post")
                    .child(field_hint("add-account", "account", "Account", "", "The ledger code it belongs to"))
                    .child(field("add-memo", "memo", "Memo", ""))
                    .child(button("add-go", "Add")))
                    .child(form("exclude", format!("/banking/{line}/exclude"), "post").child(button("exclude-go", "Exclude").class("quiet"))))
        } else {
            div("")
        },
    ])
}

fn reconcile(s: &LedgerState, co: &Company, actor: &str, today: &str) -> Result<HttpResponse> {
    let code = "1000";
    let lines: Vec<Html> = co
        .bank_lines(code)
        .into_iter()
        .filter(|(_, _, l)| l.reconciled.is_empty())
        .map(|(je, _, l)| {
            el("tr")
                .child(td(je.date.as_str()))
                .child(td(je.id.as_str()))
                .child(td(je.memo.as_str()))
                .child(num(l.debit_cents - l.credit_cents))
                .child(td(if l.cleared.is_empty() {
                    "not yet on the bank".to_owned()
                } else {
                    format!("cleared by {}", l.cleared)
                }))
        })
        .collect();
    let past: Vec<Html> = co
        .reconciliations
        .values()
        .rev()
        .map(|r| {
            el("tr")
                .id(format!("rec-{}", r.id))
                .child(td(r.account.as_str()))
                .child(td(r.statement_date.as_str()))
                .child(num(r.statement_balance_cents))
                .child(td(r.lines.to_string()))
                .child(td(r.by.as_str()))
        })
        .collect();
    shell(s, actor).page(
        "Reconcile",
        "nav-reconcile",
        vec![
            head(
                "Reconcile",
                "Agree the books' cleared lines with the bank statement",
            ),
            div("stats").child(stat(
                "book-balance",
                "Book balance today",
                money(co.balances(today).get(code)),
            )),
            div("card")
                .child(el("h2").text("Reconcile an account"))
                .child(
                    form("rec", "/reconcile", "post")
                        .child(field("rec-account", "account", "Account", code))
                        .child(field_hint(
                            "rec-date",
                            "statement_date",
                            "Statement ending date",
                            "",
                            "YYYY-MM-DD",
                        ))
                        .child(field_hint(
                            "rec-balance",
                            "statement_balance",
                            "Statement ending balance",
                            "",
                            "As the statement prints it",
                        ))
                        .child(button("rec-go", "Finish reconciliation")),
                ),
            div("card")
                .child(el("h2").text("Unreconciled lines"))
                .child(table(
                    "unreconciled",
                    &["Date", "Entry", "Memo", "Amount", "Bank"],
                    lines,
                )),
            div("card").child(el("h2").text("Completed")).child(table(
                "reconciliations",
                &["Account", "Statement date", "Balance", "Lines", "By"],
                past,
            )),
        ],
    )
}

fn payroll(s: &LedgerState, co: &Company, actor: &str) -> Result<HttpResponse> {
    let emps = co
        .employees
        .values()
        .map(|e| {
            el("tr")
                .id(format!("emp-{}", e.id))
                .child(td(e.name.as_str()))
                .child(td(e.pay_type.as_str()))
                .child(td(if e.pay_type == "hourly" {
                    format!("{}/hour", money(e.hourly_rate_cents))
                } else {
                    format!("{}/year", money(e.annual_salary_cents))
                }))
                .child(td(format!("{} · {}", e.filing_status, e.state)))
                .child(td(format!(
                    "…{}",
                    cw_finance_rails::last4(&e.account_number)
                )))
                .child(num(e.ytd_gross_cents))
        })
        .collect();
    let runs = co
        .payroll
        .values()
        .rev()
        .map(|r| {
            el("tr")
                .child(el("td").child(link(
                    &format!("payroll-{}", r.id),
                    format!("/payroll/{}", r.id),
                    r.id.as_str(),
                )))
                .child(td(format!("{} – {}", r.period_start, r.period_end)))
                .child(td(r.pay_date.as_str()))
                .child(num(r.gross_cents))
                .child(num(r.net_cents))
                .child(el("td").child(badge(&format!("payroll-{}-status", r.id), &r.status)))
        })
        .collect();
    let mut f = form("run", "/payroll", "post").child(
        div("row")
            .child(field_hint(
                "run-start",
                "period_start",
                "Period start",
                "",
                "YYYY-MM-DD",
            ))
            .child(field("run-end", "period_end", "Period end", ""))
            .child(field("run-pay", "pay_date", "Pay date", "")),
    );
    for e in co.employees.values().filter(|e| e.pay_type == "hourly") {
        f = f.child(field(
            &format!("run-hours-{}", e.id),
            &format!("hours_{}", e.id),
            &format!("Hours for {}", e.name),
            "",
        ));
    }
    shell(s, actor).page(
        "Payroll",
        "nav-payroll",
        vec![
            head(
                "Payroll",
                &format!(
                    "Paid {} by direct deposit; approvers {}",
                    co.pay_frequency,
                    co.approvers.join(", ")
                ),
            ),
            div("card")
                .child(el("h2").text("Start a payroll run"))
                .child(f.child(button("run-submit", "Preview payroll"))),
            div("card").child(el("h2").text("Employees")).child(table(
                "employees",
                &["Name", "Pay", "Rate", "Withholding", "Deposit", "YTD gross"],
                emps,
            )),
            div("card").child(el("h2").text("Runs")).child(table(
                "runs",
                &["Run", "Period", "Pay date", "Gross", "Net", "Status"],
                runs,
            )),
        ],
    )
}

fn stub_rows(stubs: &[super::PayStub]) -> Vec<Html> {
    stubs
        .iter()
        .map(|p| {
            el("tr")
                .id(format!("stub-{}", p.employee))
                .child(td(p.name.as_str()))
                .child(td(if p.hours == 0 {
                    String::new()
                } else {
                    format!("{}.{:02}", p.hours / 100, p.hours % 100)
                }))
                .child(num(p.gross_cents))
                .child(num(p.federal_cents))
                .child(num(p.social_security_cents))
                .child(num(p.medicare_cents))
                .child(num(p.state_cents))
                .child(num(p.net_cents))
        })
        .collect()
}
const STUB_HEADS: &[&str] = &[
    "Employee",
    "Hours",
    "Gross",
    "Federal",
    "Social Security",
    "Medicare",
    "State",
    "Net",
];

fn run(s: &LedgerState, co: &Company, actor: &str, id: &str) -> Result<HttpResponse> {
    let r = &co.payroll[id];
    shell(s, actor).page(
        id,
        "nav-payroll",
        vec![
            head(
                &format!("Payroll {id}"),
                &format!(
                    "{} to {}, paid {}",
                    r.period_start, r.period_end, r.pay_date
                ),
            ),
            div("stats")
                .child(stat("run-gross", "Gross", money(r.gross_cents)))
                .child(stat("run-net", "Net pay", money(r.net_cents)))
                .child(stat(
                    "run-employee-taxes",
                    "Employee taxes",
                    money(r.employee_taxes_cents),
                ))
                .child(stat(
                    "run-employer-taxes",
                    "Employer taxes",
                    money(r.employer_taxes_cents),
                )),
            if r.status == "draft" {
                div("card")
                    .child(el("h2").text("Approve and pay"))
                    .child(el("p").class("hint").text(format!(
                        "Sends {} in direct deposits to the bank as one ACH file from {}.",
                        money(r.net_cents),
                        co.account_named(&r.bank_account)
                    )))
                    .child(
                        form("approve", format!("/payroll/{id}/approve"), "post")
                            .child(button("approve-submit", "Approve payroll")),
                    )
            } else {
                div("")
            },
            div("card")
                .child(
                    el("p")
                        .child(span("cap").text("Status "))
                        .child(badge("run-status", &r.status)),
                )
                .child(el("p").id("run-who").text(format!(
                    "Prepared by {}{}{}",
                    r.created_by,
                    if r.approved_by.is_empty() {
                        String::new()
                    } else {
                        format!(", approved by {}", r.approved_by)
                    },
                    if r.effective_date.is_empty() {
                        String::new()
                    } else {
                        format!(", deposits effective {}", r.effective_date)
                    }
                )))
                .child(table("stubs", STUB_HEADS, stub_rows(&r.stubs))),
        ],
    )
}

fn paystubs(s: &LedgerState, actor: &str) -> Result<HttpResponse> {
    let mut rows = vec![];
    for co in s.companies.values() {
        for e in co.employees.values().filter(|e| e.actor == actor) {
            for r in co.payroll.values().filter(|r| r.status == "approved") {
                for p in r.stubs.iter().filter(|p| p.employee == e.id) {
                    rows.push(
                        el("tr")
                            .id(format!("paystub-{}", r.id))
                            .child(td(co.name.as_str()))
                            .child(td(r.pay_date.as_str()))
                            .child(num(p.gross_cents))
                            .child(num(p.federal_cents
                                + p.social_security_cents
                                + p.medicare_cents
                                + p.state_cents))
                            .child(num(p.net_cents))
                            .child(num(p.ytd_gross_cents)),
                    );
                }
            }
        }
    }
    shell(s, actor).page(
        "Pay stubs",
        "",
        vec![
            head("Your pay stubs", actor),
            div("card").child(table(
                "paystubs",
                &["Employer", "Pay date", "Gross", "Taxes", "Net", "YTD gross"],
                rows,
            )),
        ],
    )
}

fn salestax(s: &LedgerState, co: &Company, actor: &str, today: &str) -> Result<HttpResponse> {
    let mut months: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for i in co
        .invoices
        .values()
        .filter(|i| i.status != "void" && i.date.len() >= 7)
    {
        let e = months.entry(i.date[..7].to_owned()).or_default();
        e.0 += i
            .lines
            .iter()
            .filter(|l| l.taxable)
            .map(|l| l.amount_cents)
            .sum::<i64>();
        e.1 += i.tax_cents;
    }
    let rows = months
        .iter()
        .rev()
        .map(|(m, (taxable, tax))| {
            let filed = co.tax_returns.get(&format!("ST-{m}"));
            el("tr")
                .id(format!("st-{m}"))
                .child(td(m.as_str()))
                .child(num(*taxable))
                .child(num(*tax))
                .child(td(filed
                    .map(|f| format!("filed {} by {} ({})", f.filed, f.filed_by, f.status))
                    .unwrap_or_else(|| "not filed".into())))
        })
        .collect();
    shell(s, actor).page(
        "Sales tax",
        "nav-salestax",
        vec![
            head(
                "Sales tax",
                &format!(
                    "{}.{:02}% to {}; returns are due the 20th of the next month",
                    co.sales_tax.rate_bps / 100,
                    co.sales_tax.rate_bps % 100,
                    co.sales_tax.agency
                ),
            ),
            div("stats").child(stat(
                "st-liability",
                "Sales tax payable",
                money(-co.balances(today).get("2100")),
            )),
            div("card").child(table(
                "st-months",
                &["Month", "Taxable sales", "Tax collected", "Return"],
                rows,
            )),
            div("card")
                .child(el("h2").text("File and pay a return"))
                .child(
                    form("file", "/salestax", "post")
                        .child(field_hint("file-period", "period", "Month", "", "YYYY-MM"))
                        .child(button("file-submit", "File and pay by ACH")),
                ),
        ],
    )
}

fn journal(s: &LedgerState, co: &Company, actor: &str) -> Result<HttpResponse> {
    let rows = co
        .journal
        .values()
        .rev()
        .take(40)
        .map(|j| {
            let (d, _) = j.totals();
            el("tr")
                .id(format!("je-{}", j.id))
                .child(td(j.id.as_str()))
                .child(td(j.date.as_str()))
                .child(td(j.memo.as_str()))
                .child(td(j
                    .lines
                    .iter()
                    .map(|l| {
                        format!(
                            "{} {}{}",
                            l.account,
                            if l.debit_cents > 0 { "Dr " } else { "Cr " },
                            money(l.debit_cents + l.credit_cents)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; ")))
                .child(num(d))
                .child(td(j.created_by.as_str()))
        })
        .collect();
    let mut f = form("je", "/journal", "post").child(
        div("row")
            .child(field_hint("je-date", "date", "Date", "", "YYYY-MM-DD"))
            .child(field("je-memo", "memo", "Memo", "")),
    );
    for n in 1..=4 {
        f = f.child(
            div("row")
                .child(field(
                    &format!("je-l{n}-account"),
                    &format!("l{n}_account"),
                    &format!("Line {n} account"),
                    "",
                ))
                .child(field(
                    &format!("je-l{n}-debit"),
                    &format!("l{n}_debit"),
                    "Debit",
                    "",
                ))
                .child(field(
                    &format!("je-l{n}-credit"),
                    &format!("l{n}_credit"),
                    "Credit",
                    "",
                )),
        );
    }
    shell(s, actor).page(
        "Journal",
        "nav-journal",
        vec![
            head(
                "Journal",
                "Every entry the books hold; adjusting entries go here",
            ),
            div("card")
                .child(el("h2").text("New journal entry"))
                .child(f.child(button("je-submit", "Post entry"))),
            div("card").child(table(
                "journal",
                &["Entry", "Date", "Memo", "Lines", "Amount", "By"],
                rows,
            )),
        ],
    )
}

fn reports(
    s: &LedgerState,
    co: &Company,
    actor: &str,
    period: &str,
    today: &str,
) -> Result<HttpResponse> {
    let (from, to) = time::month_bounds(period)
        .map(|(a, b)| (time::date(a), time::date(b)))
        .unwrap_or((today.to_owned(), today.to_owned()));
    let mut pl: BTreeMap<String, i64> = BTreeMap::new();
    for je in co
        .journal
        .values()
        .filter(|j| j.date >= from && j.date <= to)
    {
        for l in &je.lines {
            if co
                .accounts
                .get(&l.account)
                .is_some_and(|a| a.kind == "income" || a.kind == "expense")
            {
                *pl.entry(l.account.clone()).or_default() += l.credit_cents - l.debit_cents;
            }
        }
    }
    let pl_rows = pl
        .iter()
        .map(|(code, v)| {
            el("tr")
                .id(format!("pl-{code}"))
                .child(td(co.account_named(code)))
                .child(num(*v))
        })
        .collect();
    let b = co.balances(&to);
    let bs_rows = co
        .accounts
        .values()
        .filter(|a| {
            matches!(a.kind.as_str(), "asset" | "liability" | "equity") && b.get(&a.code) != 0
        })
        .map(|a| {
            let v = if a.kind == "asset" {
                b.get(&a.code)
            } else {
                -b.get(&a.code)
            };
            el("tr")
                .id(format!("bs-{}", a.code))
                .child(td(co.account_named(&a.code)))
                .child(td(a.kind.as_str()))
                .child(num(v))
        })
        .collect();
    shell(s, actor).page(
        "Reports",
        "nav-reports",
        vec![
            head("Reports", &format!("{from} to {to}")),
            div("card")
                .child(
                    form("period", "/reports", "get")
                        .child(field("period-month", "period", "Month", period))
                        .child(button("period-go", "Show")),
                )
                .child(link(
                    "tb-csv",
                    format!("/reports/trial-balance.csv?through={to}"),
                    "Download trial balance (CSV)",
                )),
            div("card")
                .child(el("h2").text("Profit and loss"))
                .child(table("pl", &["Account", "Amount"], pl_rows))
                .child(
                    el("p")
                        .class("big")
                        .id("net-income")
                        .text(format!("Net income {}", money(co.net_income(&from, &to)))),
                ),
            div("card")
                .child(el("h2").text(format!("Balance sheet at {to}")))
                .child(table("bs", &["Account", "Type", "Balance"], bs_rows)),
        ],
    )
}

fn close(s: &LedgerState, co: &Company, actor: &str, today: &str) -> Result<HttpResponse> {
    let review = co
        .feed
        .values()
        .filter(|f| f.status == "for_review")
        .count();
    let recs: Vec<String> = co
        .reconciliations
        .values()
        .filter(|r| r.status == "completed")
        .map(|r| format!("{} through {}", r.account, r.statement_date))
        .collect();
    let item = |id: &str, ok: bool, text: String| {
        el("li")
            .id(id)
            .child(
                span(if ok { "badge good" } else { "badge warn" }).text(if ok {
                    "done"
                } else {
                    "to do"
                }),
            )
            .child(span("").text(format!(" {text}")))
    };
    let closes = co
        .closes
        .values()
        .map(|c| {
            el("tr")
                .id(format!("closed-{}", c.period))
                .child(td(c.period.as_str()))
                .child(td(c.closed_by.as_str()))
                .child(num(c.net_income_cents))
        })
        .collect();
    shell(s, actor).page("Close the books", "nav-close", vec![
        head("Month-end close", &format!("Books closed through {}", if co.closed_through.is_empty() { "nothing yet" } else { &co.closed_through })),
        div("card").child(el("h2").text("Checklist")).child(el("ul").class("list").id("checklist")
            .child(item("check-feed", review == 0, format!("Review every bank line ({review} left)")))
            .child(item("check-reconciled", !recs.is_empty(), format!("Reconcile each bank account to its statement ({})", if recs.is_empty() { "none yet".to_owned() } else { recs.join(", ") })))
            .child(item("check-adjust", true, "Post adjusting entries: depreciation, accruals, prepaid expenses (Journal)".into()))
            .child(item("check-reports", true, "Review the profit and loss and the balance sheet (Reports)".into()))),
        div("card").child(el("h2").text("Close a month")).child(form("close", "/close", "post").child(field_hint("close-period", "period", "Month", "", &format!("YYYY-MM, before {today}"))).child(button("close-submit", "Close the month"))),
        div("card").child(table("closes", &["Month", "Closed by", "Net income"], closes)),
    ])
}
