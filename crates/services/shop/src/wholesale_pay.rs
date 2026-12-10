//! Money on the wholesale marketplace. The site never marks anything paid by itself: a
//! payment is asked for, and it is paid when the simulated rails say the money moved.
//!
//! - **Wire transfer (T/T)**: the buyer sends a wire from their own bank to the site's
//!   client-funds account, with the payment's code in the memo. The site reads its
//!   account's incoming wires at the bank (as itself, under its agreement with the bank)
//!   and matches each to the payment it names.
//! - **Card**: the site is an acquirer on the card network. It asks the network to
//!   authorize the card; the issuing bank answers through the network; an approved
//!   payment is captured and clears at the network's cut-off. The card number is passed
//!   on and never kept: a payment remembers the last four digits.
//! - **Wallet (PayPal)**: the buyer sends the amount to the site's wallet account from
//!   their own wallet, and the site reads its wallet's feed.
//! - **Pay Later**: the site pays the store for the buyer, who owes the site until the
//!   due date and repays by one of the three ways above.
//!
//! Refunds go back the way the money came (a wire back to the sender, a refund on the
//! card network, a wallet payment back), and a store is paid from the client-funds
//! account by ACH to the bank account it named, less the site's fee.
//!
//! Pages: `/payment/checkout` (`bill`, `bill-amount`, `pay-wire`, `pay-card` with
//! `card-number`, `card-expiry`, `card-cvc`, `card-name`; `pay-wallet`, `pay-later`,
//! `coupon-<id>`, `no-method`) and `/payment/<id>` (`lead`, `pay-status`, `pay-amount`,
//! `pay-for`, `wire-beneficiary`, `wire-bank`, `wire-routing`, `wire-account`,
//! `wire-amount`, `wire-memo`, `wallet-go`, `check`, `claim` with `claim-reference`,
//! `cancel`, `retry`, `to-order`, `leg-<n>`).
use crate::wholesale::{date, stamp, Params, CLOSED, UNPAID};
use crate::wholesale_trade::{BALANCE, FULL, INITIAL};
use crate::wholesale_view::WView;
use crate::{money, ShopState};
use cw_finance_rails::{AuthRequest, AuthResult, Clearing};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::{ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_common as web;
use cw_service_common::civil::{DAY_US, HOUR_US, MINUTE_US};
use cw_service_common::html::{button, div, el, form, hidden, href, label, span, text_input, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const WIRE: &str = "wire";
pub(crate) const CARD: &str = "card";
pub(crate) const WALLET: &str = "paypal";
pub(crate) const TERMS: &str = "terms";
pub(crate) const ACH: &str = "ach";
pub(crate) const APPLE: &str = "applepay";
pub(crate) const GOOGLE: &str = "googlepay";
pub(crate) const KLARNA: &str = "klarna";
pub(crate) const AFTERPAY: &str = "afterpay";
pub(crate) const IDEAL: &str = "ideal";
pub(crate) const SOFORT: &str = "sofort";
pub(crate) const TRUSTLY: &str = "trustly";
pub(crate) const SEPA: &str = "sepa";
/// A bank debit that was counted as paid is still watched this long: the payer's bank may
/// send it back as unauthorized for sixty days.
const ACH_WATCH: u64 = 60 * DAY_US;
/// How money for a method reaches the site: the rail its incoming payments are read on.
pub(crate) fn rail_of(method: &str) -> &'static str {
    match method {
        WIRE => "wire",
        WALLET => "paypal",
        KLARNA | AFTERPAY => "achcredit",
        IDEAL | SOFORT | TRUSTLY | SEPA => "sepa",
        _ => "",
    }
}
/// A buy-now-pay-later provider: it pays the site in full and collects from the buyer.
pub(crate) fn pays_later(method: &str) -> bool {
    rail_of(method) == "achcredit"
}
/// A European bank transfer, paid in euro to the site's euro account.
pub(crate) fn in_euro(method: &str) -> bool {
    rail_of(method) == "sepa"
}
/// A bank debit counts as paid this long after it settled: a debit the payer's bank
/// sends back (no funds, no such account) returns within two banking days.
const ACH_HOLD: u64 = 3 * DAY_US;
/// Whether the method is a card held in a device wallet, which the network knows by a
/// token and the site never sees.
pub(crate) fn tokenized(method: &str) -> bool {
    method == APPLE || method == GOOGLE
}
fn wallet_key(method: &str) -> &'static str {
    if method == APPLE {
        "apple"
    } else {
        "google"
    }
}
/// A payment's life: `awaiting` (the buyer is to send it), `processing` (the card network
/// is asking the bank), then `paid`, `failed`, `cancelled` or `expired`.
pub(crate) const AWAITING: &str = "awaiting";
pub(crate) const PROCESSING: &str = "processing";
pub(crate) const PAID: &str = "paid";
pub(crate) const FAILED: &str = "failed";
/// A wire or a wallet payment nobody sent is given up after this long.
const EXPIRES_AFTER: u64 = 10 * DAY_US;
/// The most of a method's fee that goes back with a refund, an order.
const FEE_REFUND_CAP: u64 = 5_000;

/// Another institution on the simulated rails, and the node its messages come from.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RailPeer {
    pub host: String,
    pub node: String,
}
/// An account of the site's at a bank or a wallet.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RailAccount {
    pub host: String,
    /// The account's id at that institution, and what others address it by.
    pub account: String,
    pub routing: String,
    pub number: String,
    pub holder: String,
    /// The institution's name, as the payment instructions print it.
    pub bank: String,
}
/// How the site reaches the simulated money rails. Empty in a seed that has none: the
/// pages then offer no way to pay.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Rails {
    /// The host the card network knows this acquirer by, and the name on statements.
    pub host: String,
    pub merchant: String,
    /// The client-funds account wires arrive in and stores are paid from.
    pub bank: RailAccount,
    pub wallet: RailAccount,
    pub cardnet: RailPeer,
    /// What the buyer pays on top, by method; and the share of an order the site keeps
    /// when it pays the store.
    pub card_fee_bps: u64,
    pub wallet_fee_bps: u64,
    pub wire_fee_cents: u64,
    pub supplier_fee_bps: u64,
    /// Online bank payment: whether the site's agreement with its bank covers collecting
    /// by ACH debit, and the flat fee the buyer pays for it. Device wallets (Apple Pay,
    /// Google Pay): whether the site takes them; they cost what a card costs.
    #[serde(skip_serializing_if = "crate::off")]
    pub ach_debits: bool,
    #[serde(skip_serializing_if = "crate::zero")]
    pub ach_fee_bps: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub ach_fee_cap_cents: u64,
    /// The most one payment may be, by card or device wallet and by bank debit; 0 is
    /// no limit.
    #[serde(skip_serializing_if = "crate::zero")]
    pub card_limit_cents: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub ach_limit_cents: u64,
    #[serde(skip_serializing_if = "crate::off")]
    pub device_wallets: bool,
    /// European bank transfers: the site's euro account (`number` is its IBAN), euro cents
    /// to a hundred US dollars (`9200` is 0.92 euro a dollar), the flat fee and the most a
    /// transfer may be (Sofort has its own, lower), and where each pay-by-bank brand
    /// answers (`ideal` -> `ideal.nl`).
    #[serde(skip_serializing_if = "crate::is_default")]
    pub euro: RailAccount,
    #[serde(skip_serializing_if = "crate::zero")]
    pub eur_rate: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub transfer_fee_cents: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub transfer_limit_cents: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub sofort_limit_cents: u64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub transfer_hosts: BTreeMap<String, String>,
    /// Buy now, pay later: the providers the site takes, by method (`klarna`, `afterpay`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub later: BTreeMap<String, LaterProvider>,
    /// Incoming money already matched, so no wire is counted twice.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub seen: BTreeSet<String>,
    /// Incoming money that named no payment, by its reference.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub unmatched: BTreeMap<String, Incoming>,
    #[serde(skip_serializing_if = "crate::zero")]
    pub next: u64,
    /// A timer to read the accounts again is set.
    #[serde(skip_serializing_if = "crate::off")]
    pub polling: bool,
    /// The daily timer that looks again at bank debits already counted is set.
    #[serde(skip_serializing_if = "crate::off")]
    pub watching: bool,
}
/// A buy-now-pay-later provider as the site knows it: where its checkout is, what it calls
/// this merchant, the bank account refunds are sent back to, and the most it finances.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LaterProvider {
    pub host: String,
    pub name: String,
    pub merchant: String,
    pub routing: String,
    pub account_number: String,
    pub holder: String,
    pub limit_cents: u64,
}
/// Money that reached one of the site's accounts.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Incoming {
    /// `wire` or `paypal`.
    pub rail: String,
    pub reference: String,
    pub amount_cents: u64,
    pub memo: String,
    pub sender_name: String,
    pub sender_routing: String,
    pub sender_account: String,
    pub tick: u64,
}
/// One payment the site asked for.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Payment {
    pub id: String,
    /// What it pays: an order, a freight order, or a store's membership.
    pub order: String,
    pub freight: String,
    pub membership: String,
    /// `initial`, `balance`, `full`, `duties`, `inspection`, `repay`, `freight`,
    /// `membership`.
    pub purpose: String,
    pub payer: String,
    pub amount_cents: u64,
    /// The site's charge for the method, on top of the amount.
    pub fee_cents: u64,
    pub method: String,
    pub status: String,
    pub created: u64,
    pub paid: u64,
    /// What the buyer writes in a wire's or a wallet payment's memo.
    pub code: String,
    /// What has arrived so far, for a wire or a wallet payment.
    pub received_cents: u64,
    /// The rail's own reference: a wire's IMAD, the card network's reference, the
    /// wallet's.
    pub reference: String,
    pub last4: String,
    pub auth_code: String,
    /// Why it failed, in the issuer's or the site's words.
    pub decline: String,
    /// Who sent it, so a refund can go back.
    pub sender_name: String,
    pub sender_routing: String,
    pub sender_account: String,
    pub refunded_cents: u64,
    pub refunds: Vec<RefundLeg>,
    /// When the card network settled it, as it said (`2026-09-18`); a chargeback's state.
    pub settled_on: String,
    pub chargeback: String,
    /// A bank debit: when the money counts as arrived (the end of the return window).
    #[serde(skip_serializing_if = "crate::zero")]
    pub funds_at: u64,
    /// A European transfer: what is to be sent and what has arrived, in euro cents.
    #[serde(skip_serializing_if = "crate::zero")]
    pub euro_cents: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub euro_received_cents: u64,
    /// How much of the method's fee went back with refunds.
    #[serde(skip_serializing_if = "crate::zero")]
    pub fee_refunded_cents: u64,
}
/// One refund of one payment, back the way it came.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RefundLeg {
    pub amount_cents: u64,
    pub tick: u64,
    /// `processing`, `done` or `failed`.
    pub status: String,
    pub reference: String,
    pub why: String,
    /// The part of the method's fee that went back with it.
    #[serde(skip_serializing_if = "crate::zero")]
    pub fee_cents: u64,
}
impl Payment {
    pub fn settled(&self) -> bool {
        self.status == PAID
    }
    pub fn open(&self) -> bool {
        self.status == AWAITING || self.status == PROCESSING
    }
    /// Whether it pays for the goods of an order (and so counts toward its price).
    pub fn for_goods(&self) -> bool {
        matches!(self.purpose.as_str(), INITIAL | BALANCE | FULL | "returned")
    }
    /// What the buyer sends: the amount and the method's fee.
    pub fn charge_cents(&self) -> u64 {
        self.amount_cents + self.fee_cents
    }
    /// `by wire transfer`, `with a card ending 1124`: how it was paid, for a history line.
    pub fn method_words(&self) -> String {
        match self.method.as_str() {
            WIRE => "by wire transfer".into(),
            CARD if self.last4.is_empty() => "by card".into(),
            CARD => format!("with a card ending {}", self.last4),
            WALLET => "with PayPal".into(),
            TERMS => "on Pay Later".into(),
            ACH => "by online bank payment".into(),
            KLARNA => "with Klarna".into(),
            AFTERPAY => "with Afterpay".into(),
            IDEAL => "by iDEAL".into(),
            SOFORT => "by Sofort".into(),
            TRUSTLY => "by Trustly".into(),
            SEPA => "by SEPA bank transfer".into(),
            APPLE => "with Apple Pay".into(),
            GOOGLE => "with Google Pay".into(),
            other => format!("by {other}"),
        }
    }
    pub(crate) fn method_name(&self) -> &'static str {
        match self.method.as_str() {
            WIRE => "Wire transfer (T/T)",
            CARD => "Credit or debit card",
            WALLET => "PayPal",
            TERMS => "Pay Later",
            ACH => "Online bank payment",
            KLARNA => "Klarna",
            AFTERPAY => "Afterpay",
            IDEAL => "iDEAL",
            SOFORT => "Sofort",
            TRUSTLY => "Trustly",
            SEPA => "SEPA bank transfer",
            APPLE => "Apple Pay",
            GOOGLE => "Google Pay",
            _ => "Payment",
        }
    }
    pub(crate) fn purpose_words(&self) -> String {
        let what = match self.purpose.as_str() {
            INITIAL => "Initial payment",
            BALANCE => "Balance payment",
            FULL => "Payment",
            "duties" => "Import duties and taxes",
            "inspection" => "Inspection service",
            "repay" => "Pay Later repayment",
            "returned" => "Payment again after a returned bank debit",
            "freight" => "Freight",
            "membership" => "Gold Supplier membership",
            other => other,
        };
        if !self.order.is_empty() {
            format!("{what}, order {}", self.order)
        } else if !self.freight.is_empty() {
            format!("{what}, freight order {}", self.freight)
        } else {
            what.to_owned()
        }
    }
}
/// The card a buyer typed. It lives for one request.
#[derive(Clone, Debug, Default)]
pub(crate) struct CardInput {
    pub number: String,
    pub expiry: String,
    pub cvc: String,
    /// For an online bank payment: the account the buyer lets the site debit.
    pub routing: String,
    pub account: String,
    pub holder: String,
}
impl CardInput {
    pub(crate) fn read(b: &Value) -> Self {
        let text = |k: &str| web::text(b, k);
        CardInput {
            number: text("card"),
            expiry: text("expiry"),
            cvc: text("cvc"),
            routing: text("routing"),
            account: text("account_number"),
            holder: text("holder"),
        }
    }
}
/// What is to be paid: the thing, the purpose and the amount now owed on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Bill {
    pub order: String,
    pub freight: String,
    pub membership: String,
    pub purpose: String,
    pub amount_cents: u64,
    pub title: String,
}

