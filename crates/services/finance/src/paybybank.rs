//! Pay by bank: the page between a merchant's checkout and the buyer's own bank. A
//! merchant sends the buyer here with what is to be paid; the buyer picks their bank; the
//! bank shows the same request to its signed-in customer, who approves it there, and the
//! money moves as an instant SEPA credit transfer from the buyer's account to the
//! merchant's. This service never holds money, a credential or an account number of the
//! buyer: it only hands the request on.
//!
//! One kind, three looks (`skin`): `ideal`, `sofort` and `trustly`. A brand serves the
//! countries its seed names (`countries`; none is every country), and the banks it offers
//! are the world's banks with a BIC in those countries.
//!
//! `GET /pay?iban=&name=&amount=&reference=&merchant=&return=` (`amount` in euro, as
//! `123.45`, or `amount_cents`) draws: `lead`, `pay-ask` (what is asked), `pay-payee`,
//! `pay-choose`, `banks` with one link per bank, `bank-<bic in lower case>`, to that bank's
//! `/sepa/approve` with the same parameters; `pay-none` when the brand has no bank here;
//! `pay-invalid` when the request cannot be paid; `pay-cancel` back to the merchant when
//! `return` is a plain web address. The front page (`/`) has `lead`, `home-what`,
//! `home-how`, `home-banks` (`home-bank-<bic>`), `home-count`. Every page has `top`,
//! `brand` and `foot`. `GET /api/banks` lists the banks.
//!
//! The only thing kept is `started`, the number of payable requests shown.
//!
//! Simulated: the brands' names are real, everything behind them here is invented, and
//! no real bank, account or payment is involved.
use cw_finance_rails::{iban, money_in, parse_money};
use cw_protocol::{HttpRequest, HttpResponse, PageTheme, Result, ServiceDefinition};
use cw_sdk::{Service, ServiceContext};
use cw_service_common as web;
use cw_service_common::html::{div, el, href, link, page, span, Document, Html};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub struct PayByBankService;

/// The looks the service draws; an absent `skin` is the plain one.
const SKINS: &[&str] = &["", "ideal", "sofort", "trustly"];
/// The longest remittance reference a SEPA transfer carries.
const REFERENCE_CHARS: usize = 140;

