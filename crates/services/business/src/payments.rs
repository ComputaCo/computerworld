//! Card payments as Stripe does them for a small business: activate an account, add a
//! product with a price, create a payment link (`https://buy.stripe.com/<code>`), put it
//! on the website; a customer pays on the hosted checkout page; the dashboard shows the
//! payment, the fee and the balance; and every webhook endpoint the account added is
//! sent the `checkout.session.completed` event over the synthetic network.
//!
//! Simulated money only: no real card network is involved. A card number must pass the
//! Luhn check; `4000 0000 0000 0002` is always declined, as in a test mode.
//!
//! The checkout page keeps the `utm_*` parameters and click ids (`xclid`, `gclid`,
//! `client_reference_id`) the link was opened with, stores them on the payment and sends
//! them in the event's `metadata`, which is how an ads platform attributes the sale.
//!
//! Element ids: `account` (`account-name`, `account-website`, `account-team`,
//! `account-submit`), `product` (`product-name`, `product-description`, `product-price`,
//! `product-submit`), `product-<id>` links, `create-link` (`create-link-submit`),
//! `link-url`, `link-<code>` links, `webhook` (`webhook-url`, `webhook-submit`),
//! `payment-<id>` links, `balance`, `gross`, `count`; on checkout `pay` (`pay-email`,
//! `pay-name`, `pay-card`, `pay-exp`, `pay-cvc`, `pay-qty`, `pay-submit`) and the receipt's
//! `receipt-id`, `receipt-amount`, `receipt-back`.
use crate::kit::{self, field, field_hint, money, see_other, stat, submitted, Shell};
use cw_protocol::{HttpRequest, HttpResponse, PageTheme, Result};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_common as web;
use cw_service_common::html::{button, div, el, form, hidden, link, span, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub use crate::acquiring::{BalanceTx, DisputeCase, Payout, PayoutBank, Peer, Refund};

pub struct PaymentsService;

/// The dashboard's first path segments; under a checkout host anything else is a link's
/// code (or a receipt), and these answer as the dashboard does, an alias of it.
const DASHBOARD: &[&str] = &[
    "",
    "account",
    "api",
    "payments",
    "products",
    "payment-links",
    "webhooks",
    "balance",
    "disputes",
    "settings",
    "payouts",
    "network",
];
/// The query parameters a checkout carries through to the payment and its event.
pub const TRACKED: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_content",
    "utm_term",
    "xclid",
    "gclid",
    "fbclid",
    "client_reference_id",
];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PaymentsState {
    pub brand: String,
    pub skin: String,
    pub theme: PageTheme,
    /// Hosts whose paths are payment links rather than the dashboard.
    pub checkout: Vec<String>,
    /// The fee on a card payment: `fee_bps` hundredths of a percent plus `fee_fixed_cents`.
    pub fee_bps: u64,
    pub fee_fixed_cents: u64,
    pub accounts: BTreeMap<String, Account>,
    pub products: BTreeMap<String, Product>,
    pub links: BTreeMap<String, PaymentLink>,
    pub payments: BTreeMap<String, Payment>,
    pub webhooks: BTreeMap<String, Webhook>,
    pub deliveries: BTreeMap<String, Delivery>,
    pub next_product: u64,
    pub next_link: u64,
    pub next_payment: u64,
    pub next_webhook: u64,
    pub next_event: u64,
    /// The dashboard's own host, where the card network answers.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub host: String,
    /// The sponsor bank routing number payouts are originated under; no payouts without one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub routing_number: String,
    #[serde(skip_serializing_if = "Peer::is_empty")]
    pub operator: Peer,
    #[serde(skip_serializing_if = "Peer::is_empty")]
    pub cardnet: Peer,
    /// BINs the world's banks issue: those cards are authorized by their issuer over the
    /// card network; any other valid card is approved by the network's stand-in.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub issuer_bins: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub balance_transactions: BTreeMap<String, BalanceTx>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub payouts: BTreeMap<String, Payout>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub refunds: BTreeMap<String, Refund>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub disputes: BTreeMap<String, DisputeCase>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub armed: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub next: BTreeMap<String, u64>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub website: String,
    pub owner: String,
    pub team: Vec<String>,
    pub created: u64,
    /// Net of fees: what the business has earned and not paid out (pending, available and
    /// reserved together; a dispute can take it below zero).
    pub balance_cents: i64,
    pub gross_cents: u64,
    pub fees_cents: u64,
    /// Not yet available: a charge becomes available `payout_delay_days` business days on.
    #[serde(skip_serializing_if = "is_zero")]
    pub pending_cents: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub available_cents: i64,
    /// Held back as a rolling reserve, `reserve_bps` of each charge for `reserve_days`.
    #[serde(skip_serializing_if = "is_zero")]
    pub reserve_cents: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub reserve_bps: i64,
    #[serde(skip_serializing_if = "is_zero_u")]
    pub reserve_days: u64,
    /// Business days from a charge to its funds being available; 2 when unset.
    #[serde(skip_serializing_if = "is_zero_u")]
    pub payout_delay_days: u64,
    /// `automatic` (daily, the default) or `manual`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub payout_schedule: String,
    /// `automatic` (the default) or `manual`: authorize now, capture from the dashboard.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub capture: String,
    #[serde(skip_serializing_if = "PayoutBank::is_empty")]
    pub payout_bank: PayoutBank,
}
fn is_zero(v: &i64) -> bool {
    *v == 0
}
fn is_zero_u(v: &u64) -> bool {
    *v == 0
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Product {
    pub id: String,
    pub account: String,
    pub name: String,
    pub description: String,
    pub price_cents: u64,
    pub created: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PaymentLink {
    pub code: String,
    pub account: String,
    pub product: String,
    pub active: bool,
    pub created: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Payment {
    pub id: String,
    pub number: u64,
    pub account: String,
    pub link: String,
    pub product: String,
    pub description: String,
    pub quantity: u64,
    pub amount_cents: u64,
    pub fee_cents: u64,
    pub net_cents: u64,
    /// The OS user who paid: identity comes from the request, never the form.
    pub customer: String,
    pub name: String,
    pub email: String,
    pub card_last4: String,
    pub tick: u64,
    pub status: String,
    pub metadata: BTreeMap<String, String>,
    /// On a card the network carries: its reference, the issuer's approval code, or the
    /// decline's response code and message.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub network_ref: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub auth_code: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub decline_code: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub outcome: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub refunded_cents: i64,
    /// The date the network settled the sale, and what it kept.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub settled: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub interchange_cents: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub dispute: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Webhook {
    pub id: String,
    pub account: String,
    pub url: String,
    pub created: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Delivery {
    pub id: String,
    pub webhook: String,
    pub payment: String,
    pub url: String,
    /// `pending`, `delivered` or `failed`.
    pub status: String,
    pub code: u16,
    pub tick: u64,
}

fn luhn(digits: &str) -> bool {
    let mut sum = 0;
    for (i, c) in digits.chars().rev().enumerate() {
        let mut d = c.to_digit(10).unwrap_or(0);
        if i % 2 == 1 {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
    }
    sum % 10 == 0
}

/// Round half up, in integers.
pub fn fee(amount: u64, bps: u64, fixed: u64) -> u64 {
    (amount * bps + 5_000) / 10_000 + fixed
}

pub struct Card<'a> {
    pub email: &'a str,
    pub name: &'a str,
    pub number: &'a str,
    pub expiry: &'a str,
    pub cvc: &'a str,
    pub quantity: u64,
}

impl PaymentsState {
    pub fn account_of(&self, actor: &str) -> Option<&Account> {
        self.accounts
            .values()
            .find(|a| a.team.iter().any(|m| m == actor))
    }
    fn account_id(&self, actor: &str) -> std::result::Result<String, String> {
        self.account_of(actor)
            .map(|a| a.id.clone())
            .ok_or_else(|| format!("{actor} has not activated payments yet"))
    }
    pub fn create_account(
        &mut self,
        actor: &str,
        name: &str,
        website: &str,
        team: &str,
        tick: u64,
    ) -> std::result::Result<String, String> {
        if self.account_of(actor).is_some() {
            return Err(format!("{actor} already has an account"));
        }
        let id = kit::slug(name);
        if id.is_empty() {
            return Err("the business needs a name".into());
        }
        if self.accounts.contains_key(&id) {
            return Err(format!("an account named {} exists already", name.trim()));
        }
        let mut members = vec![actor.to_owned()];
        for m in kit::list(team) {
            if !members.contains(&m) {
                members.push(m);
            }
        }
        self.accounts.insert(
            id.clone(),
            Account {
                id: id.clone(),
                name: name.trim().to_owned(),
                website: website.trim().to_owned(),
                owner: actor.to_owned(),
                team: members,
                created: tick,
                ..Account::default()
            },
        );
        Ok(id)
    }
    pub fn create_product(
        &mut self,
        actor: &str,
        name: &str,
        description: &str,
        price: &str,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let account = self.account_id(actor)?;
        if name.trim().is_empty() {
            return Err("a product needs a name".into());
        }
        let price_cents = kit::parse_money(price)?;
        if price_cents < 50 {
            return Err("the price must be at least $0.50".into());
        }
        self.next_product = self.next_product.max(1);
        let id = format!("prod-{}", self.next_product);
        self.next_product += 1;
        self.products.insert(
            id.clone(),
            Product {
                id: id.clone(),
                account,
                name: name.trim().to_owned(),
                description: description.trim().to_owned(),
                price_cents,
                created: tick,
            },
        );
        Ok(id)
    }
    pub fn create_link(
        &mut self,
        actor: &str,
        product: &str,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let account = self.account_id(actor)?;
        let p = self
            .products
            .get(product)
            .filter(|p| p.account == account)
            .ok_or_else(|| format!("{account} has no product {product}"))?;
        self.next_link = self.next_link.max(1);
        let n = self.next_link;
        self.next_link += 1;
        let code = kit::code(&[&self.brand, "link", &n.to_string()], 14);
        self.links.insert(
            code.clone(),
            PaymentLink {
                code: code.clone(),
                account,
                product: p.id.clone(),
                active: true,
                created: tick,
            },
        );
        Ok(code)
    }
    pub fn add_webhook(
        &mut self,
        actor: &str,
        url: &str,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let account = self.account_id(actor)?;
        let url = url.trim();
        match url::Url::parse(url) {
            Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => {}
            _ => return Err(format!("{url:?} is not an http(s) URL")),
        }
        self.next_webhook = self.next_webhook.max(1);
        let id = format!("we-{}", self.next_webhook);
        self.next_webhook += 1;
        self.webhooks.insert(
            id.clone(),
            Webhook {
                id: id.clone(),
                account,
                url: url.to_owned(),
                created: tick,
            },
        );
        Ok(id)
    }
    /// Charges a card for a link, and returns the payment with the events to deliver.
    pub fn pay(
        &mut self,
        actor: &str,
        code: &str,
        card: &Card,
        metadata: BTreeMap<String, String>,
        tick: u64,
    ) -> std::result::Result<(String, Vec<ServiceEffect>), String> {
        let link = self
            .links
            .get(code)
            .filter(|l| l.active)
            .ok_or("this payment link is no longer active")?
            .clone();
        let product = self
            .products
            .get(&link.product)
            .ok_or("the product behind this link is gone")?
            .clone();
        if !card.email.contains('@') || card.email.trim().len() < 3 {
            return Err("enter the email your receipt goes to".into());
        }
        let digits: String = card.number.chars().filter(|c| !c.is_whitespace()).collect();
        if !(13..=19).contains(&digits.len())
            || !digits.chars().all(|c| c.is_ascii_digit())
            || !luhn(&digits)
        {
            return Err("your card number is incomplete or invalid".into());
        }
        let (mm, yy) = card
            .expiry
            .trim()
            .split_once('/')
            .ok_or("enter the expiry as MM / YY")?;
        let month: u32 = mm
            .trim()
            .parse()
            .map_err(|_| "the expiry month is invalid")?;
        let year: u32 = yy
            .trim()
            .parse()
            .map_err(|_| "the expiry year is invalid")?;
        if !(1..=12).contains(&month) || !(26..=99).contains(&year) {
            return Err("your card's expiry date is in the past or invalid".into());
        }
        let cvc = card.cvc.trim();
        if !(3..=4).contains(&cvc.len()) || !cvc.chars().all(|c| c.is_ascii_digit()) {
            return Err("your card's security code is incomplete".into());
        }
        if digits == "4000000000000002" {
            return Err("your card was declined".into());
        }
        if !(1..=10).contains(&card.quantity) {
            return Err("the quantity must be 1 through 10".into());
        }
        let amount = product.price_cents * card.quantity;
        let fee = fee(amount, self.fee_bps, self.fee_fixed_cents).min(amount);
        self.next_payment = self.next_payment.max(1);
        let number = self.next_payment;
        self.next_payment += 1;
        let id = format!("pay-{number}");
        let payment = Payment {
            id: id.clone(),
            number,
            account: link.account.clone(),
            link: code.to_owned(),
            product: product.id.clone(),
            description: product.name.clone(),
            quantity: card.quantity,
            amount_cents: amount,
            fee_cents: fee,
            net_cents: amount - fee,
            customer: actor.to_owned(),
            name: card.name.trim().to_owned(),
            email: card.email.trim().to_owned(),
            card_last4: digits[digits.len() - 4..].to_owned(),
            tick,
            status: "succeeded".into(),
            metadata,
            ..Payment::default()
        };
        if self.network_card(&digits) {
            let mut payment = payment;
            payment.status = "processing".into();
            let effects = vec![self.authorize(&payment, &digits, month, year, cvc)];
            self.payments.insert(id.clone(), payment);
            return Ok((id, effects));
        }
        self.payments.insert(id.clone(), payment);
        let effects = self.succeed(&id, tick);
        Ok((id, effects))
    }
    /// A charge that went through: the balance, availability, and the completed checkout
    /// sent to every webhook endpoint.
    pub(crate) fn succeed(&mut self, id: &str, tick: u64) -> Vec<ServiceEffect> {
        let Some(payment) = self.payments.get(id).cloned() else {
            return vec![];
        };
        let (amount, fee) = (payment.amount_cents, payment.fee_cents);
        let link = PaymentLink {
            account: payment.account.clone(),
            ..PaymentLink::default()
        };
        if let Some(a) = self.accounts.get_mut(&link.account) {
            a.balance_cents += payment.net_cents as i64;
            a.gross_cents += amount;
            a.fees_cents += fee;
        }
        let mut effects = vec![];
        let hooks: Vec<Webhook> = self
            .webhooks
            .values()
            .filter(|w| w.account == link.account)
            .cloned()
            .collect();
        for hook in hooks {
            self.next_event = self.next_event.max(1);
            let event = format!("evt-{}", self.next_event);
            self.next_event += 1;
            let body = json!({
                "id": event,
                "type": "checkout.session.completed",
                "created": tick,
                "data": {"object": {
                    "id": payment.id,
                    "object": "checkout.session",
                    "amount_total": payment.amount_cents,
                    "currency": "usd",
                    "customer": payment.customer,
                    "customer_email": payment.email,
                    "payment_link": payment.link,
                    "product": payment.product,
                    "quantity": payment.quantity,
                    "metadata": payment.metadata,
                }},
            });
            let body = serde_json::to_vec(&body).unwrap_or_default();
            let mut request = HttpRequest::get(hook.url.clone());
            request.method = "POST".into();
            request
                .headers
                .insert("content-type".into(), "application/json".into());
            request.headers.insert(
                "stripe-signature".into(),
                format!(
                    "t={tick},v1={}",
                    kit::code(&[&hook.id, &String::from_utf8_lossy(&body)], 32)
                ),
            );
            request.body = body;
            self.deliveries.insert(
                event.clone(),
                Delivery {
                    id: event.clone(),
                    webhook: hook.id.clone(),
                    payment: id.to_owned(),
                    url: hook.url.clone(),
                    status: "pending".into(),
                    code: 0,
                    tick,
                },
            );
            effects.push(ServiceEffect::Http {
                request,
                reply_token: format!("delivery:{event}"),
            });
        }
        effects.extend(self.make_pending(id, tick));
        effects
    }
    fn payments_of(&self, account: &str) -> Vec<&Payment> {
        let mut v: Vec<&Payment> = self
            .payments
            .values()
            .filter(|p| p.account == account)
            .collect();
        v.sort_by_key(|p| std::cmp::Reverse(p.number));
        v
    }
}

impl PaymentsService {
    pub(crate) fn shell<'a>(s: &'a PaymentsState, actor: &'a str) -> Shell<'a> {
        Shell(cw_service_common::desk::Shell {
            brand: &s.brand,
            mark: "S",
            skin: &s.skin,
            theme: &s.theme,
            actor,
            nav: vec![
                ("nav-home", "/".into(), "Home"),
                ("nav-payments", "/payments".into(), "Payments"),
                ("nav-products", "/products".into(), "Product catalog"),
                ("nav-links", "/payment-links".into(), "Payment links"),
                ("nav-balance", "/balance".into(), "Balances"),
                ("nav-disputes", "/disputes".into(), "Disputes"),
                ("nav-webhooks", "/webhooks".into(), "Developers"),
            ],
        })
    }
    fn head(title: &str, sub: &str) -> Html {
        div("head").child(
            div("")
                .child(el("h1").id("title").text(title))
                .child(el("p").class("sub").text(sub)),
        )
    }
    pub(crate) fn onboarding(s: &PaymentsState, actor: &str) -> Result<HttpResponse> {
        Self::shell(s, actor).page(
            "Activate payments",
            "nav-home",
            vec![
                Self::head(
                    "Activate payments",
                    "Tell us about your business to start accepting card payments.",
                ),
                div("card").child(
                    form("account", "/account", "post")
                        .child(field("account-name", "name", "Business name", ""))
                        .child(field_hint(
                            "account-website",
                            "website",
                            "Website",
                            "",
                            "Where customers return after paying",
                        ))
                        .child(field_hint(
                            "account-team",
                            "team",
                            "Team members",
                            "",
                            "Usernames who may use this account, separated by commas",
                        ))
                        .child(button("account-submit", "Activate account")),
                ),
            ],
        )
    }
    fn payments_table(s: &PaymentsState, payments: &[&Payment]) -> Html {
        if payments.is_empty() {
            return el("p")
                .id("payments-empty")
                .class("empty")
                .text("No payments yet.");
        }
        el("table")
            .id("payments")
            .child(
                el("tr")
                    .child(el("th").text("Payment"))
                    .child(el("th").class("num").text("Amount"))
                    .child(el("th").text("Description"))
                    .child(el("th").text("Customer"))
                    .child(el("th").text("Source")),
            )
            .each(payments, |p| {
                el("tr")
                    .child(el("td").child(link(
                        &format!("payment-{}", p.id),
                        format!("/payments/{}", p.id),
                        p.id.as_str(),
                    )))
                    .child(el("td").class("num").text(money(p.amount_cents)))
                    .child(el("td").text(format!("{} × {}", p.quantity, p.description)))
                    .child(el("td").text(p.email.as_str()))
                    .child(
                        el("td").text(
                            p.metadata
                                .get("utm_source")
                                .map(|u| {
                                    format!(
                                        "{u}{}",
                                        p.metadata
                                            .get("utm_campaign")
                                            .map(|c| format!(" / {c}"))
                                            .unwrap_or_default()
                                    )
                                })
                                .unwrap_or_else(|| "Direct".into()),
                        ),
                    )
            })
            .attr("data-brand", s.brand.as_str())
    }
    fn home(s: &PaymentsState, actor: &str) -> Result<HttpResponse> {
        let Some(a) = s.account_of(actor) else {
            return Self::onboarding(s, actor);
        };
        let payments = s.payments_of(&a.id);
        Self::shell(s, actor).page(
            "Home",
            "nav-home",
            vec![
                Self::head(&a.name, &format!("Account {} · {}", a.id, a.website)),
                div("stats")
                    .child(stat(
                        "balance",
                        "Balance",
                        crate::acquiring::signed(a.balance_cents),
                    ))
                    .child(stat("gross", "Gross volume", money(a.gross_cents)))
                    .child(stat("count", "Payments", payments.len().to_string()))
                    .child(stat("fees", "Fees", money(a.fees_cents))),
                div("card")
                    .child(el("h2").text("Recent payments"))
                    .child(Self::payments_table(
                        s,
                        &payments.into_iter().take(10).collect::<Vec<_>>(),
                    )),
            ],
        )
    }
    fn payments(s: &PaymentsState, actor: &str) -> Result<HttpResponse> {
        let Some(a) = s.account_of(actor) else {
            return Self::onboarding(s, actor);
        };
        let payments = s.payments_of(&a.id);
        Self::shell(s, actor).page(
            "Payments",
            "nav-payments",
            vec![
                Self::head("Payments", &format!("{} succeeded", payments.len())),
                div("card").child(Self::payments_table(s, &payments)),
            ],
        )
    }
    fn payment(s: &PaymentsState, actor: &str, id: &str) -> Result<HttpResponse> {
        let shell = Self::shell(s, actor);
        let Some(p) = s
            .payments
            .get(id)
            .filter(|p| s.account_of(actor).is_some_and(|a| a.id == p.account))
        else {
            let mut r = shell.refused(&format!("There is no payment {id}."), "/payments")?;
            r.status = 404;
            return Ok(r);
        };
        shell.page(
            &p.id,
            "nav-payments",
            vec![
                Self::head(
                    &money(p.amount_cents),
                    &format!("Payment {} · {}", p.id, p.status),
                ),
                div("card")
                    .id("payment-facts")
                    .child(
                        el("p")
                            .id("payment-description")
                            .text(format!("{} × {}", p.quantity, p.description)),
                    )
                    .child(
                        el("p")
                            .id("payment-customer")
                            .text(format!("Customer: {} <{}>", p.name, p.email)),
                    )
                    .child(
                        el("p")
                            .id("payment-card")
                            .text(format!("Card ending {}", p.card_last4)),
                    )
                    .child(el("p").id("payment-fee").text(format!(
                        "Fee {} · Net {}",
                        money(p.fee_cents),
                        money(p.net_cents)
                    )))
                    .child(
                        el("ul")
                            .id("payment-metadata")
                            .class("list")
                            .each(&p.metadata, |(k, v)| {
                                el("li").child(span("mono").text(format!("{k} = {v}")))
                            }),
                    ),
                crate::acquiring::payment_actions(s, p),
            ],
        )
    }
    fn products(s: &PaymentsState, actor: &str) -> Result<HttpResponse> {
        let Some(a) = s.account_of(actor) else {
            return Self::onboarding(s, actor);
        };
        let products: Vec<&Product> = s.products.values().filter(|p| p.account == a.id).collect();
        Self::shell(s, actor).page(
            "Product catalog",
            "nav-products",
            vec![
                Self::head("Product catalog", "What you sell, and its price"),
                div("cols")
                    .child(div("card").child(el("h2").text("Products")).child(
                        if products.is_empty() {
                            el("p")
                                .id("products-empty")
                                .class("empty")
                                .text("No products yet.")
                        } else {
                            el("ul").id("products").class("list").each(products, |p| {
                                el("li")
                                    .child(link(
                                        &format!("product-{}", p.id),
                                        format!("/products/{}", p.id),
                                        p.name.as_str(),
                                    ))
                                    .child(span("").text(money(p.price_cents)))
                            })
                        },
                    ))
                    .child(
                        div("card").child(el("h2").text("Add a product")).child(
                            form("product", "/products", "post")
                                .child(field("product-name", "name", "Name", ""))
                                .child(field(
                                    "product-description",
                                    "description",
                                    "Description",
                                    "",
                                ))
                                .child(field_hint(
                                    "product-price",
                                    "price",
                                    "Price (USD)",
                                    "",
                                    "One-time price, such as 49.00",
                                ))
                                .child(button("product-submit", "Add product")),
                        ),
                    ),
            ],
        )
    }
    fn product(s: &PaymentsState, actor: &str, id: &str) -> Result<HttpResponse> {
        let shell = Self::shell(s, actor);
        let Some(p) = s
            .products
            .get(id)
            .filter(|p| s.account_of(actor).is_some_and(|a| a.id == p.account))
        else {
            let mut r = shell.refused(&format!("There is no product {id}."), "/products")?;
            r.status = 404;
            return Ok(r);
        };
        let links: Vec<&PaymentLink> = s.links.values().filter(|l| l.product == p.id).collect();
        shell.page(
            &p.name,
            "nav-products",
            vec![
                Self::head(&p.name, &format!("{} · {}", money(p.price_cents), p.id)),
                div("card")
                    .child(el("p").id("product-text").text(p.description.as_str()))
                    .child(el("h2").text("Payment links"))
                    .child(el("ul").id("product-links").class("list").each(links, |l| {
                        el("li").child(link(
                            &format!("link-{}", l.code),
                            format!("/payment-links/{}", l.code),
                            checkout_url(s, &l.code),
                        ))
                    }))
                    .child(
                        form("create-link", "/payment-links", "post")
                            .child(hidden("product", &p.id))
                            .child(button("create-link-submit", "Create payment link")),
                    ),
            ],
        )
    }
    fn links(s: &PaymentsState, actor: &str) -> Result<HttpResponse> {
        let Some(a) = s.account_of(actor) else {
            return Self::onboarding(s, actor);
        };
        let links: Vec<&PaymentLink> = s.links.values().filter(|l| l.account == a.id).collect();
        Self::shell(s, actor).page(
            "Payment links",
            "nav-links",
            vec![
                Self::head(
                    "Payment links",
                    "Share a link and get paid; create one from a product",
                ),
                div("card").child(if links.is_empty() {
                    el("p")
                        .id("links-empty")
                        .class("empty")
                        .text("No payment links yet.")
                } else {
                    el("ul").id("links").class("list").each(links, |l| {
                        let name = s
                            .products
                            .get(&l.product)
                            .map(|p| p.name.as_str())
                            .unwrap_or("");
                        el("li")
                            .child(link(
                                &format!("link-{}", l.code),
                                format!("/payment-links/{}", l.code),
                                name,
                            ))
                            .child(span("mono").text(checkout_url(s, &l.code)))
                    })
                }),
            ],
        )
    }
    fn link_page(s: &PaymentsState, actor: &str, code: &str) -> Result<HttpResponse> {
        let shell = Self::shell(s, actor);
        let Some(l) = s
            .links
            .get(code)
            .filter(|l| s.account_of(actor).is_some_and(|a| a.id == l.account))
        else {
            let mut r = shell.refused(
                &format!("There is no payment link {code}."),
                "/payment-links",
            )?;
            r.status = 404;
            return Ok(r);
        };
        let p = s.products.get(&l.product);
        let paid = s.payments.values().filter(|x| x.link == l.code).count();
        shell.page(
            "Payment link",
            "nav-links",
            vec![
                Self::head(
                    p.map(|p| p.name.as_str()).unwrap_or("Payment link"),
                    &format!("{} · {paid} payment(s)", p.map(|p| money(p.price_cents)).unwrap_or_default()),
                ),
                div("card")
                    .child(el("h2").text("Share this link"))
                    .child(el("p").child(link("link-url", checkout_url(s, &l.code), checkout_url(s, &l.code)).class("big-link mono")))
                    .child(el("p").class("muted").text(
                        "Anything after ? that starts utm_ (and xclid, gclid, client_reference_id) is saved on the payment.",
                    )),
            ],
        )
    }
    fn webhooks(s: &PaymentsState, actor: &str) -> Result<HttpResponse> {
        let Some(a) = s.account_of(actor) else {
            return Self::onboarding(s, actor);
        };
        let hooks: Vec<&Webhook> = s.webhooks.values().filter(|w| w.account == a.id).collect();
        let mut deliveries: Vec<&Delivery> = s
            .deliveries
            .values()
            .filter(|d| hooks.iter().any(|w| w.id == d.webhook))
            .collect();
        deliveries.sort_by(|x, y| y.tick.cmp(&x.tick).then_with(|| y.id.cmp(&x.id)));
        Self::shell(s, actor).page(
            "Webhooks",
            "nav-webhooks",
            vec![
                Self::head(
                    "Webhooks",
                    "Send checkout.session.completed to your endpoints",
                ),
                div("cols")
                    .child(
                        div("")
                            .child(div("card").child(el("h2").text("Endpoints")).child(
                                if hooks.is_empty() {
                                    el("p")
                                        .id("webhooks-empty")
                                        .class("empty")
                                        .text("No endpoints yet.")
                                } else {
                                    el("ul").id("webhooks").class("list").each(hooks, |w| {
                                        el("li").child(
                                            span("mono")
                                                .id(format!("webhook-{}", w.id))
                                                .text(w.url.as_str()),
                                        )
                                    })
                                },
                            ))
                            .child(div("card").child(el("h2").text("Recent deliveries")).child(
                                el("ul").id("deliveries").class("list").each(
                                    deliveries.into_iter().take(20),
                                    |d| {
                                        el("li")
                                            .child(span("mono").text(format!(
                                                "{} · {} → {}",
                                                d.id, d.payment, d.url
                                            )))
                                            .child(
                                                span(match d.status.as_str() {
                                                    "delivered" => "badge good",
                                                    "pending" => "badge warn",
                                                    _ => "badge bad",
                                                })
                                                .text(if d.code == 0 {
                                                    d.status.clone()
                                                } else {
                                                    format!("{} {}", d.status, d.code)
                                                }),
                                            )
                                    },
                                ),
                            )),
                    )
                    .child(
                        div("card").child(el("h2").text("Add an endpoint")).child(
                            form("webhook", "/webhooks", "post")
                                .child(field("webhook-url", "url", "Endpoint URL", ""))
                                .child(button("webhook-submit", "Add endpoint")),
                        ),
                    ),
            ],
        )
    }

    fn checkout(
        s: &PaymentsState,
        actor: &str,
        r: &HttpRequest,
        code: &str,
    ) -> Result<HttpResponse> {
        let shell = Shell(cw_service_common::desk::Shell {
            nav: vec![],
            skin: "checkout",
            ..Self::shell(s, actor).0
        });
        let Some((l, p, a)) = s.links.get(code).filter(|l| l.active).and_then(|l| {
            let p = s.products.get(&l.product)?;
            let a = s.accounts.get(&l.account)?;
            Some((l, p, a))
        }) else {
            let mut r = shell.refused("This payment link is not active.", "/")?;
            r.status = 404;
            return Ok(r);
        };
        let mut pay = form("pay", format!("/{}", l.code), "post")
            .child(field("pay-email", "email", "Email", ""))
            .child(field("pay-card", "card", "Card number", ""))
            .child(
                div("row")
                    .child(field("pay-exp", "expiry", "Expiry (MM / YY)", ""))
                    .child(field("pay-cvc", "cvc", "CVC", "")),
            )
            .child(field("pay-name", "name", "Name on card", ""))
            .child(field("pay-qty", "quantity", "Quantity", "1"));
        for key in TRACKED {
            if let Some(v) = web::query(r, key).filter(|v| !v.is_empty()) {
                pay = pay.child(hidden(key, &v));
            }
        }
        pay = pay.child(button(
            "pay-submit",
            format!("Pay {}", money(p.price_cents)),
        ));
        shell.page(
            &format!("Pay {}", a.name),
            "",
            vec![div("checkout")
                .child(
                    div("")
                        .child(
                            el("p")
                                .id("merchant")
                                .class("merchant")
                                .text(a.name.as_str()),
                        )
                        .child(el("h1").id("product-name").text(p.name.as_str()))
                        .child(
                            el("p")
                                .id("price")
                                .class("price")
                                .text(money(p.price_cents)),
                        )
                        .child(
                            el("p")
                                .id("product-description")
                                .class("muted")
                                .text(p.description.as_str()),
                        ),
                )
                .child(div("pay-card").child(pay))],
        )
    }
    fn receipt(s: &PaymentsState, actor: &str, id: &str) -> Result<HttpResponse> {
        let shell = Shell(cw_service_common::desk::Shell {
            nav: vec![],
            skin: "checkout",
            ..Self::shell(s, actor).0
        });
        let Some(p) = s.payments.get(id).filter(|p| p.customer == actor) else {
            let mut r = shell.refused("There is no such receipt.", "/")?;
            r.status = 404;
            return Ok(r);
        };
        let a = s.accounts.get(&p.account);
        if p.status == "processing" {
            let page = shell.page(
                "Processing your payment",
                "",
                vec![div("paid")
                    .id("receipt")
                    .child(
                        el("h1")
                            .id("receipt-title")
                            .text("Processing your payment…"),
                    )
                    .child(
                        el("p")
                            .id("receipt-amount")
                            .class("price")
                            .text(money(p.amount_cents)),
                    )
                    .child(
                        el("p")
                            .class("muted")
                            .text("Your bank is approving the charge."),
                    )],
            )?;
            return Ok(kit::refreshing(page, 1, &format!("/receipts/{}", p.id)));
        }
        if p.status == "failed" {
            return shell.page(
                "Payment declined",
                "",
                vec![div("paid")
                    .id("receipt")
                    .child(el("h1").id("receipt-title").text("Your card was declined"))
                    .child(
                        el("p")
                            .id("receipt-decline")
                            .text(format!("{} ({})", p.outcome, p.decline_code)),
                    )
                    .maybe(s.links.get(&p.link).map(|l| {
                        el("p").child(link(
                            "receipt-retry",
                            format!("/{}", l.code),
                            "Try another card",
                        ))
                    }))],
            );
        }
        shell.page(
            "Thanks for your payment",
            "",
            vec![div("paid")
                .id("receipt")
                .child(span("tick").attr("aria-hidden", "true").text("✓"))
                .child(el("h1").id("receipt-title").text("Thanks for your payment"))
                .child(
                    el("p")
                        .id("receipt-amount")
                        .class("price")
                        .text(money(p.amount_cents)),
                )
                .child(el("p").id("receipt-for").text(format!(
                    "{} × {} from {}",
                    p.quantity,
                    p.description,
                    a.map(|a| a.name.as_str()).unwrap_or("")
                )))
                .child(
                    el("p")
                        .id("receipt-id")
                        .class("muted mono")
                        .text(format!("Receipt {}", p.id)),
                )
                .maybe(a.filter(|a| !a.website.is_empty()).map(|a| {
                    el("p").child(link(
                        "receipt-back",
                        a.website.as_str(),
                        format!("Back to {}", a.name),
                    ))
                }))],
        )
    }
}

fn checkout_url(s: &PaymentsState, code: &str) -> String {
    format!(
        "https://{}/{code}",
        s.checkout
            .first()
            .map(String::as_str)
            .unwrap_or("buy.example")
    )
}

impl Service for PaymentsService {
    fn kind(&self) -> &str {
        "payments"
    }
    fn initialize(&self, initial: Value, _: &ServiceContext) -> Result<Value> {
        let gated = web::shape(
            initial,
            &[
                "theme",
                "accounts",
                "products",
                "links",
                "payments",
                "webhooks",
                "deliveries",
            ],
            &["checkout"],
        )?;
        web::theme(&gated)?;
        let explicit_fee = gated.get("fee_bps").is_some();
        let mut s: PaymentsState = web::load(&gated)?;
        if s.brand.is_empty() {
            s.brand = "Payments".into();
        }
        if s.skin.is_empty() {
            s.skin = kit::slug(&s.brand);
        }
        if !explicit_fee {
            s.fee_bps = 290;
            s.fee_fixed_cents = 30;
        }
        Ok(serde_json::to_value(s)?)
    }
    /// The card network, the ACH operator and the issuing banks are whichever the world runs.
    fn initialize_in(
        &self,
        initial: Value,
        context: &ServiceContext,
        world: &[cw_protocol::ServiceDefinition],
    ) -> Result<Value> {
        let state = self.initialize(initial, context)?;
        let mut s: PaymentsState = web::load(&state)?;
        s.connect(&context.instance, world);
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
        let done = |response: HttpResponse| {
            Ok(ServiceTransition {
                response,
                effects: vec![],
            })
        };
        let mut s: PaymentsState = web::load(state)?;
        let actor = c.actor.as_str();
        let path = web::path(r);
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let checkout =
            s.checkout.iter().any(|h| *h == kit::host(r)) && !DASHBOARD.contains(&parts[0]);
        if !checkout {
            if let Some(t) = crate::acquiring::handle(state, c, r)? {
                return Ok(t);
            }
        }
        if checkout {
            return match (r.method.as_str(), parts.as_slice()) {
                ("GET", ["receipts", id]) => done(Self::receipt(&s, actor, id)?),
                ("GET", [code]) if !code.is_empty() => done(Self::checkout(&s, actor, r, code)?),
                ("POST", [code]) => {
                    let b = web::body(r)?;
                    let text = |k: &str| web::text(&b, k);
                    let quantity = match text("quantity").trim() {
                        "" => 1,
                        q => q.parse().unwrap_or(0),
                    };
                    let metadata: BTreeMap<String, String> = TRACKED
                        .iter()
                        .filter_map(|k| {
                            let v = text(k);
                            (!v.is_empty()).then(|| ((*k).to_owned(), v))
                        })
                        .collect();
                    let card = Card {
                        email: &text("email"),
                        name: &text("name"),
                        number: &text("card"),
                        expiry: &text("expiry"),
                        cvc: &text("cvc"),
                        quantity,
                    };
                    match s.pay(actor, code, &card, metadata, c.tick) {
                        Ok((id, effects)) => {
                            web::save(state, &s)?;
                            let response = if submitted(r) {
                                see_other(&format!("/receipts/{id}"))
                            } else {
                                HttpResponse::json(200, &s.payments[&id])?
                            };
                            Ok(ServiceTransition { response, effects })
                        }
                        Err(e) => {
                            let shell = Shell(cw_service_common::desk::Shell {
                                nav: vec![],
                                skin: "checkout",
                                ..Self::shell(&s, actor).0
                            });
                            done(kit::refuse(&shell, r, &e, &format!("/{code}"))?)
                        }
                    }
                }
                _ => done(web::error(404, "route not found")?),
            };
        }
        if r.method == "GET" {
            let account = s.account_of(actor);
            return done(match parts.as_slice() {
                [""] => Self::home(&s, actor)?,
                ["payments"] => Self::payments(&s, actor)?,
                ["payments", id] => Self::payment(&s, actor, id)?,
                ["products"] => Self::products(&s, actor)?,
                ["products", id] => Self::product(&s, actor, id)?,
                ["payment-links"] => Self::links(&s, actor)?,
                ["payment-links", code] => Self::link_page(&s, actor, code)?,
                ["webhooks"] => Self::webhooks(&s, actor)?,
                ["api", "account"] => HttpResponse::json(200, &account)?,
                ["api", "payments"] => HttpResponse::json(
                    200,
                    &account.map(|a| s.payments_of(&a.id)).unwrap_or_default(),
                )?,
                _ => web::error(404, "route not found")?,
            });
        }
        if r.method != "POST" {
            return done(web::error(405, "method not allowed")?);
        }
        let b = web::body(r)?;
        let text = |k: &str| web::text(&b, k);
        let outcome: std::result::Result<(Value, String), String> = match parts.as_slice() {
            ["account"] => s
                .create_account(
                    actor,
                    &text("name"),
                    &text("website"),
                    &text("team"),
                    c.tick,
                )
                .map(|id| (json!({"account": id}), "/".into())),
            ["products"] => s
                .create_product(
                    actor,
                    &text("name"),
                    &text("description"),
                    &text("price"),
                    c.tick,
                )
                .map(|id| (json!({"product": id}), format!("/products/{id}"))),
            ["payment-links"] => s.create_link(actor, &text("product"), c.tick).map(|code| {
                (
                    json!({"code": code, "url": checkout_url(&s, &code)}),
                    format!("/payment-links/{code}"),
                )
            }),
            ["webhooks"] => s
                .add_webhook(actor, &text("url"), c.tick)
                .map(|id| (json!({"webhook": id}), "/webhooks".into())),
            _ => return done(web::error(404, "route not found")?),
        };
        match outcome {
            Ok((value, next)) => {
                web::save(state, &s)?;
                done(if submitted(r) {
                    see_other(&next)
                } else {
                    HttpResponse::json(200, &value)?
                })
            }
            Err(e) => done(kit::refuse(&Self::shell(&s, actor), r, &e, &path)?),
        }
    }
    fn on_effect(
        &self,
        state: &mut Value,
        _c: &ServiceContext,
        token: &str,
        result: &ServiceEffectResult,
    ) -> Result<Vec<ServiceEffect>> {
        if let Some(effects) = crate::acquiring::on_effect(state, _c, token, result)? {
            return Ok(effects);
        }
        let Some(event) = token.strip_prefix("delivery:") else {
            return Ok(vec![]);
        };
        let mut s: PaymentsState = web::load(state)?;
        if let Some(d) = s.deliveries.get_mut(event) {
            match result {
                ServiceEffectResult::Http {
                    result: Ok(response),
                } => {
                    d.code = response.status;
                    d.status = if (200..300).contains(&response.status) {
                        "delivered"
                    } else {
                        "failed"
                    }
                    .into();
                }
                _ => d.status = "failed".into(),
            }
        }
        web::save(state, &s)?;
        Ok(vec![])
    }
}