/// Euro cents as the pages print them: `€1,084.90` is written `€1084.90` here, as dollars are.
pub(crate) fn euro_money(cents: u64) -> String {
    format!("€{}.{:02}", cents / 100, cents % 100)
}
fn post_json(url: String, body: &impl Serialize) -> HttpRequest {
    let mut r = HttpRequest::get(url);
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(body).unwrap_or_default();
    r
}
fn text_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().into()
}
fn cents_of(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_i64).unwrap_or(0).max(0) as u64
}

impl Rails {
    pub(crate) fn takes(&self, method: &str) -> bool {
        match method {
            WIRE => !self.bank.host.is_empty() && !self.bank.number.is_empty(),
            CARD => !self.cardnet.host.is_empty() && !self.host.is_empty(),
            WALLET => !self.wallet.host.is_empty() && !self.wallet.number.is_empty(),
            ACH => self.ach_debits && !self.bank.host.is_empty(),
            KLARNA | AFTERPAY => self.later.contains_key(method) && !self.bank.host.is_empty(),
            IDEAL | SOFORT | TRUSTLY => {
                self.takes(SEPA) && self.transfer_hosts.contains_key(method)
            }
            SEPA => !self.euro.host.is_empty() && !self.euro.number.is_empty() && self.eur_rate > 0,
            APPLE | GOOGLE => self.device_wallets && self.takes(CARD),
            _ => false,
        }
    }
    pub(crate) fn any(&self) -> bool {
        self.takes(WIRE) || self.takes(CARD) || self.takes(WALLET)
    }
    pub(crate) fn fee(&self, method: &str, amount: u64) -> u64 {
        match method {
            CARD | APPLE | GOOGLE => (amount * self.card_fee_bps + 5_000) / 10_000,
            ACH => {
                let fee = (amount * self.ach_fee_bps + 5_000) / 10_000;
                if self.ach_fee_cap_cents > 0 {
                    fee.min(self.ach_fee_cap_cents)
                } else {
                    fee
                }
            }
            WALLET => (amount * self.wallet_fee_bps + 5_000) / 10_000,
            WIRE => self.wire_fee_cents,
            IDEAL | SOFORT | TRUSTLY | SEPA => self.transfer_fee_cents,
            _ => 0,
        }
    }
    fn read_wires(&self) -> ServiceEffect {
        ServiceEffect::HttpAsService {
            request: HttpRequest::get(format!("http://{}/api/wires", self.bank.host)),
            reply_token: "pay:wires".into(),
        }
    }
    /// The most one payment by this method may be; 0 is no limit.
    pub(crate) fn limit(&self, method: &str) -> u64 {
        match method {
            CARD | APPLE | GOOGLE => self.card_limit_cents,
            ACH => self.ach_limit_cents,
            SOFORT if self.sofort_limit_cents > 0 => self.sofort_limit_cents,
            IDEAL | SOFORT | TRUSTLY | SEPA => self.transfer_limit_cents,
            KLARNA | AFTERPAY => self.later.get(method).map_or(0, |l| l.limit_cents),
            _ => 0,
        }
    }
    /// US cents as euro cents at the site's rate, rounded half up.
    pub(crate) fn euros(&self, cents: u64) -> u64 {
        (cents * self.eur_rate + 5_000) / 10_000
    }
    fn read_bank_feed(&self) -> ServiceEffect {
        ServiceEffect::HttpAsService {
            request: HttpRequest::get(format!(
                "http://{}/api/feed/{}",
                self.bank.host, self.bank.account
            )),
            reply_token: "pay:bankfeed".into(),
        }
    }
    fn read_euro_feed(&self) -> ServiceEffect {
        ServiceEffect::HttpAsService {
            request: HttpRequest::get(format!(
                "http://{}/api/feed/{}",
                self.euro.host, self.euro.account
            )),
            reply_token: "pay:eurofeed".into(),
        }
    }
    fn read_debits(&self) -> ServiceEffect {
        ServiceEffect::HttpAsService {
            request: HttpRequest::get(format!("http://{}/api/ach", self.bank.host)),
            reply_token: "pay:achs".into(),
        }
    }
    fn read_wallet(&self) -> ServiceEffect {
        ServiceEffect::HttpAsService {
            request: HttpRequest::get(format!(
                "http://{}/api/feed/{}",
                self.wallet.host, self.wallet.account
            )),
            reply_token: "pay:feed".into(),
        }
    }
}

impl ShopState {
    // ---- what is owed --------------------------------------------------------------
    /// What the actor may pay now on the thing named. One of `order`, `freight` and
    /// `membership` is set; `purpose` picks a bill of an order other than its price.
    pub(crate) fn bill(
        &self,
        actor: &str,
        order: &str,
        freight: &str,
        membership: &str,
        purpose: &str,
    ) -> std::result::Result<Bill, String> {
        if !freight.is_empty() {
            let f = self
                .freight
                .get(freight)
                .filter(|f| f.buyer == actor)
                .ok_or("unknown freight order")?;
            if f.status != UNPAID {
                return Err(format!(
                    "the freight order is {}",
                    f.status.to_ascii_lowercase()
                ));
            }
            return Ok(Bill {
                freight: f.id.clone(),
                purpose: "freight".into(),
                amount_cents: f.quote_cents,
                title: format!("Freight order {} with {}", f.id, f.forwarder),
                ..Bill::default()
            });
        }
        if !membership.is_empty() {
            let amount = self.membership_bill(actor, membership)?;
            return Ok(Bill {
                membership: membership.to_owned(),
                purpose: "membership".into(),
                amount_cents: amount,
                title: format!(
                    "{} membership, one year",
                    crate::wholesale_store::tier_name(self.membership_wanted(membership))
                ),
                ..Bill::default()
            });
        }
        let o = self
            .orders
            .get(order)
            .filter(|o| o.buyer == actor)
            .ok_or("unknown order")?;
        let nothing = || "nothing is payable on this order now".to_owned();
        let (purpose, amount) = match purpose {
            "duties" => {
                let c = o
                    .trade
                    .shipment
                    .as_ref()
                    .map(|sh| &sh.customs)
                    .filter(|c| c.status == "Duties due" && c.payer == "buyer")
                    .ok_or_else(nothing)?;
                ("duties", c.duty_cents + c.tax_cents)
            }
            "inspection" => {
                let i = o
                    .trade
                    .inspection
                    .as_ref()
                    .filter(|i| i.status == "Requested")
                    .ok_or_else(nothing)?;
                ("inspection", i.fee_cents)
            }
            "repay" => {
                if o.paid_with != TERMS || o.repaid || o.status == CLOSED {
                    return Err("nothing is owed on this order".into());
                }
                ("repay", o.grand_cents())
            }
            _ => match self.installment(o) {
                Some(part) => part,
                // What a returned bank debit left owing on goods that already shipped.
                None if self.returned_owed(&o.id) > 0 => ("returned", self.returned_owed(&o.id)),
                None => return Err(nothing()),
            },
        };
        if amount == 0 {
            return Err(nothing());
        }
        let p = Payment {
            order: o.id.clone(),
            purpose: purpose.into(),
            ..Payment::default()
        };
        Ok(Bill {
            order: o.id.clone(),
            purpose: purpose.into(),
            amount_cents: amount,
            title: p.purpose_words(),
            ..Bill::default()
        })
    }
    /// The open payment for a bill, if the buyer already started one.
    pub(crate) fn open_payment_for(&self, bill: &Bill) -> Option<&Payment> {
        self.payments.values().find(|p| {
            p.open()
                && p.order == bill.order
                && p.freight == bill.freight
                && p.membership == bill.membership
                && p.purpose == bill.purpose
        })
    }
    /// A coupon of the buyer's on an order nobody has paid anything on yet.
    pub fn apply_coupon(
        &mut self,
        actor: &str,
        order: &str,
        coupon: &str,
        tick: u64,
    ) -> std::result::Result<u64, String> {
        let found = self
            .orders
            .get(order)
            .filter(|o| o.buyer == actor)
            .ok_or("unknown order")?;
        if found.status != UNPAID || self.payments.values().any(|p| p.order == order && p.open()) {
            return Err("a coupon is applied before the order is paid".into());
        }
        if !found.coupon.is_empty() {
            return Err("this order already has a coupon".into());
        }
        let c = self.coupons.get(coupon).ok_or("unknown coupon")?;
        if !c.collected.iter().any(|a| a == actor) || c.state_for(actor, tick) != "available" {
            return Err("this coupon cannot be used".into());
        }
        if found.total_cents < c.min_cents {
            return Err(format!(
                "this coupon needs an order of {} or more",
                money(c.min_cents)
            ));
        }
        let off = c.off(found.total_cents);
        if let Some(c) = self.coupons.get_mut(coupon) {
            c.used.insert(actor.to_owned(), order.to_owned());
        }
        let o = self.orders.get_mut(order).ok_or("unknown order")?;
        o.coupon = coupon.to_owned();
        o.discount_cents = off;
        o.note(tick, actor, format!("Coupon applied: -{}", money(off)));
        Ok(off)
    }