const CSS: &str = "
* { box-sizing: border-box; }
body { margin: 0; font-family: Helvetica, Arial, sans-serif; color: var(--ink); background: var(--surface); }
header.top { background: var(--paper); border-bottom: 3px solid var(--accent); }
.top-in, main, footer { max-width: 560px; margin: 0 auto; padding: 14px 16px; }
.brand { font-size: 22px; font-weight: 700; color: var(--accent); }
main h1 { font-size: 22px; margin: 18px 0 6px; }
main h2 { font-size: 16px; margin: 0 0 10px; }
.card { background: var(--paper); border-radius: 10px; padding: 16px; margin: 14px 0; }
.ask { font-size: 18px; font-weight: 700; margin: 0 0 6px; }
.sub, footer { color: var(--muted); font-size: 13px; }
ul.banks { list-style: none; margin: 0; padding: 0; }
ul.banks li { display: flex; justify-content: space-between; align-items: center; padding: 6px 0; }
a.bank { display: inline-block; padding: 10px 14px; border-radius: 8px; background: var(--accent); color: #ffffff; text-decoration: none; font-weight: 700; }
a.bank:hover { background: var(--ink); }
a.plain { color: var(--accent); }
body.skin-ideal .brand { font-style: italic; }
body.skin-sofort header.top { background: var(--ink); border-bottom-color: var(--ink); }
body.skin-sofort .brand { color: #ffffff; }
body.skin-trustly a.bank { border-radius: 22px; color: var(--ink); }
body.skin-trustly a.bank:hover { color: #ffffff; }
";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PayBank {
    pub bic: String,
    pub name: String,
    pub host: String,
    pub country: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PayByBankState {
    pub brand: String,
    pub tagline: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub skin: String,
    pub theme: PageTheme,
    /// The countries whose banks this brand works with, as IBANs begin; every country
    /// when empty.
    pub countries: Vec<String>,
    /// By BIC: the world's banks this brand offers.
    pub banks: BTreeMap<String, PayBank>,
    /// Payable requests shown since the world began.
    pub started: u64,
}

/// What a merchant asks to be paid.
struct Ask {
    iban: String,
    name: String,
    amount_cents: i64,
    reference: String,
    merchant: String,
    back: String,
    bad_amount: String,
}
impl Ask {
    fn read(r: &HttpRequest) -> Ask {
        let q = |k: &str| web::query(r, k).unwrap_or_default().trim().to_owned();
        let cents = q("amount_cents").parse::<i64>().unwrap_or(0);
        let (amount_cents, bad_amount) = if cents != 0 {
            (cents, String::new())
        } else {
            match parse_money(&q("amount")) {
                Ok(v) => (v, String::new()),
                Err(e) => (0, e),
            }
        };
        Ask {
            iban: iban::normalize(&q("iban")),
            name: q("name"),
            amount_cents,
            reference: q("reference").chars().take(REFERENCE_CHARS).collect(),
            merchant: q("merchant"),
            back: q("return"),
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
    fn payee(&self) -> &str {
        if self.merchant.is_empty() {
            &self.name
        } else {
            &self.merchant
        }
    }
    /// The same request at a bank's approval page.
    fn at(&self, host: &str) -> String {
        let amount = format!("{}.{:02}", self.amount_cents / 100, self.amount_cents % 100);
        href(
            &format!("http://{host}/sepa/approve"),
            &[
                ("iban", self.iban.as_str()),
                ("name", self.name.as_str()),
                ("amount", amount.as_str()),
                ("reference", self.reference.as_str()),
                ("merchant", self.merchant.as_str()),
                ("return", self.back.as_str()),
            ],
        )
    }
}

fn document(s: &PayByBankState, title: &str, main: Vec<Html>) -> Result<HttpResponse> {
    let t = &s.theme;
    let or = |v: &Option<String>, fallback: &str| v.clone().unwrap_or_else(|| fallback.to_owned());
    let root = format!(
        "--accent: {}; --ink: {}; --muted: {}; --surface: {}; --paper: {}",
        or(&t.accent, "#1f5fbf"),
        or(&t.ink, "#1b1b1b"),
        or(&t.muted, "#5a5a5a"),
        or(&t.surface, "#f2f4f6"),
        or(&t.background, "#ffffff"),
    );
    let skin = if s.skin.is_empty() { "plain" } else { &s.skin };
    let doc = Document::new(format!("{title} | {}", s.brand))
        .lang("en")
        .stylesheet(CSS)
        .root_style(&root)
        .body_class(&format!("skin-{skin}"))
        .body([
            el("header")
                .id("top")
                .class("top")
                .child(div("top-in").child(span("brand").id("brand").text(s.brand.as_str()))),
            el("main").id("main").children(main),
            el("footer").child(el("p").id("foot").text(format!(
                "A simulated {} page in a training world. The banks, accounts and payments \
                 here are invented, and no real bank or payment scheme is contacted.",
                s.brand
            ))),
        ]);
    page(&doc)
}

fn home(s: &PayByBankState) -> Result<HttpResponse> {
    let banks = el("ul")
        .id("home-banks")
        .class("banks")
        .when(s.banks.is_empty(), |n| {
            n.child(el("li").text("No bank on this network works with us yet."))
        })
        .each(s.banks.values(), |b| {
            el("li")
                .child(
                    link(
                        &format!("home-bank-{}", b.bic.to_ascii_lowercase()),
                        format!("http://{}/", b.host),
                        b.name.as_str(),
                    )
                    .class("plain"),
                )
                .child(span("sub").text(format!("{} · {}", b.country, b.bic)))
        });
    document(
        s,
        "Pay by bank",
        vec![
            el("h1").id("lead").text(s.brand.as_str()),
            el("p")
                .id("home-what")
                .class("sub")
                .text(if s.tagline.is_empty() {
                    "Pay from your own bank account."
                } else {
                    s.tagline.as_str()
                }),
            div("card").child(el("h2").text("How it works")).child(
                el("p").id("home-how").class("sub").text(
                    "A shop's checkout sends you here with the amount and a reference. You \
                     choose your bank, sign in there, and approve the payment at your bank. \
                     The money goes straight from your account to the shop's.",
                ),
            ),
            div("card")
                .child(el("h2").text("Banks"))
                .child(banks)
                .child(
                    el("p")
                        .id("home-count")
                        .class("sub")
                        .text(format!("{} payments started", s.started)),
                ),
        ],
    )
}

fn pay(s: &PayByBankState, ask: &Ask) -> Result<HttpResponse> {
    let cancel = ask.back.starts_with("http://").then(|| {
        el("p").child(
            link(
                "pay-cancel",
                ask.back.as_str(),
                "Cancel and return to the merchant",
            )
            .class("plain"),
        )
    });
    let title = format!("Pay with {}", s.brand);
    let lead = el("h1").id("lead").text(title.as_str());
    if let Err(why) = ask.check() {
        return document(
            s,
            &title,
            vec![
                lead,
                div("card")
                    .child(el("p").id("pay-invalid").text(format!(
                        "This payment cannot be started: {why}. Go back to the merchant's \
                         checkout and start again."
                    )))
                    .maybe(cancel),
            ],
        );
    }
    let request = div("card")
        .child(el("p").id("pay-ask").class("ask").text(format!(
            "Pay {} {}, reference {}",
            ask.payee(),
            money_in("EUR", ask.amount_cents),
            if ask.reference.is_empty() {
                "none"
            } else {
                &ask.reference
            }
        )))
        .child(el("p").id("pay-payee").class("sub").text(format!(
            "To {}, IBAN {}",
            ask.name,
            iban::pretty(&ask.iban)
        )));
    let choose = div("card")
        .child(el("h2").id("pay-choose").text("Choose your bank"))
        .when(s.banks.is_empty(), |n| {
            n.child(el("p").id("pay-none").text(format!(
                "No bank that works with {} can be reached from here, so this payment \
                 cannot be made with {}. Go back to the merchant and choose another way \
                 to pay.",
                s.brand, s.brand
            )))
        })
        .when(!s.banks.is_empty(), |n| {
            n.child(
                el("ul")
                    .id("banks")
                    .class("banks")
                    .each(s.banks.values(), |b| {
                        el("li")
                            .child(
                                link(
                                    &format!("bank-{}", b.bic.to_ascii_lowercase()),
                                    ask.at(&b.host),
                                    b.name.as_str(),
                                )
                                .class("bank"),
                            )
                            .child(span("sub").text(b.country.as_str()))
                    }),
            )
            .child(el("p").class("sub").text(
                "You sign in at your bank and approve the payment there. Nothing is paid \
                 until you do.",
            ))
        })
        .maybe(cancel);
    document(s, &title, vec![lead, request, choose])
}

impl Service for PayByBankService {
    fn kind(&self) -> &str {
        "paybybank"
    }
    fn initialize(&self, initial: Value, _: &ServiceContext) -> Result<Value> {
        let gated = web::shape(initial, &["theme", "banks"], &["countries"])?;
        web::theme(&gated)?;
        web::variant(&gated, "skin", SKINS)?;
        let mut s: PayByBankState = web::load(&gated)?;
        if s.brand.is_empty() {
            s.brand = "Pay by bank".into();
        }
        for c in &mut s.countries {
            *c = c.trim().to_ascii_uppercase();
        }
        Ok(serde_json::to_value(s)?)
    }
    /// The world's banks with a BIC, in the countries the brand serves.
    fn initialize_in(
        &self,
        initial: Value,
        context: &ServiceContext,
        world: &[ServiceDefinition],
    ) -> Result<Value> {
        let state = self.initialize(initial, context)?;
        let mut s: PayByBankState = web::load(&state)?;
        for d in world.iter().filter(|d| d.kind == "bank") {
            let text = |k: &str| {
                d.initial_state
                    .get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            };
            let bic = text("bic").to_ascii_uppercase();
            let host = d.domains.first().cloned().unwrap_or_default();
            if !bic.is_ascii() || bic.len() < 8 || host.is_empty() {
                continue;
            }
            let country = match text("country").to_ascii_uppercase() {
                c if c.is_empty() => bic[4..6].to_owned(),
                c => c,
            };
            if !s.countries.is_empty() && !s.countries.contains(&country) {
                continue;
            }
            let name = match text("brand") {
                b if b.is_empty() => d.id.clone(),
                b => b,
            };
            s.banks.entry(bic.clone()).or_insert(PayBank {
                bic,
                name,
                host,
                country,
            });
        }
        Ok(serde_json::to_value(s)?)
    }
    fn handle(
        &self,
        state: &mut Value,
        _: &ServiceContext,
        r: &HttpRequest,
    ) -> Result<HttpResponse> {
        let mut s: PayByBankState = web::load(state)?;
        if !r.method.eq_ignore_ascii_case("GET") {
            return web::error(405, "method not allowed");
        }
        let path = web::path(r);
        match path.trim_matches('/') {
            "" => home(&s),
            "pay" => {
                let ask = Ask::read(r);
                if ask.check().is_ok() {
                    s.started += 1;
                    web::save(state, &s)?;
                }
                pay(&s, &ask)
            }
            "api/banks" => HttpResponse::json(200, &s.banks),
            _ => web::error(404, "route not found"),
        }
    }
}