    // ---- asking for a payment ------------------------------------------------------
    /// Starts a payment of a bill by one method. A wire or a wallet payment waits for the
    /// money; a card is sent to the network; Pay Later is granted or refused at once.
    pub(crate) fn start_payment(
        &mut self,
        actor: &str,
        bill: &Bill,
        method: &str,
        card: &CardInput,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Payment, String> {
        if bill.amount_cents == 0 {
            return Err("nothing is payable".into());
        }
        // One open payment a bill: the same method again is that payment; another method
        // replaces one the buyer has not sent yet.
        if let Some(open) = self.open_payment_for(bill).cloned() {
            if open.method == method && method != CARD {
                return Ok(open);
            }
            if open.status == PROCESSING {
                return Err("a card payment for this is being authorized".into());
            }
            if let Some(p) = self.payments.get_mut(&open.id) {
                p.status = "cancelled".into();
            }
        }
        let limit = self.rails.limit(method);
        if limit > 0 && bill.amount_cents > limit {
            return Err(format!(
                "this way to pay takes at most {} a payment",
                money(limit)
            ));
        }
        self.rails.next += 1;
        let id = format!("pay-{}", self.rails.next);
        let mut p = Payment {
            id: id.clone(),
            order: bill.order.clone(),
            freight: bill.freight.clone(),
            membership: bill.membership.clone(),
            purpose: bill.purpose.clone(),
            payer: actor.to_owned(),
            amount_cents: bill.amount_cents,
            method: method.to_owned(),
            created: tick,
            code: id.to_ascii_uppercase(),
            ..Payment::default()
        };
        match method {
            TERMS => {
                if bill.purpose != FULL {
                    return Err("Pay Later covers an order paid in one payment".into());
                }
                let account = self.accounts.get(actor).cloned().unwrap_or_default();
                if account.terms_limit_cents == 0 {
                    return Err("this account has no payment terms".into());
                }
                if self.owed(actor) + bill.amount_cents > account.terms_limit_cents {
                    return Err(format!(
                        "this order would pass your payment terms limit of {}",
                        money(account.terms_limit_cents)
                    ));
                }
                let due = tick + account.terms_days.max(30) * DAY_US;
                if let Some(o) = self.orders.get_mut(&bill.order) {
                    o.due = due;
                }
                self.payments.insert(id.clone(), p);
                self.settle(&id, tick, effects);
            }
            WIRE | WALLET | KLARNA | AFTERPAY | IDEAL | SOFORT | TRUSTLY | SEPA => {
                if !self.rails.takes(method) {
                    return Err("this way to pay is not offered here".into());
                }
                p.fee_cents = self.rails.fee(method, p.amount_cents);
                if in_euro(method) {
                    p.euro_cents = self.rails.euros(p.charge_cents());
                }
                p.status = AWAITING.into();
                self.payments.insert(id.clone(), p);
                self.arm_poll(tick, effects);
            }
            CARD => {
                if !self.rails.takes(CARD) {
                    return Err("this way to pay is not offered here".into());
                }
                let pan = cw_finance_rails::routing::pan_digits(&card.number);
                if pan.len() < 12 {
                    return Err("a card number is required".into());
                }
                if card.expiry.trim().is_empty() || card.cvc.trim().is_empty() {
                    return Err("the card's expiry date and security code are required".into());
                }
                p.fee_cents = self.rails.fee(CARD, p.amount_cents);
                p.status = PROCESSING.into();
                p.last4 = cw_finance_rails::last4(&pan);
                let ask = AuthRequest {
                    pan,
                    expiry: card.expiry.trim().to_owned(),
                    cvc: card.cvc.trim().to_owned(),
                    amount_cents: p.charge_cents() as i64,
                    merchant: self.rails.merchant.clone(),
                    mcc: "5999".into(),
                    acquirer: self.rails.host.clone(),
                    acquirer_ref: id.clone(),
                    ..AuthRequest::default()
                };
                effects.push(ServiceEffect::Http {
                    request: post_json(
                        format!("http://{}/authorize", self.rails.cardnet.host),
                        &ask,
                    ),
                    reply_token: format!("pay:auth:{id}"),
                });
                self.payments.insert(id.clone(), p);
            }
            ACH => {
                if !self.rails.takes(ACH) {
                    return Err("this way to pay is not offered here".into());
                }
                let routing = card.routing.trim();
                let account: String = card
                    .account
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                if !cw_finance_rails::routing::valid(routing) {
                    return Err("a valid 9-digit routing number is required".into());
                }
                if account.len() < 4 || !account.chars().all(|c| c.is_ascii_digit()) {
                    return Err("the bank account number is required".into());
                }
                if card.holder.trim().is_empty() {
                    return Err("the name on the bank account is required".into());
                }
                p.fee_cents = self.rails.fee(ACH, p.amount_cents);
                p.status = PROCESSING.into();
                p.last4 = cw_finance_rails::last4(&account);
                p.sender_routing = routing.to_owned();
                p.sender_account = account.clone();
                p.sender_name = card.holder.trim().to_owned();
                // The site collects the amount as itself, under its agreement with its bank.
                effects.push(ServiceEffect::HttpAsService {
                    request: post_json(
                        format!("http://{}/api/ach", self.rails.bank.host),
                        &json!({"account": self.rails.bank.account, "direction": "debit",
                                "routing": routing, "account_number": account,
                                "name": card.holder.trim(),
                                "amount_cents": p.charge_cents(),
                                "description": "ALIBABA", "memo": p.code}),
                    ),
                    reply_token: format!("pay:ach:{id}"),
                });
                self.payments.insert(id.clone(), p);
                self.arm_poll(tick, effects);
            }
            APPLE | GOOGLE => {
                if !self.rails.takes(method) {
                    return Err("this way to pay is not offered here".into());
                }
                p.fee_cents = self.rails.fee(method, p.amount_cents);
                p.status = AWAITING.into();
                // The network is told what the buyer is about to confirm in their wallet;
                // the card behind the wallet's token never reaches the site.
                effects.push(ServiceEffect::Http {
                    request: post_json(
                        format!("http://{}/wallet/intents", self.rails.cardnet.host),
                        &json!({"acquirer_ref": id, "wallet": wallet_key(method),
                                "amount_cents": p.charge_cents(),
                                "merchant": self.rails.merchant}),
                    ),
                    reply_token: format!("pay:intent:{id}"),
                });
                self.payments.insert(id.clone(), p);
                self.arm_poll(tick, effects);
            }
            _ => return Err("choose a way to pay".into()),
        }
        Ok(self.payments[&id].clone())
    }
    /// The buyer gives up a payment they have not sent.
    pub(crate) fn cancel_payment(
        &mut self,
        actor: &str,
        id: &str,
    ) -> std::result::Result<Payment, String> {
        let p = self
            .payments
            .get_mut(id)
            .filter(|p| p.payer == actor)
            .ok_or("unknown payment")?;
        if p.status != AWAITING {
            return Err(format!("the payment is {}", p.status));
        }
        if p.received_cents > 0 {
            return Err("part of this payment has arrived".into());
        }
        p.status = "cancelled".into();
        Ok(p.clone())
    }
    /// The buyer names the wire they sent (its IMAD or the bank's reference) when it
    /// carried no code: money that arrived unmatched is counted toward this payment.
    pub(crate) fn claim_incoming(
        &mut self,
        actor: &str,
        id: &str,
        reference: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Payment, String> {
        let p = self
            .payments
            .get(id)
            .filter(|p| p.payer == actor)
            .ok_or("unknown payment")?;
        if p.status != AWAITING {
            return Err(format!("the payment is {}", p.status));
        }
        let wanted = reference.trim();
        if wanted.is_empty() {
            return Err("the wire's reference is required".into());
        }
        let key = self
            .rails
            .unmatched
            .iter()
            .find(|(_, i)| i.reference.eq_ignore_ascii_case(wanted))
            .map(|(k, _)| k.clone());
        match key {
            Some(key) => {
                let incoming = self.rails.unmatched.remove(&key).unwrap_or_default();
                self.credit(id, &incoming, tick, effects);
            }
            None => {
                // It may not have been read yet: read the account now.
                effects.extend(self.reads());
                return Err("no unmatched payment with that reference has arrived yet".into());
            }
        }
        Ok(self.payments[id].clone())
    }
    /// The requests that read the site's accounts for incoming money.
    pub(crate) fn reads(&self) -> Vec<ServiceEffect> {
        let waits = |method: &str| {
            self.payments
                .values()
                .any(|p| p.status == AWAITING && p.method == method)
        };
        let waits_on = |rail: &str| {
            self.payments
                .values()
                .any(|p| p.status == AWAITING && rail_of(&p.method) == rail)
        };
        let mut out = Vec::new();
        if waits_on("achcredit") {
            out.push(self.rails.read_bank_feed());
        }
        if waits_on("sepa") {
            out.push(self.rails.read_euro_feed());
        }
        if self.rails.takes(WIRE) && waits(WIRE) {
            out.push(self.rails.read_wires());
        }
        if self.rails.takes(WALLET) && waits(WALLET) {
            out.push(self.rails.read_wallet());
        }
        if self
            .payments
            .values()
            .any(|p| p.method == ACH && p.status == PROCESSING)
        {
            out.push(self.rails.read_debits());
        }
        out
    }
    /// Sets the timer that reads the accounts again, while a payment is awaited: soon
    /// after a payment was asked for, then less and less often.
    fn arm_poll(&mut self, tick: u64, effects: &mut Vec<ServiceEffect>) {
        if self.rails.polling {
            return;
        }
        let youngest = self
            .payments
            .values()
            .filter(|p| p.status == AWAITING || (p.status == PROCESSING && p.method == ACH))
            .map(|p| tick.saturating_sub(p.created))
            .min();
        let Some(age) = youngest else {
            return;
        };
        self.rails.polling = true;
        effects.push(ServiceEffect::Schedule {
            delay_us: (age / 2).clamp(5 * MINUTE_US, 6 * HOUR_US),
            token: "pay:poll".into(),
            data: Value::Null,
        });
    }

    /// A bank debit that counted as paid is still looked at once a day for sixty days: its
    /// own timer, so that it never delays the look for a payment that is awaited.
    fn arm_watch(&mut self, tick: u64, effects: &mut Vec<ServiceEffect>) {
        if self.rails.watching {
            return;
        }
        let any = self
            .payments
            .values()
            .any(|p| p.method == ACH && p.status == PAID && tick < p.paid + ACH_WATCH);
        if !any {
            return;
        }
        self.rails.watching = true;
        effects.push(ServiceEffect::Schedule {
            delay_us: DAY_US,
            token: "pay:watch".into(),
            data: Value::Null,
        });
    }

    // ---- money that arrived --------------------------------------------------------
    /// Counts incoming money toward a payment; once all of it is there the payment is paid.
    fn credit(&mut self, id: &str, i: &Incoming, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let Some(p) = self.payments.get_mut(id) else {
            return;
        };
        if i.rail == "sepa" {
            // A European transfer arrives in euro and is counted in euro.
            p.euro_received_cents += i.amount_cents;
            if p.euro_received_cents >= p.euro_cents {
                p.received_cents = p.charge_cents();
            }
        } else {
            p.received_cents += i.amount_cents;
        }
        p.reference.clone_from(&i.reference);
        p.sender_name.clone_from(&i.sender_name);
        p.sender_routing.clone_from(&i.sender_routing);
        p.sender_account.clone_from(&i.sender_account);
        if p.received_cents >= p.charge_cents() {
            self.settle(id, tick, effects);
        }
    }
    /// The awaited payment an incoming amount names: by its code in the memo, or by the
    /// number of an order that has exactly one payment waiting.
    fn payment_named(&self, rail: &str, memo: &str) -> Option<String> {
        let memo = memo.to_ascii_uppercase();
        let words: Vec<&str> = memo
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .collect();
        let waiting: Vec<&Payment> = self
            .payments
            .values()
            .filter(|p| p.status == AWAITING && rail_of(&p.method) == rail)
            .collect();
        if let Some(p) = waiting.iter().find(|p| words.contains(&p.code.as_str())) {
            return Some(p.id.clone());
        }
        let by_order: Vec<&&Payment> = waiting
            .iter()
            .filter(|p| !p.order.is_empty() && words.contains(&p.order.as_str()))
            .collect();
        match by_order.as_slice() {
            [one] => Some(one.id.clone()),
            _ => None,
        }
    }
    fn take_incoming(&mut self, i: Incoming, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let key = format!("{}|{}", i.rail, i.reference);
        if !self.rails.seen.insert(key.clone()) {
            return;
        }
        match self.payment_named(&i.rail, &i.memo) {
            Some(id) => self.credit(&id, &i, tick, effects),
            None => {
                self.rails.unmatched.insert(key, i);
            }
        }
    }
    /// A feed of one of the site's bank accounts: the credits a pay-later provider sent by
    /// ACH (`achcredit`), or the transfers that reached the euro account (`sepa`).
    fn feed_read(&mut self, rail: &str, body: &Value, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let kind = if rail == "sepa" { "sepa" } else { "ach" };
        for line in body["transactions"].as_array().into_iter().flatten() {
            let amount = line
                .get("amount_cents")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let what = text_of(line, "description");
            if text_of(line, "kind") != kind || amount <= 0 || what.contains("RETURN") {
                continue;
            }
            self.take_incoming(
                Incoming {
                    rail: rail.to_owned(),
                    reference: text_of(line, "reference"),
                    amount_cents: amount as u64,
                    memo: text_of(line, "memo"),
                    sender_name: what
                        .trim_start_matches("ACH CREDIT ")
                        .trim_start_matches("SEPA FROM ")
                        .to_owned(),
                    sender_routing: String::new(),
                    sender_account: text_of(line, "counterparty"),
                    tick,
                },
                tick,
                effects,
            );
        }
    }
    /// The bank's list of the client-funds account's wires.
    fn wires_read(&mut self, body: &Value, tick: u64, effects: &mut Vec<ServiceEffect>) {
        for rec in body.as_array().into_iter().flatten() {
            if text_of(rec, "direction") != "in" || text_of(rec, "status") != "received" {
                continue;
            }
            let w = &rec["wire"];
            let reference = match text_of(w, "imad") {
                imad if imad.is_empty() => text_of(w, "reference"),
                imad => imad,
            };
            self.take_incoming(
                Incoming {
                    rail: WIRE.into(),
                    reference,
                    amount_cents: cents_of(w, "amount_cents"),
                    memo: text_of(w, "memo"),
                    sender_name: text_of(w, "sender_name"),
                    sender_routing: text_of(w, "sender_routing"),
                    sender_account: text_of(w, "sender_account"),
                    tick,
                },
                tick,
                effects,
            );
        }
    }
    /// The wallet's feed of the site's account.
    fn wallet_read(&mut self, body: &Value, tick: u64, effects: &mut Vec<ServiceEffect>) {
        for line in body["transactions"].as_array().into_iter().flatten() {
            let amount = line
                .get("amount_cents")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            if text_of(line, "kind") != "send" || amount <= 0 {
                continue;
            }
            self.take_incoming(
                Incoming {
                    rail: WALLET.into(),
                    reference: text_of(line, "reference"),
                    amount_cents: amount as u64,
                    memo: text_of(line, "memo"),
                    sender_name: text_of(line, "description")
                        .trim_start_matches("RECEIVED FROM ")
                        .to_owned(),
                    sender_routing: String::new(),
                    sender_account: text_of(line, "counterparty"),
                    tick,
                },
                tick,
                effects,
            );
        }
    }
    /// The bank's list of the entries the site originated: a debit that settled counts
    /// as paid once its return window has passed; one the payer's bank sent back fails.
    fn debits_read(&mut self, body: &Value, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let mut paid = Vec::new();
        let mut failed = Vec::new();
        let mut returned_late = Vec::new();
        for rec in body.as_array().into_iter().flatten() {
            let trace = text_of(&rec["entry"], "trace");
            if trace.is_empty() || text_of(rec, "side") != "originated" {
                continue;
            }
            let why = || {
                format!(
                    "{} {}",
                    text_of(rec, "return_code"),
                    text_of(rec, "return_reason")
                )
                .trim()
                .to_owned()
            };
            // A debit that had counted as paid and comes back after all.
            if text_of(rec, "status") == "returned" {
                if let Some(late) = self
                    .payments
                    .values()
                    .find(|p| p.method == ACH && p.status == PAID && p.reference == trace)
                    .map(|p| p.id.clone())
                {
                    returned_late.push((late, why()));
                    continue;
                }
            }
            let Some(p) = self
                .payments
                .values_mut()
                .find(|p| p.method == ACH && p.status == PROCESSING && p.reference == trace)
            else {
                continue;
            };
            match text_of(rec, "status").as_str() {
                "returned" => failed.push((
                    p.id.clone(),
                    format!(
                        "The bank returned the debit: {} {}",
                        text_of(rec, "return_code"),
                        text_of(rec, "return_reason")
                    ),
                )),
                "settled" => {
                    if p.funds_at == 0 {
                        let settled = rec.get("settled").and_then(Value::as_u64).unwrap_or(tick);
                        p.funds_at = settled + ACH_HOLD;
                        p.received_cents = p.charge_cents();
                    }
                    if tick >= p.funds_at {
                        paid.push(p.id.clone());
                    }
                }
                _ => {}
            }
        }
        for (id, why) in failed {
            self.fail(&id, why.trim());
        }
        for id in paid {
            self.settle(&id, tick, effects);
        }
        self.arm_watch(tick, effects);
        for (id, why) in returned_late {
            self.debit_returned(&id, &why, tick);
        }
    }
    /// What an order's buyer owes again because a bank debit that paid for its goods came
    /// back: the returned payments less what was paid again since.
    pub fn returned_owed(&self, order: &str) -> u64 {
        let Some(o) = self.orders.get(order) else {
            return 0;
        };
        // An order that went back to unpaid is paid again as any unpaid order is.
        if o.status == UNPAID || o.status == CLOSED {
            return 0;
        }
        let any_returned = self
            .payments
            .values()
            .any(|p| p.order == order && p.status == "returned" && p.for_goods());
        if !any_returned {
            return 0;
        }
        // What should have arrived by now for where the order stands, less what did. A
        // balance that is not due yet is asked for in its own turn.
        let expected = if o.in_two_parts()
            && self.balance_open(o)
            && o.status != crate::wholesale::COMPLETED
        {
            o.initial_cents()
        } else {
            o.grand_cents()
        };
        expected.saturating_sub(self.paid_for(order))
    }
    /// Why the actor may not start a new order now, if they may not: a returned payment
    /// on goods that already left is owed.
    pub(crate) fn payment_hold(&self, actor: &str) -> Option<String> {
        self.orders
            .values()
            .filter(|o| o.buyer == actor)
            .find(|o| self.returned_owed(&o.id) > 0)
            .map(|o| {
                format!(
                    "a bank debit for order {} was returned and {} is owed: pay it before \
                     placing a new order",
                    o.id,
                    money(self.returned_owed(&o.id))
                )
            })
    }
    /// A bank debit that had counted as paid came back from the payer's bank. The payment
    /// is no longer one; an order that has not shipped is unpaid again and waits; an order
    /// whose goods left keeps going but its payout is frozen, the amount is owed again and
    /// the buyer can place no new order until it is paid. Both sides are told.
    fn debit_returned(&mut self, id: &str, why: &str, tick: u64) {
        let Some(p) = self.payments.get_mut(id) else {
            return;
        };
        p.status = "returned".into();
        p.decline = format!("The bank returned the debit: {why}");
        p.received_cents = 0;
        let p = p.clone();
        let amount = money(p.amount_cents);
        if p.purpose == "repay" {
            if let Some(o) = self.orders.get_mut(&p.order) {
                o.repaid = false;
                o.note(
                    tick,
                    "platform",
                    format!("The bank returned the {amount} repayment ({why}): it is owed again"),
                );
            }
        } else if p.for_goods() {
            let others = self
                .payments
                .values()
                .any(|x| x.order == p.order && x.id != p.id && x.settled() && x.for_goods());
            if let Some(o) = self.orders.get_mut(&p.order) {
                let unshipped = o.trade.shipment.is_none() && o.tracking.is_empty();
                if unshipped && o.status == crate::wholesale::TO_SHIP && !others {
                    o.status = UNPAID.into();
                    o.paid = 0;
                    o.paid_with.clear();
                    o.trade.ship_by = 0;
                    o.note(
                        tick,
                        "platform",
                        format!(
                            "The bank returned the {amount} debit ({why}): the order is unpaid \
                             again and will not ship until it is paid"
                        ),
                    );
                } else if unshipped {
                    o.note(
                        tick,
                        "platform",
                        format!(
                            "The bank returned the {amount} debit ({why}): that part is owed \
                             again before the order ships"
                        ),
                    );
                } else {
                    o.note(
                        tick,
                        "platform",
                        format!(
                            "The bank returned the {amount} debit ({why}) after the goods \
                             left: the amount is owed again, the payout is frozen until it is \
                             paid, and the buyer can place no new order"
                        ),
                    );
                }
            }
        } else if let Some(o) = self.orders.get_mut(&p.order) {
            o.note(
                tick,
                "platform",
                format!(
                    "The bank returned the {amount} debit for {} ({why})",
                    p.purpose_words()
                ),
            );
        }
        // A notice on the buyer's account, which the site also mails.
        let notice = format!("pay-returned-{id}");
        self.security.notices.insert(
            notice.clone(),
            crate::Notice {
                id: notice,
                actor: p.payer.clone(),
                kind: crate::wholesale_guard::WARNING.into(),
                reason: format!(
                    "Your bank returned the {amount} debit for {} ({why}). Pay it another way; \
                     a returned payment on goods already shipped stops new orders until it is \
                     paid.",
                    p.purpose_words()
                ),
                tick,
                ..crate::Notice::default()
            },
        );
    }
    /// The payment is paid: say so, and let what it paid for move on.
    pub(crate) fn settle(&mut self, id: &str, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let Some(p) = self.payments.get_mut(id) else {
            return;
        };
        if p.status == PAID {
            return;
        }
        p.status = PAID.into();
        p.paid = tick.max(1);
        let p = p.clone();
        if p.purpose == "returned" {
            // The amount a returned debit left owing is paid: the order is whole again.
            let frozen = self.orders.get(&p.order).is_some_and(|o| {
                o.status == crate::wholesale::COMPLETED && o.trade.payout.status.is_empty()
            });
            if let Some(o) = self.orders.get_mut(&p.order) {
                let line = format!(
                    "{} paid again {} after the returned bank debit",
                    money(p.amount_cents),
                    p.method_words()
                );
                o.note(tick, &p.payer, line);
            }
            if frozen && self.returned_owed(&p.order) == 0 {
                self.pay_out(&p.order, tick, effects);
            }
        } else if p.for_goods() {
            self.goods_paid(&p, tick, effects);
        } else if p.purpose == "repay" {
            if let Some(o) = self.orders.get_mut(&p.order) {
                o.repaid = true;
                let line = format!("Repaid {} {}", money(p.amount_cents), p.method_words());
                o.note(tick, &p.payer, line);
            }
        } else if p.purpose == "membership" {
            crate::wholesale_store::settled(self, &p, tick, effects);
        } else {
            crate::wholesale_trade::settled(self, &p, tick, effects);
        }
    }
    fn fail(&mut self, id: &str, why: &str) {
        if let Some(p) = self.payments.get_mut(id) {
            if p.open() {
                p.status = FAILED.into();
                p.decline = why.to_owned();
            }
        }
    }

    // ---- refunds and payouts -------------------------------------------------------
    /// What an order's goods payments still hold: paid and not sent back.
    pub fn refundable(&self, order: &str) -> u64 {
        self.payments
            .values()
            .filter(|p| p.order == order && p.settled() && p.for_goods())
            .map(|p| p.amount_cents.saturating_sub(p.refunded_cents))
            .sum()
    }
    /// What was sent back to the buyer of an order, whether or not it has arrived.
    pub fn refunded_for(&self, order: &str) -> u64 {
        self.payments
            .values()
            .filter(|p| p.order == order && p.for_goods())
            .map(|p| p.refunded_cents)
            .sum()
    }
    /// Sends money back on an order, the newest payment first, each the way it came.
    /// Returns what was sent: less than asked when less was paid. `supplier_fault` says
    /// whether the refund is the supplier's doing (it
    /// did not ship in time, ran out, changed the price). The method's fee goes back
    /// with the money only then, only when the whole order is refunded before anything
    /// shipped, only for a card or a device wallet, and at most $50.00 an order: the
    /// real site's rule.
    pub(crate) fn refund_order_as(
        &mut self,
        order: &str,
        amount_cents: u64,
        why: &str,
        supplier_fault: bool,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> u64 {
        let unshipped = self
            .orders
            .get(order)
            .is_some_and(|o| o.trade.shipment.is_none() && o.tracking.is_empty());
        let whole = amount_cents > 0 && amount_cents >= self.refundable(order);
        let already: u64 = self
            .payments
            .values()
            .filter(|p| p.order == order)
            .map(|p| p.fee_refunded_cents)
            .sum();
        let mut fee_left = if supplier_fault && unshipped && whole {
            FEE_REFUND_CAP.saturating_sub(already)
        } else {
            0
        };
        let mut ids: Vec<(u64, String)> = self
            .payments
            .values()
            .filter(|p| p.order == order && p.settled() && p.for_goods())
            .map(|p| (p.paid, p.id.clone()))
            .collect();
        ids.sort();
        ids.reverse();
        let mut left = amount_cents;
        for (_, id) in ids {
            if left == 0 {
                break;
            }
            let part = {
                let p = &self.payments[&id];
                left.min(p.amount_cents.saturating_sub(p.refunded_cents))
            };
            if part > 0 {
                let fee = {
                    let p = &self.payments[&id];
                    if matches!(p.method.as_str(), CARD | APPLE | GOOGLE) {
                        fee_left.min(p.fee_cents.saturating_sub(p.fee_refunded_cents))
                    } else {
                        0
                    }
                };
                fee_left -= fee;
                self.refund_payment(&id, part, fee, why, tick, effects);
                left -= part;
            }
        }
        amount_cents - left
    }
    /// Sends part of one payment back the way it came.
    pub(crate) fn refund_payment(
        &mut self,
        id: &str,
        amount_cents: u64,
        fee_cents: u64,
        why: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) {
        let rails = self.rails.clone();
        let Some(p) = self.payments.get_mut(id) else {
            return;
        };
        let n = p.refunds.len();
        let token = format!("pay:refund:{id}:{n}");
        let memo = format!("Refund {} {}", p.code, why);
        let mut leg = RefundLeg {
            amount_cents,
            tick,
            status: PROCESSING.into(),
            why: why.to_owned(),
            fee_cents,
            ..RefundLeg::default()
        };
        let back = amount_cents + fee_cents;
        match p.method.as_str() {
            CARD | APPLE | GOOGLE => effects.push(ServiceEffect::Http {
                request: post_json(
                    format!("http://{}/refund", rails.cardnet.host),
                    &json!({"network_ref": p.reference, "amount_cents": back,
                            "item": format!("{id}-r{n}")}),
                ),
                reply_token: token,
            }),
            WIRE => effects.push(ServiceEffect::HttpAsService {
                request: post_json(
                    format!("http://{}/api/wires", rails.bank.host),
                    &json!({"account": rails.bank.account, "routing": p.sender_routing,
                            "account_number": p.sender_account, "name": p.sender_name,
                            "amount_cents": amount_cents, "memo": memo}),
                ),
                reply_token: token,
            }),
            // A pay-later provider gets its money back by ACH and is told what was refunded,
            // so that it lowers what the buyer still owes it.
            KLARNA | AFTERPAY => {
                let Some(l) = rails.later.get(&p.method) else {
                    return;
                };
                effects.push(ServiceEffect::HttpAsService {
                    request: post_json(
                        format!("http://{}/api/ach", rails.bank.host),
                        &json!({"account": rails.bank.account, "direction": "credit",
                                "routing": l.routing, "account_number": l.account_number,
                                "name": l.holder, "amount_cents": amount_cents,
                                "description": "REFUND",
                                "memo": format!("REFUND {}", p.code)}),
                    ),
                    reply_token: token,
                });
                effects.push(ServiceEffect::HttpAsService {
                    request: post_json(
                        format!("http://{}/api/merchant/refunds", l.host),
                        &json!({"ref": p.code, "amount_cents": amount_cents}),
                    ),
                    reply_token: format!("pay:later:{id}"),
                });
            }
            // A European transfer goes back in euro to the account it came from.
            IDEAL | SOFORT | TRUSTLY | SEPA => effects.push(ServiceEffect::HttpAsService {
                request: post_json(
                    format!("http://{}/api/sepa", rails.euro.host),
                    &json!({"account": rails.euro.account, "iban": p.sender_account,
                            "name": p.sender_name, "amount_cents": rails.euros(amount_cents),
                            "reference": memo}),
                ),
                reply_token: token,
            }),
            // A bank debit goes back as a credit to the account it was taken from.
            ACH => effects.push(ServiceEffect::HttpAsService {
                request: post_json(
                    format!("http://{}/api/ach", rails.bank.host),
                    &json!({"account": rails.bank.account, "direction": "credit",
                            "routing": p.sender_routing, "account_number": p.sender_account,
                            "name": p.sender_name, "amount_cents": amount_cents,
                            "description": "REFUND", "memo": memo}),
                ),
                reply_token: token,
            }),
            WALLET => effects.push(ServiceEffect::HttpAsService {
                request: post_json(
                    format!("http://{}/api/send", rails.wallet.host),
                    &json!({"account": rails.wallet.account, "to": p.sender_account,
                            "amount_cents": amount_cents, "memo": memo}),
                ),
                reply_token: token,
            }),
            // Pay Later moved no money of the buyer's: what is owed shrinks instead.
            _ => leg.status = "done".into(),
        }
        p.refunded_cents += amount_cents;
        p.fee_refunded_cents += fee_cents;
        p.refunds.push(leg);
    }
    /// Pays the store for an order: what the buyer paid for the goods and did not get
    /// back, less the site's fee, by ACH to the account the store named. A store that
    /// named none has the amount held for it.
    pub(crate) fn pay_out(&mut self, order: &str, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let Some(o) = self.orders.get(order) else {
            return;
        };
        if !o.trade.payout.status.is_empty() {
            return;
        }
        // A chargeback nobody has ruled on freezes the order's money, and so does a bank
        // debit that came back and was not paid again.
        if self.charged_back(order) || self.returned_owed(order) > 0 {
            return;
        }
        let gross = self
            .paid_for(order)
            .saturating_sub(self.refunded_for(order));
        if gross == 0 {
            return;
        }
        let fee = (gross * self.rails.supplier_fee_bps + 5_000) / 10_000;
        let supplier = o.supplier.clone();
        // What the store owes for refunds after earlier payouts comes off this one.
        let net = gross - fee;
        let net = net - self.recover(&supplier, order, net, tick);
        let sent = net == 0
            || self.send_to_store(
                &supplier,
                net,
                &format!("Order {order}"),
                &format!("pay:payout:{order}"),
                effects,
            );
        if !sent {
            if let Some(s) = self.suppliers.get_mut(&supplier) {
                s.balance_cents += net;
            }
        }
        if let Some(o) = self.orders.get_mut(order) {
            o.trade.payout = crate::Payout {
                status: if sent { "Sent" } else { "Held" }.into(),
                amount_cents: net,
                fee_cents: fee,
                tick,
                ..crate::Payout::default()
            };
            let line = if sent {
                format!(
                    "{} paid out to the supplier's bank account; service fee {}",
                    money(net),
                    money(fee)
                )
            } else {
                format!(
                    "{} held for the supplier until it names a bank account; service fee {}",
                    money(net),
                    money(fee)
                )
            };
            o.note(tick, "platform", line);
        }
    }
    /// An ACH credit from the client-funds account to a store's bank account. `false`
    /// when the store named none or the site has no bank.
    pub(crate) fn send_to_store(
        &self,
        supplier: &str,
        amount_cents: u64,
        memo: &str,
        token: &str,
        effects: &mut Vec<ServiceEffect>,
    ) -> bool {
        let Some(bank) = self
            .suppliers
            .get(supplier)
            .map(|s| &s.payout)
            .filter(|b| !b.number.is_empty() && !b.routing.is_empty())
        else {
            return false;
        };
        if self.rails.bank.host.is_empty() || amount_cents == 0 {
            return false;
        }
        effects.push(ServiceEffect::HttpAsService {
            request: post_json(
                format!("http://{}/api/ach", self.rails.bank.host),
                &json!({"account": self.rails.bank.account, "direction": "credit",
                        "routing": bank.routing, "account_number": bank.number,
                        "name": bank.name, "amount_cents": amount_cents,
                        "description": "PAYOUT", "memo": memo}),
            ),
            reply_token: token.to_owned(),
        });
        true
    }

    // ---- answers from the rails ----------------------------------------------------
    /// A timer or a reply of this module's (`pay:<what>[:<id>[:<n>]]`).
    pub(crate) fn on_pay_effect(
        &mut self,
        token: &str,
        result: &ServiceEffectResult,
        tick: u64,
    ) -> Vec<ServiceEffect> {
        let mut effects = Vec::new();
        let parts: Vec<&str> = token.split(':').collect();
        let answer = |result: &ServiceEffectResult| -> (bool, Value) {
            match result {
                ServiceEffectResult::Http { result: Ok(r) } => (
                    (200..300).contains(&r.status),
                    serde_json::from_slice(&r.body).unwrap_or(Value::Null),
                ),
                _ => (false, Value::Null),
            }
        };
        match parts.as_slice() {
            ["pay", "poll"] => {
                self.rails.polling = false;
                let stale: Vec<String> = self
                    .payments
                    .values()
                    .filter(|p| p.status == AWAITING && tick >= p.created + EXPIRES_AFTER)
                    .map(|p| p.id.clone())
                    .collect();
                for id in stale {
                    if let Some(p) = self.payments.get_mut(&id) {
                        p.status = "expired".into();
                    }
                }
                effects.extend(self.reads());
                self.arm_poll(tick, &mut effects);
            }
            ["pay", "watch"] => {
                self.rails.watching = false;
                let any = self
                    .payments
                    .values()
                    .any(|p| p.method == ACH && p.status == PAID && tick < p.paid + ACH_WATCH);
                if any {
                    effects.push(self.rails.read_debits());
                }
                self.arm_watch(tick, &mut effects);
            }
            ["pay", "wires"] => {
                let (ok, body) = answer(result);
                if ok {
                    self.wires_read(&body, tick, &mut effects);
                }
            }
            ["pay", "ach", id] => {
                let (ok, body) = answer(result);
                if ok {
                    if let Some(p) = self.payments.get_mut(*id) {
                        p.reference = text_of(&body["entry"], "trace");
                    }
                } else {
                    let why = text_of(&body, "error");
                    self.fail(
                        id,
                        &if why.is_empty() {
                            "The bank did not take the debit".to_owned()
                        } else {
                            format!("The bank did not take the debit: {why}")
                        },
                    );
                }
            }
            ["pay", "achs"] => {
                let (ok, body) = answer(result);
                if ok {
                    self.debits_read(&body, tick, &mut effects);
                }
            }
            ["pay", "intent", id] => {
                let (ok, _) = answer(result);
                if !ok {
                    self.fail(id, "The card network could not be reached");
                }
            }
            ["pay", what @ ("cbauto" | "cbev"), id] => {
                let reply =
                    matches!(result, ServiceEffectResult::Http { .. }).then(|| answer(result));
                self.chargeback_effect(what, id, reply, tick, &mut effects);
            }
            ["pay", feed @ ("bankfeed" | "eurofeed")] => {
                let (ok, body) = answer(result);
                if ok {
                    let rail = if *feed == "eurofeed" {
                        "sepa"
                    } else {
                        "achcredit"
                    };
                    self.feed_read(rail, &body, tick, &mut effects);
                }
            }
            ["pay", "feed"] => {
                let (ok, body) = answer(result);
                if ok {
                    self.wallet_read(&body, tick, &mut effects);
                }
            }
            ["pay", "auth", id] => {
                let (ok, body) = answer(result);
                if ok {
                    if let Some(p) = self.payments.get_mut(*id) {
                        if p.reference.is_empty() {
                            p.reference = text_of(&body, "network_ref");
                        }
                    }
                } else {
                    self.fail(id, "The card network could not be reached");
                }
            }
            ["pay", "refund", id, n] => {
                let (ok, body) = answer(result);
                let leg = n.parse::<usize>().ok();
                if let Some(p) = self.payments.get_mut(*id) {
                    if let Some(leg) = leg.and_then(|n| p.refunds.get_mut(n)) {
                        if ok {
                            leg.status = "done".into();
                            leg.reference = [
                                text_of(&body["wire"], "reference"),
                                text_of(&body, "reference"),
                                text_of(&body, "clearing"),
                            ]
                            .into_iter()
                            .find(|r| !r.is_empty())
                            .unwrap_or_default();
                        } else {
                            leg.status = FAILED.into();
                            p.refunded_cents = p.refunded_cents.saturating_sub(leg.amount_cents);
                            p.fee_refunded_cents =
                                p.fee_refunded_cents.saturating_sub(leg.fee_cents);
                        }
                    }
                }
            }
            ["pay", "payout", order] => {
                let (ok, body) = answer(result);
                let Some(o) = self.orders.get_mut(*order) else {
                    return effects;
                };
                if ok {
                    o.trade.payout.reference = text_of(&body["entry"], "trace");
                } else {
                    // The bank refused the entry: the amount is held for the store.
                    o.trade.payout.status = "Held".into();
                    let (supplier, amount) = (o.supplier.clone(), o.trade.payout.amount_cents);
                    o.note(
                        tick,
                        "platform",
                        "The payout was refused by the bank; the amount is held for the supplier",
                    );
                    if let Some(s) = self.suppliers.get_mut(&supplier) {
                        s.balance_cents += amount;
                    }
                }
            }
            _ => {}
        }
        effects
    }
    /// What the card network sends its acquirer. `None` for a caller that is not it.
    pub(crate) fn network(
        &mut self,
        c: &ServiceContext,
        r: &HttpRequest,
        parts: &[&str],
        effects: &mut Vec<ServiceEffect>,
    ) -> Option<Value> {
        if self.rails.cardnet.node.is_empty() || c.source != self.rails.cardnet.node {
            return None;
        }
        let body: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
        let tick = c.tick;
        match parts {
            ["network", "authorization"] => {
                let a: AuthResult = serde_json::from_value(body).unwrap_or_default();
                let id = a.acquirer_ref.clone();
                // A typed card waits as `processing`; a device wallet's payment waits for
                // the buyer to confirm it on the network's sheet.
                let open = self.payments.get(&id).is_some_and(|p| {
                    (p.status == PROCESSING && p.method == CARD)
                        || (p.status == AWAITING && tokenized(&p.method))
                });
                if open && a.approved {
                    let charge = {
                        let p = self.payments.get_mut(&id)?;
                        p.reference.clone_from(&a.network_ref);
                        p.auth_code.clone_from(&a.auth_code);
                        p.received_cents = p.charge_cents();
                        p.charge_cents()
                    };
                    effects.push(ServiceEffect::Http {
                        request: post_json(
                            format!("http://{}/capture", self.rails.cardnet.host),
                            &json!({"network_ref": a.network_ref, "amount_cents": charge,
                                    "item": id}),
                        ),
                        reply_token: format!("pay:capture:{id}"),
                    });
                    self.settle(&id, tick, effects);
                } else if open {
                    let why = if a.message.is_empty() {
                        cw_finance_rails::response_message(&a.code).to_owned()
                    } else {
                        a.message.clone()
                    };
                    self.fail(&id, &format!("{why} ({})", a.code));
                }
            }
            ["network", "settlement"] => {
                let items: Vec<Clearing> = serde_json::from_value(body).unwrap_or_default();
                for item in items.iter().filter(|i| i.kind == "sale") {
                    if let Some(p) = self.payments.get_mut(&item.acquirer_ref) {
                        p.settled_on.clone_from(&item.settlement_date);
                    }
                }
            }
            ["network", "disputes"] => {
                let d: cw_finance_rails::Dispute = serde_json::from_value(body).unwrap_or_default();
                self.chargeback_opened(&d, tick, effects);
            }
            ["network", "disputes", "outcome"] => {
                let d: cw_finance_rails::Dispute = serde_json::from_value(body).unwrap_or_default();
                self.chargeback_decided(&d, tick, effects);
            }
            _ => return None,
        }
        Some(json!({"ok": true}))
    }
}

/// The form fields that name a bill, read from a body or a query.
fn named_bill(
    s: &ShopState,
    actor: &str,
    get: &dyn Fn(&str) -> String,
) -> std::result::Result<Bill, String> {
    s.bill(
        actor,
        &get("order"),
        &get("freight"),
        &get("membership"),
        &get("for"),
    )
}
fn payment_page(id: &str) -> (String, Params) {
    (format!("/payment/{id}"), Params::new())
}

/// A `POST` of this module: the record and the page a form goes on to.
pub(crate) fn post(
    s: &mut ShopState,
    c: &ServiceContext,
    _r: &HttpRequest,
    parts: &[&str],
    b: &Value,
    effects: &mut Vec<ServiceEffect>,
) -> Option<crate::wholesale::Posted> {
    let actor = c.actor.as_str();
    let text = |k: &str| web::text(b, k);
    let tick = c.tick;
    let paid = |p: Payment| {
        let next = payment_page(&p.id);
        (json!(p), next)
    };
    Some(match parts {
        ["api", "payments"] => named_bill(s, actor, &text)
            .and_then(|bill| {
                let card = CardInput::read(b);
                s.start_payment(actor, &bill, &text("method"), &card, tick, effects)
            })
            .map(paid),
        // The address an order's own page has always paid at.
        ["api", "orders", id, "pay"] => {
            let coupon = text("coupon");
            let applied = if coupon.is_empty() {
                Ok(0)
            } else {
                s.apply_coupon(actor, id, &coupon, tick)
            };
            applied
                .and_then(|_| s.bill(actor, id, "", "", ""))
                .and_then(|bill| {
                    let method = text("method");
                    if method.is_empty() {
                        // No method yet: the coupon is on, and the checkout chooses one.
                        let next = (
                            "/payment/checkout".to_owned(),
                            Params::from([("order".to_owned(), (*id).to_owned())]),
                        );
                        return Ok((json!(s.orders[*id]), next));
                    }
                    let card = CardInput::read(b);
                    s.start_payment(actor, &bill, &method, &card, tick, effects)
                        .map(paid)
                })
        }
        ["api", "orders", id, "coupon"] => {
            s.apply_coupon(actor, id, &text("coupon"), tick).map(|off| {
                (
                    json!({"order": id, "coupon": text("coupon"), "discount_cents": off}),
                    (
                        "/payment/checkout".to_owned(),
                        Params::from([("order".to_owned(), (*id).to_owned())]),
                    ),
                )
            })
        }
        ["api", "payments", id, "check"] => match s.payments.get(*id) {
            Some(p) if p.payer == actor => {
                effects.extend(s.reads());
                Ok(paid(p.clone()))
            }
            _ => Err("unknown payment".into()),
        },
        ["api", "payments", id, "cancel"] => s.cancel_payment(actor, id).map(paid),
        ["api", "payments", id, "claim"] => s
            .claim_incoming(actor, id, &text("reference"), tick, effects)
            .map(paid),
        _ => return None,
    })
}
/// A `GET` that answers with data (`/api/payments`, `/api/payments/<id>`).
pub(crate) fn get(
    s: &ShopState,
    c: &ServiceContext,
    parts: &[&str],
) -> Option<Result<HttpResponse>> {
    let actor = c.actor.as_str();
    Some(match parts {
        ["api", "payments"] => {
            let mine: Vec<&Payment> = s.payments.values().filter(|p| p.payer == actor).collect();
            HttpResponse::json(200, &mine)
        }
        ["api", "payments", id] => match s.payments.get(*id).filter(|p| p.payer == actor) {
            Some(p) => HttpResponse::json(200, p),
            None => web::error(404, "unknown payment"),
        },
        _ => return None,
    })
}
/// A page of this module, or `None` for a path that is not its.
pub(crate) fn page(view: &WView, parts: &[&str]) -> Option<Result<HttpResponse>> {
    Some(match parts {
        ["payment", "checkout"] => view.checkout(),
        ["payment", id] if id.starts_with("pay-") => view.payment(id),
        _ => return None,
    })
}

impl WView<'_> {
    /// Where the thing a payment is for is shown.
    fn paid_for_url(order: &str, freight: &str, membership: &str) -> String {
        if !order.is_empty() {
            format!("/order/{order}")
        } else if !freight.is_empty() {
            "/buyer/luyou/blg/buyer_market_list.htm".into()
        } else if !membership.is_empty() {
            "/seller/membership".into()
        } else {
            "/account".into()
        }
    }
    /// The checkout: what is owed and the ways to pay it.
    pub(crate) fn checkout(&self) -> Result<HttpResponse> {
        let s = self.s;
        let q = |k: &str| self.q(k).to_owned();
        let bill = match named_bill(s, self.actor, &q) {
            Ok(bill) => bill,
            Err(e) => {
                return self.desk(
                    "Payment",
                    "pay",
                    vec![
                        el("h1").id("lead").class("lead").text("Payment"),
                        el("p").id("empty").class("empty").text(format!(
                            "{}{}.",
                            e[..1].to_ascii_uppercase(),
                            &e[1..]
                        )),
                        self.lnk(
                            "to-order",
                            &Self::paid_for_url(
                                self.q("order"),
                                self.q("freight"),
                                self.q("membership"),
                            ),
                            "Back",
                        )
                        .class("btn"),
                    ],
                )
            }
        };
        let target = |f: Html| {
            f.child(hidden("order", &bill.order))
                .child(hidden("freight", &bill.freight))
                .child(hidden("membership", &bill.membership))
                .child(hidden("for", self.q("for")))
        };
        let rails = &s.rails;
        let with_fee = |method: &str| {
            let fee = rails.fee(method, bill.amount_cents);
            if fee == 0 {
                format!("{} · no fee", money(bill.amount_cents))
            } else {
                format!(
                    "{} · {} with the {} transaction fee",
                    money(bill.amount_cents),
                    money(bill.amount_cents + fee),
                    money(fee)
                )
            }
        };
        let mut body = vec![
            el("h1").id("lead").class("lead").text("Payment"),
            el("p").id("bill").class("status").text(bill.title.as_str()),
            el("p")
                .id("bill-amount")
                .class("sub-lead")
                .text(format!("Amount due: {}", money(bill.amount_cents))),
        ];
        if let Some(open) = s.open_payment_for(&bill) {
            body.push(
                self.lnk(
                    "open-payment",
                    &format!("/payment/{}", open.id),
                    format!(
                        "A payment by {} is already waiting: {}",
                        open.method_name(),
                        open.code
                    ),
                )
                .class("btn"),
            );
        }
        if rails.takes(WIRE) {
            body.push(
                div("method")
                    .child(el("h2").text("Wire transfer (T/T)"))
                    .child(el("p").id("wire-terms").class("fine").text(format!(
                        "Send a wire from your bank to the site's client-funds account. {}",
                        with_fee(WIRE)
                    )))
                    .child(target(
                        form("pay-wire", "/api/payments", "post")
                            .class("go")
                            .child(hidden("method", WIRE))
                            .child(button("pay-wire-go", "Pay by wire transfer").class("primary")),
                    )),
            );
        }
        let over = |method: &str| {
            let limit = rails.limit(method);
            limit > 0 && bill.amount_cents > limit
        };
        if rails.takes(CARD) && !over(CARD) {
            body.push(
                div("method")
                    .child(el("h2").text("Credit or debit card"))
                    .child(el("p").id("card-terms").class("fine").text(with_fee(CARD)))
                    .child(target(
                        form("pay-card", "/api/payments", "post")
                            .class("stack")
                            .child(hidden("method", CARD))
                            .child(label("card-number", "Card number"))
                            .child(
                                text_input("card-number", "card", "").attr("inputmode", "numeric"),
                            )
                            .child(label("card-expiry", "Expiry date (MM/YY)"))
                            .child(text_input("card-expiry", "expiry", ""))
                            .child(label("card-cvc", "Security code"))
                            .child(text_input("card-cvc", "cvc", "").attr("inputmode", "numeric"))
                            .child(label("card-name", "Name on the card"))
                            .child(text_input("card-name", "name", ""))
                            .child(button("pay-card-go", "Pay by card").class("primary")),
                    )),
            );
        }
        if rails.takes(WALLET) {
            body.push(
                div("method")
                    .child(el("h2").text("PayPal"))
                    .child(
                        el("p")
                            .id("wallet-terms")
                            .class("fine")
                            .text(with_fee(WALLET)),
                    )
                    .child(target(
                        form("pay-wallet", "/api/payments", "post")
                            .class("go")
                            .child(hidden("method", WALLET))
                            .child(button("pay-wallet-go", "Pay with PayPal").class("primary")),
                    )),
            );
        }
        if rails.takes(ACH) && !over(ACH) {
            body.push(
                div("method")
                    .child(el("h2").text("Online bank payment"))
                    .child(el("p").id("ach-terms").class("fine").text(format!(
                        "The site debits your bank account by ACH. The payment counts once                          the debit has settled and its return window has passed, about four                          business days. {}",
                        with_fee(ACH)
                    )))
                    .child(target(
                        form("pay-ach", "/api/payments", "post")
                            .class("stack")
                            .child(hidden("method", ACH))
                            .child(label("ach-routing", "Bank routing number"))
                            .child(
                                text_input("ach-routing", "routing", "")
                                    .attr("inputmode", "numeric"),
                            )
                            .child(label("ach-account", "Bank account number"))
                            .child(
                                text_input("ach-account", "account_number", "")
                                    .attr("inputmode", "numeric"),
                            )
                            .child(label("ach-name", "Name on the bank account"))
                            .child(text_input("ach-name", "holder", ""))
                            .child(
                                button("pay-ach-go", "Authorize the bank debit")
                                    .class("primary"),
                            ),
                    )),
            );
        }
        for (method, name, id) in [
            (APPLE, "Apple Pay", "apple"),
            (GOOGLE, "Google Pay", "google"),
        ] {
            if rails.takes(method) && !over(method) {
                body.push(
                    div("method")
                        .child(el("h2").text(name))
                        .child(el("p").id(format!("{id}-terms")).class("fine").text(format!(
                            "Pay with a card you added to {name}; you confirm it in your                              wallet and the site never sees the card. {}",
                            with_fee(method)
                        )))
                        .child(target(
                            form(&format!("pay-{id}"), "/api/payments", "post")
                                .class("go")
                                .child(hidden("method", method))
                                .child(
                                    button(&format!("pay-{id}-go"), format!("Pay with {name}"))
                                        .class("primary"),
                                ),
                        )),
                );
            }
        }
        for (method, l) in &rails.later {
            if rails.takes(method) && !over(method) {
                body.push(
                    div("method")
                        .child(el("h2").text(l.name.as_str()))
                        .child(
                            el("p")
                                .id(format!("{method}-terms"))
                                .class("fine")
                                .text(format!(
                            "{} pays the site now and you pay {} in instalments, on its own \
                             terms. {}",
                            l.name,
                            l.name,
                            with_fee(method)
                        )),
                        )
                        .child(target(
                            form(&format!("pay-{method}"), "/api/payments", "post")
                                .class("go")
                                .child(hidden("method", method))
                                .child(
                                    button(
                                        &format!("pay-{method}-go"),
                                        format!("Pay later with {}", l.name),
                                    )
                                    .class("primary"),
                                ),
                        )),
                );
            }
        }
        let euro = |method: &str| {
            let fee = rails.fee(method, bill.amount_cents);
            format!(
                "You pay in euro from a European bank account: {} for {}{}.",
                euro_money(rails.euros(bill.amount_cents + fee)),
                money(bill.amount_cents),
                if fee > 0 {
                    format!(" and the {} transaction fee", money(fee))
                } else {
                    String::new()
                }
            )
        };
        for (method, name, how) in [
            (
                IDEAL,
                "iDEAL",
                "Pay from a Dutch bank account, approved at your own bank.",
            ),
            (
                SOFORT,
                "Sofort",
                "Pay from a German or Austrian bank account, approved at your own bank.",
            ),
            (
                TRUSTLY,
                "Trustly",
                "Pay from a European bank account, approved at your own bank.",
            ),
            (
                SEPA,
                "SEPA bank transfer",
                "Send a transfer yourself from any euro account; it arrives the next banking day.",
            ),
        ] {
            if rails.takes(method) && !over(method) {
                body.push(
                    div("method")
                        .child(el("h2").text(name))
                        .child(
                            el("p")
                                .id(format!("{method}-terms"))
                                .class("fine")
                                .text(format!("{how} {}", euro(method))),
                        )
                        .child(target(
                            form(&format!("pay-{method}"), "/api/payments", "post")
                                .class("go")
                                .child(hidden("method", method))
                                .child(
                                    button(&format!("pay-{method}-go"), format!("Pay by {name}"))
                                        .class("primary"),
                                ),
                        )),
                );
            }
        }
        let account = s.accounts.get(self.actor).cloned().unwrap_or_default();
        let later = bill.purpose == FULL
            && account.terms_limit_cents > 0
            && s.owed(self.actor) + bill.amount_cents <= account.terms_limit_cents;
        if later {
            body.push(
                div("method")
                    .child(el("h2").text("Pay Later"))
                    .child(el("p").id("later-terms").class("fine").text(format!(
                        "The site pays the supplier now and you repay within {} days. Limit {}, owed now {}.",
                        account.terms_days.max(30),
                        money(account.terms_limit_cents),
                        money(s.owed(self.actor))
                    )))
                    .child(target(
                        form("pay-later", "/api/payments", "post")
                            .class("go")
                            .child(hidden("method", TERMS))
                            .child(button("pay-later-go", "Pay later on payment terms").class("ghost")),
                    )),
            );
        }
        if !rails.any() && !later {
            body.push(
                el("p")
                    .id("no-method")
                    .class("empty")
                    .text("No way to pay is offered on this site."),
            );
        }
        // A coupon comes off before the first payment of an order.
        if let Some(o) = s.orders.get(&bill.order) {
            let fresh =
                o.status == UNPAID && o.coupon.is_empty() && s.open_payment_for(&bill).is_none();
            if fresh && self.q("for").is_empty() {
                for (c, state) in s.wallet(self.actor, self.tick) {
                    if state == "available" && o.total_cents >= c.min_cents {
                        body.push(
                            form(
                                &format!("coupon-{}", c.id),
                                format!("/api/orders/{}/coupon", o.id),
                                "post",
                            )
                            .class("go")
                            .child(hidden("coupon", &c.id))
                            .child(
                                button(
                                    &format!("coupon-{}-go", c.id),
                                    format!("Use coupon: {}", c.title),
                                )
                                .class("ghost"),
                            ),
                        );
                    }
                }
            }
        }
        body.push(
            self.lnk(
                "to-order",
                &Self::paid_for_url(&bill.order, &bill.freight, &bill.membership),
                "Back",
            )
            .class("btn"),
        );
        self.desk("Payment", "pay", body)
    }
    /// One payment: what to send and where, or what became of it.
    pub(crate) fn payment(&self, id: &str) -> Result<HttpResponse> {
        let s = self.s;
        let Some(p) = s.payments.get(id).filter(|p| p.payer == self.actor) else {
            return web::error(404, "unknown payment");
        };
        let rails = &s.rails;
        let status = match p.status.as_str() {
            AWAITING if p.received_cents > 0 => format!(
                "Part received: {} of {}. Send the remaining {}.",
                money(p.received_cents),
                money(p.charge_cents()),
                money(p.charge_cents() - p.received_cents)
            ),
            AWAITING if p.method == WIRE => "Waiting for your wire transfer".into(),
            AWAITING if tokenized(&p.method) => {
                format!("Waiting for you to confirm in {}", p.method_name())
            }
            AWAITING if p.euro_received_cents > 0 => format!(
                "Part received: {} of {}. Send the remaining {}.",
                euro_money(p.euro_received_cents),
                euro_money(p.euro_cents),
                euro_money(p.euro_cents.saturating_sub(p.euro_received_cents))
            ),
            AWAITING if pays_later(&p.method) => {
                format!("Waiting for {} to pay the site", p.method_name())
            }
            AWAITING if in_euro(&p.method) => "Waiting for your bank transfer".into(),
            AWAITING => "Waiting for your PayPal payment".into(),
            "returned" => format!("Returned: {}", p.decline),
            PROCESSING if p.method == ACH && p.funds_at > 0 => format!(
                "The bank debit settled; the payment counts on {}",
                date(p.funds_at)
            ),
            PROCESSING if p.method == ACH => "The bank debit is on its way".into(),
            PROCESSING => "The card is being authorized".into(),
            PAID => format!("Paid {}", stamp(p.paid)),
            FAILED => format!("Payment failed: {}", p.decline),
            "expired" => "Expired: the payment never arrived".into(),
            other => format!("Payment {other}"),
        };
        let mut body = vec![
            el("h1")
                .id("lead")
                .class("lead")
                .text(format!("Payment {}", p.code)),
            el("p").id("pay-status").class("status").text(status),
            el("p").id("pay-for").class("fine").text(format!(
                "{} · {} · started {}",
                p.purpose_words(),
                p.method_name(),
                stamp(p.created)
            )),
            el("p")
                .id("pay-amount")
                .class("sub-lead")
                .text(if p.fee_cents > 0 {
                    format!(
                        "{} ({} and a {} transaction fee)",
                        money(p.charge_cents()),
                        money(p.amount_cents),
                        money(p.fee_cents)
                    )
                } else {
                    money(p.amount_cents)
                }),
        ];
        let row = |id: &str, name: &str, value: &str| {
            div("tr")
                .child(span("c").text(name))
                .child(span("c wide").id(id).text(value))
        };
        let act = |id: &str, step: &str, text: &str| {
            self.act(id, &format!("/api/payments/{}/{step}", p.id), &[], text)
        };
        match (p.status.as_str(), p.method.as_str()) {
            (AWAITING, WIRE) => {
                let left = p.charge_cents().saturating_sub(p.received_cents);
                body.push(el("h2").text("Send the wire to"));
                body.push(
                    div("table")
                        .id("wire")
                        .child(row("wire-beneficiary", "Beneficiary", &rails.bank.holder))
                        .child(row("wire-bank", "Bank", &rails.bank.bank))
                        .child(row("wire-routing", "Routing number", &rails.bank.routing))
                        .child(row("wire-account", "Account number", &rails.bank.number))
                        .child(row("wire-amount", "Amount", &money(left)))
                        .child(row("wire-memo", "Memo (required)", &p.code)),
                );
                body.push(el("p").id("wire-note").class("fine").text(
                    "Write the memo exactly: it is how the site finds your payment. Your bank \
                     may charge its own fee for sending a wire. A wire sent on a business day \
                     before 17:00 arrives the same day.",
                ));
                body.push(act("check", "check", "I have sent it: check now"));
                body.push(
                    form("claim", format!("/api/payments/{}/claim", p.id), "post")
                        .class("stack")
                        .child(label(
                            "claim-reference",
                            "Sent without the memo? Enter the wire's reference (IMAD)",
                        ))
                        .child(text_input("claim-reference", "reference", ""))
                        .child(button("claim-go", "Match my wire").class("ghost")),
                );
                if p.received_cents == 0 {
                    body.push(act("cancel", "cancel", "Cancel this payment"));
                }
            }
            (AWAITING, APPLE | GOOGLE) => {
                // The network's sheet stands in for the device: the buyer confirms there
                // with a card they added to the wallet at their bank.
                let back = format!("http://{}/payment/{}", rails.host_or_www(), p.id);
                let url = href(
                    &format!("http://{}/wallet/pay", rails.cardnet.host),
                    &[
                        ("acquirer", rails.host.as_str()),
                        ("ref", p.id.as_str()),
                        ("return", back.as_str()),
                    ],
                );
                body.push(
                    self.lnk("sheet-go", &url, format!("Confirm in {}", p.method_name()))
                        .class("btn solid"),
                );
                body.push(el("p").id("sheet-note").class("fine").text(format!(
                    "{} asks you to confirm {} to {}. A card is added to the wallet at the                      bank that issued it.",
                    p.method_name(),
                    money(p.charge_cents()),
                    rails.merchant
                )));
                body.push(act("check", "check", "I have confirmed: check now"));
                body.push(act("cancel", "cancel", "Cancel this payment"));
            }
            (AWAITING, KLARNA | AFTERPAY) => {
                let back = format!("http://{}/payment/{}", rails.host_or_www(), p.id);
                let charge = p.charge_cents();
                let dollars = format!("{}.{:02}", charge / 100, charge % 100);
                if let Some(l) = rails.later.get(&p.method) {
                    let url = href(
                        &format!("http://{}/checkout", l.host),
                        &[
                            ("merchant", l.merchant.as_str()),
                            ("ref", p.code.as_str()),
                            ("amount", dollars.as_str()),
                            ("return", back.as_str()),
                        ],
                    );
                    body.push(
                        self.lnk("later-go", &url, format!("Continue to {}", l.name))
                            .class("btn solid"),
                    );
                    body.push(el("p").id("later-note").class("fine").text(format!(
                        "Choose a plan at {}. It pays the site {} by bank transfer, which \
                         arrives on the next banking day; the order is paid then.",
                        l.name,
                        money(charge)
                    )));
                }
                body.push(act("check", "check", "I have chosen a plan: check now"));
                body.push(act("cancel", "cancel", "Cancel this payment"));
            }
            (AWAITING, IDEAL | SOFORT | TRUSTLY | SEPA) => {
                let left = p.euro_cents.saturating_sub(p.euro_received_cents);
                let euros = format!("{}.{:02}", left / 100, left % 100);
                let back = format!("http://{}/payment/{}", rails.host_or_www(), p.id);
                if let Some(host) = rails.transfer_hosts.get(&p.method) {
                    let url = href(
                        &format!("http://{host}/pay"),
                        &[
                            ("iban", rails.euro.number.as_str()),
                            ("name", rails.euro.holder.as_str()),
                            ("amount", euros.as_str()),
                            ("reference", p.code.as_str()),
                            ("merchant", rails.merchant.as_str()),
                            ("return", back.as_str()),
                        ],
                    );
                    body.push(
                        self.lnk(
                            "transfer-go",
                            &url,
                            format!("Continue to {}", p.method_name()),
                        )
                        .class("btn solid"),
                    );
                }
                body.push(el("h2").text("The transfer"));
                body.push(
                    div("table")
                        .id("sepa")
                        .child(row("sepa-beneficiary", "Beneficiary", &rails.euro.holder))
                        .child(row("sepa-bank", "Bank", &rails.euro.bank))
                        .child(row("sepa-iban", "IBAN", &rails.euro.number))
                        .child(row("sepa-amount", "Amount", &euro_money(left)))
                        .child(row("sepa-reference", "Reference (required)", &p.code)),
                );
                body.push(el("p").id("sepa-note").class("fine").text(format!(
                    "{} is {} at the site's rate. Write the reference exactly: it is how the \
                     site finds your transfer.",
                    money(p.charge_cents()),
                    euro_money(p.euro_cents)
                )));
                body.push(act("check", "check", "I have paid: check now"));
                if p.euro_received_cents == 0 {
                    body.push(act("cancel", "cancel", "Cancel this payment"));
                }
            }
            (AWAITING, _) => {
                let left = p.charge_cents().saturating_sub(p.received_cents);
                let dollars = format!("{}.{:02}", left / 100, left % 100);
                let back = format!("http://{}/payment/{}", rails.host_or_www(), p.id);
                let url = href(
                    &format!("http://{}/send", rails.wallet.host),
                    &[
                        ("to", rails.wallet.number.as_str()),
                        ("amount", dollars.as_str()),
                        ("memo", p.code.as_str()),
                        ("merchant", rails.merchant.as_str()),
                        ("return", back.as_str()),
                    ],
                );
                body.push(
                    self.lnk("wallet-go", &url, "Continue to PayPal")
                        .class("btn solid"),
                );
                body.push(el("p").id("wallet-note").class("fine").text(format!(
                    "Send {} to the site's PayPal account {} with the memo {}.",
                    money(left),
                    rails.wallet.number,
                    p.code
                )));
                body.push(act("check", "check", "I have paid: check now"));
                if p.received_cents == 0 {
                    body.push(act("cancel", "cancel", "Cancel this payment"));
                }
            }
            (PROCESSING, ACH) => {
                body.push(el("p").id("ach-note").class("fine").text(format!(
                    "{} will be taken from the account ending {} at the bank with routing                      number {}. The debit settles on the next banking day; if your bank                      sends it back the payment fails and the order stays unpaid.",
                    money(p.charge_cents()),
                    p.last4,
                    p.sender_routing
                )));
                body.push(act("check", "check", "Check the debit now"));
            }
            (PROCESSING, _) => body.push(act("check", "check", "Check again")),
            (PAID, _) => {
                let reference = match p.method.as_str() {
                    WIRE => format!("Wire reference {}", p.reference),
                    CARD => format!(
                        "Card ending {} · authorization {} · network reference {}",
                        p.last4, p.auth_code, p.reference
                    ),
                    WALLET => format!("PayPal reference {}", p.reference),
                    ACH => format!(
                        "Bank account ending {} · ACH trace {}",
                        p.last4, p.reference
                    ),
                    KLARNA | AFTERPAY => format!(
                        "Paid to the site by {} · ACH trace {}",
                        p.method_name(),
                        p.reference
                    ),
                    IDEAL | SOFORT | TRUSTLY | SEPA => format!(
                        "{} received from {} · reference {}",
                        euro_money(p.euro_received_cents),
                        p.sender_name,
                        p.reference
                    ),
                    APPLE | GOOGLE => format!(
                        "{} · authorization {} · network reference {}",
                        p.method_name(),
                        p.auth_code,
                        p.reference
                    ),
                    _ => {
                        let due = s.orders.get(&p.order).map_or(0, |o| o.due);
                        format!("Pay Later: due {}", date(due))
                    }
                };
                body.push(el("p").id("pay-reference").class("fine").text(reference));
            }
            (FAILED | "expired" | "cancelled" | "returned", _) => {
                let mut pairs = Vec::new();
                for (k, v) in [
                    ("order", &p.order),
                    ("freight", &p.freight),
                    ("membership", &p.membership),
                ] {
                    if !v.is_empty() {
                        pairs.push((k, v.as_str()));
                    }
                }
                if !matches!(
                    p.purpose.as_str(),
                    INITIAL | BALANCE | FULL | "freight" | "membership"
                ) {
                    pairs.push(("for", p.purpose.as_str()));
                }
                body.push(
                    self.lnk(
                        "retry",
                        &href("/payment/checkout", &pairs),
                        "Pay another way",
                    )
                    .class("btn solid"),
                );
            }
            _ => {}
        }
        if !p.refunds.is_empty() {
            body.push(el("h2").text("Refunds"));
            body.push(
                el("ol")
                    .class("events")
                    .each(p.refunds.iter().enumerate(), |(n, leg)| {
                        el("li").child(span("").id(format!("leg-{n}")).text(format!(
                            "{} · {} sent back{} · {}{}",
                            stamp(leg.tick),
                            money(leg.amount_cents),
                            if leg.fee_cents > 0 {
                                format!(" and the {} transaction fee", money(leg.fee_cents))
                            } else {
                                String::new()
                            },
                            match leg.status.as_str() {
                                "done" => "Sent",
                                FAILED => "Failed",
                                _ => "Processing",
                            },
                            if leg.why.is_empty() {
                                String::new()
                            } else {
                                format!(" · {}", leg.why)
                            }
                        )))
                    }),
            );
        }
        body.push(
            self.lnk(
                "to-order",
                &Self::paid_for_url(&p.order, &p.freight, &p.membership),
                "Back",
            )
            .class("btn"),
        );
        self.desk(&format!("Payment {}", p.code), "pay", body)
    }
    /// The payments of one order, as its page lists them: `pm-<id>` links.
    pub(crate) fn payments_of(&self, order: &str) -> Vec<Html> {
        let s = self.s;
        let mut mine: Vec<&Payment> = s
            .payments
            .values()
            .filter(|p| p.order == order && p.status != "cancelled")
            .collect();
        mine.sort_by(|a, b| (a.created, &a.id).cmp(&(b.created, &b.id)));
        if mine.is_empty() {
            return vec![];
        }
        let visible = |p: &Payment| p.payer == self.actor;
        let mut out = Vec::new();
        let owed = s.returned_owed(order);
        if owed > 0 && s.orders.get(order).is_some_and(|o| o.buyer == self.actor) {
            out.push(el("p").id("returned-owed").class("status").text(format!(
                "A bank debit for this order was returned: {} is owed again.",
                money(owed)
            )));
            out.push(self.go(
                "pay-returned",
                "/payment/checkout",
                &[("order", order)],
                "Pay the returned amount",
            ));
        }
        out.extend(vec![
            el("h2").text("Payments"),
            el("ul").class("payments").each(mine, |p| {
                let line = format!(
                    "{} · {} · {} · {}{}",
                    p.purpose_words(),
                    p.method_name(),
                    money(p.amount_cents),
                    match p.status.as_str() {
                        PAID => format!("paid {}", date(p.paid)),
                        AWAITING => "waiting for the payment".into(),
                        PROCESSING => "being authorized".into(),
                        other => other.to_owned(),
                    },
                    if p.refunded_cents > 0 {
                        format!(" · {} refunded", money(p.refunded_cents))
                    } else {
                        String::new()
                    }
                );
                el("li").child(if visible(p) {
                    self.lnk(&format!("pm-{}", p.id), &format!("/payment/{}", p.id), line)
                } else {
                    span("").id(format!("pm-{}", p.id)).text(line)
                })
            }),
        ]);
        out
    }
}
impl Rails {
    /// The host the pages are read on: the `www.` name when the site has a bare one.
    fn host_or_www(&self) -> String {
        if self.host.is_empty() || self.host.starts_with("www.") {
            self.host.clone()
        } else {
            format!("www.{}", self.host)
        }
    }
}
