//! An order's life on the wholesale marketplace, from the terms the two sides agree to the
//! money leaving the site: a draft one side writes and the other confirms, the initial
//! payment and the balance, production, inspection, shipment on a trade term, customs,
//! delivery, receipt, the guarantees, a dispute, and the payout to the store.
//!
//! The money itself moves in `wholesale_pay.rs`; this file says what is owed and what a
//! payment that arrived changes.
use crate::wholesale::{date, Params};
use crate::wholesale::{CLOSED, COMPLETED, TO_CONFIRM, TO_RECEIVE, TO_SHIP, UNPAID};
use crate::wholesale_view::WView;
use crate::{money, Attachment, Order, OrderItem, Payment, ShopState};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::{ServiceContext, ServiceEffect};
use cw_service_common as web;
use cw_service_common::civil::DAY_US;
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod after;
mod view;
use after::{DISPUTE_KINDS, INSPECTIONS, PRODUCTION_STAGES};

/// The trade terms an order may be on, and who carries what under each: the term, what
/// it means on the page, whether the supplier pays the main freight, and whether the
/// supplier pays import duties and taxes.
pub const INCOTERMS: &[(&str, &str, bool, bool)] = &[
    (
        "EXW",
        "Ex Works: the buyer collects at the factory and pays all freight, duties and taxes",
        false,
        false,
    ),
    (
        "FOB",
        "Free On Board: the supplier delivers to the port of loading; the buyer pays the freight from there, duties and taxes",
        false,
        false,
    ),
    (
        "CIF",
        "Cost, Insurance and Freight: the supplier pays freight and insurance to the destination port; the buyer pays duties and taxes",
        true,
        false,
    ),
    (
        "DDP",
        "Delivered Duty Paid: the supplier delivers to the door and pays freight, duties and taxes",
        true,
        true,
    ),
];
/// When the balance of an order paid in two parts falls due.
pub(crate) const BEFORE_SHIPMENT: &str = "before-shipment";
pub(crate) const AFTER_DELIVERY: &str = "after-delivery";
/// The purposes of a payment for the goods of an order.
pub(crate) const INITIAL: &str = "initial";
pub(crate) const BALANCE: &str = "balance";
pub(crate) const FULL: &str = "full";

/// What the two sides agreed for one order, and what happened under it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Trade {
    /// Who wrote the draft, and when; when the other side confirmed it; and what the
    /// buyer asked to have changed first.
    pub drafted_by: String,
    pub drafted: u64,
    pub confirmed: u64,
    pub change_request: String,
    /// One of [`INCOTERMS`]; empty for an order placed straight from a listing.
    pub incoterm: String,
    /// `Express`, `Air freight` or `Sea freight`.
    pub ship_method: String,
    /// The supplier dispatches within this many days of the first payment.
    pub ship_days: u64,
    /// The tick that promise falls on, set when the first payment arrives; and the tick
    /// delivery is guaranteed by (0: no delivery guarantee).
    pub ship_by: u64,
    pub deliver_by: u64,
    pub shipping_cents: u64,
    /// The share paid first; 0 and 100 are an order paid in one payment.
    pub deposit_percent: u64,
    /// `before-shipment` or `after-delivery`, and for the second the days allowed.
    pub balance_due: String,
    pub balance_days: u64,
    /// What the goods must meet, in the buyer's words.
    pub requirements: String,
    pub destination: String,
    pub production: Vec<Update>,
    /// When the supplier said the goods are ready to ship.
    pub ready: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inspection: Option<Inspection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shipment: Option<Shipment>,
    /// When the buyer confirmed receipt, and when the site confirms it for them.
    pub received: u64,
    pub auto_confirm: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim: Option<Claim>,
    #[serde(skip_serializing_if = "crate::is_default")]
    pub payout: Payout,
    /// The disputes of this order that are over, oldest first (the open one is the
    /// order's `dispute`); and who has postponed the automatic confirmation of receipt
    /// (`buyer`, `supplier`: once each).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cases: Vec<crate::wholesale::Dispute>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extended: Vec<String>,
}
/// One production update from the store.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Update {
    pub tick: u64,
    pub by: String,
    /// `Materials prepared`, `In production`, `Quality check`, `Packed`, `Ready to ship`.
    pub stage: String,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment: Option<Attachment>,
}
/// An inspection of the goods by the site's inspection service before they ship.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Inspection {
    /// `During production`, `Pre-shipment`, `Container loading`.
    pub kind: String,
    pub fee_cents: u64,
    /// `Requested` (to be paid), `Scheduled`, `Passed`, `Failed`.
    pub status: String,
    pub requested: u64,
    pub scheduled_for: u64,
    pub reported: u64,
    pub inspector: String,
    pub report: String,
    pub payment: String,
    /// What the inspector will find, when a world decides it before the report is
    /// issued: `Failed` fails the report (with `report` as its words); anything else
    /// passes it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub result: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Shipment {
    pub carrier: String,
    pub tracking: String,
    pub method: String,
    pub shipped: u64,
    /// When it is expected at the door.
    pub eta: u64,
    pub events: Vec<TrackEvent>,
    pub customs: Customs,
    pub delivered: u64,
    /// The buyer's own freight order, on a term where the buyer arranges the freight.
    pub freight: String,
    /// The next milestone of the journey (1 export clearance, 2 departure, 3 arrival,
    /// 4 import customs, 5 out for delivery, 6 delivery; 7 when it is delivered).
    #[serde(skip_serializing_if = "crate::zero")]
    pub stage: u64,
}
/// One line of a shipment's tracking.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TrackEvent {
    pub tick: u64,
    pub place: String,
    pub what: String,
}
/// Import clearance at the destination.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Customs {
    /// Empty before the goods arrive, then `Clearance in progress`, `Duties due`,
    /// `Held` (with `hold_reason`) or `Cleared`.
    pub status: String,
    pub entry: String,
    pub duty_cents: u64,
    pub tax_cents: u64,
    /// `buyer` or `supplier`: who the term makes pay the duties and taxes.
    pub payer: String,
    pub payment: String,
    pub hold_reason: String,
    pub cleared: u64,
    /// What the buyer sent customs to lift a hold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<Attachment>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub document_note: String,
}
/// Compensation under a guarantee: `late-shipment` or `late-delivery`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Claim {
    pub kind: String,
    pub days_late: u64,
    pub amount_cents: u64,
    pub tick: u64,
    /// `Refunded` (a late shipment's cancellation) or `Coupon issued` (a late
    /// delivery's compensation, with the coupon's id).
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub coupon: String,
}
/// What the site paid the store for an order.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Payout {
    /// `Sent` (to the store's bank), `Held` (the store named no bank account yet).
    pub status: String,
    pub amount_cents: u64,
    pub fee_cents: u64,
    pub tick: u64,
    pub reference: String,
    /// What the store owes back because the buyer was refunded after the payout, and
    /// how much of that the site has taken back (from what it held for the store, or
    /// from a later payout).
    #[serde(skip_serializing_if = "crate::zero")]
    pub clawback_cents: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub recovered_cents: u64,
}
/// Something one side showed in a dispute.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Evidence {
    pub by: String,
    /// `buyer` or `supplier`.
    pub side: String,
    pub tick: u64,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<Attachment>,
}
/// An offer to settle a dispute.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Proposal {
    pub id: String,
    pub by: String,
    pub side: String,
    pub refund_cents: u64,
    pub return_goods: bool,
    pub text: String,
    pub tick: u64,
    /// `Open`, `Accepted`, `Rejected`.
    pub state: String,
}
/// The platform's ruling on an escalated dispute.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Decision {
    pub refund_cents: u64,
    pub text: String,
    pub tick: u64,
}

/// The terms a draft or a quote names, as a form or a JSON body gives them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Terms {
    pub incoterm: String,
    pub ship_method: String,
    pub ship_days: u64,
    pub shipping_cents: u64,
    pub deposit_percent: u64,
    pub balance_due: String,
    pub balance_days: u64,
    pub requirements: String,
    pub destination: String,
}
impl Terms {
    /// Checks the terms and fills what was left out.
    pub(crate) fn checked(mut self) -> std::result::Result<Self, String> {
        self.incoterm = self.incoterm.trim().to_ascii_uppercase();
        if !self.incoterm.is_empty() && !INCOTERMS.iter().any(|(t, ..)| *t == self.incoterm) {
            return Err("the trade term is one of EXW, FOB, CIF and DDP".into());
        }
        let method = self.ship_method.trim().to_ascii_lowercase();
        self.ship_method = match method.as_str() {
            "" | "express" => "Express",
            "air" | "air freight" => "Air freight",
            "sea" | "sea freight" | "ocean" => "Sea freight",
            _ => return Err("shipping is Express, Air freight or Sea freight".into()),
        }
        .to_owned();
        if self.deposit_percent > 100 {
            return Err("the initial payment is a share of 100".into());
        }
        if self.deposit_percent == 0 {
            self.deposit_percent = 100;
        }
        self.balance_due = match self.balance_due.trim() {
            "" | BEFORE_SHIPMENT => BEFORE_SHIPMENT,
            AFTER_DELIVERY => AFTER_DELIVERY,
            _ => return Err("the balance is due before-shipment or after-delivery".into()),
        }
        .to_owned();
        if self.balance_due == AFTER_DELIVERY && self.balance_days == 0 {
            self.balance_days = 7;
        }
        if self.ship_days == 0 {
            self.ship_days = 15;
        }
        Ok(self)
    }
}

impl Order {
    /// Goods and shipping less the coupon: everything the buyer pays the store for.
    pub fn grand_cents(&self) -> u64 {
        (self.total_cents + self.trade.shipping_cents).saturating_sub(self.discount_cents)
    }
    /// Whether the order is paid in two parts.
    pub fn in_two_parts(&self) -> bool {
        (1..100).contains(&self.trade.deposit_percent)
    }
    /// The first part of an order paid in two; the whole of any other.
    pub fn initial_cents(&self) -> u64 {
        if self.in_two_parts() {
            (self.grand_cents() * self.trade.deposit_percent).div_ceil(100)
        } else {
            self.grand_cents()
        }
    }
    pub fn balance_cents(&self) -> u64 {
        self.grand_cents() - self.initial_cents()
    }
}

impl ShopState {
    /// What has arrived for the goods of an order, across its payments.
    pub fn paid_for(&self, order: &str) -> u64 {
        self.payments
            .values()
            .filter(|p| p.order == order && p.settled() && p.for_goods())
            .map(|p| p.amount_cents)
            .sum()
    }
    fn part_paid(&self, order: &str, purpose: &str) -> bool {
        self.payments
            .values()
            .any(|p| p.order == order && p.purpose == purpose && p.settled())
    }
    /// Whether the balance of an order paid in two parts is still owed.
    pub fn balance_open(&self, o: &Order) -> bool {
        o.in_two_parts() && o.balance_cents() > 0 && !self.part_paid(&o.id, BALANCE)
    }
    /// The part of an order's price the buyer can pay now: its purpose and amount.
    /// `None` when nothing is payable at this step.
    pub fn installment(&self, o: &Order) -> Option<(&'static str, u64)> {
        match o.status.as_str() {
            UNPAID if o.in_two_parts() => Some((INITIAL, o.initial_cents())),
            UNPAID => Some((FULL, o.grand_cents())),
            TO_SHIP | TO_RECEIVE if self.balance_open(o) => {
                // Before shipment the balance is payable once the goods are ready; after
                // delivery, once the buyer has them.
                let now = if o.trade.balance_due == AFTER_DELIVERY {
                    o.trade.received > 0
                } else {
                    o.trade.ready > 0 || o.status == TO_RECEIVE
                };
                now.then(|| (BALANCE, o.balance_cents()))
            }
            _ => None,
        }
    }
    /// Where an order stands, in the words its page prints under the status.
    pub fn step(&self, o: &Order) -> String {
        let pending = self
            .payments
            .values()
            .any(|p| p.order == o.id && p.open() && p.for_goods());
        let t = &o.trade;
        match o.status.as_str() {
            TO_CONFIRM if self.runs_order(&t.drafted_by, o) => {
                "Waiting for the buyer to confirm".into()
            }
            TO_CONFIRM => "Waiting for the supplier to confirm".into(),
            UNPAID if pending => "Payment processing".into(),
            UNPAID if o.in_two_parts() => "Waiting for the initial payment".into(),
            UNPAID => "Waiting for payment".into(),
            TO_SHIP => {
                if self.balance_open(o) && t.balance_due != AFTER_DELIVERY && t.ready > 0 {
                    if pending {
                        "Balance payment processing".into()
                    } else {
                        "Waiting for the balance payment".into()
                    }
                } else if t.ready > 0 {
                    "Ready to ship".into()
                } else if let Some(u) = t.production.last() {
                    format!("In production: {}", u.stage)
                } else {
                    "Waiting for the supplier to ship".into()
                }
            }
            TO_RECEIVE => match &t.shipment {
                Some(sh) if sh.delivered > 0 && t.received > 0 && self.balance_open(o) => {
                    if pending {
                        "Balance payment processing".into()
                    } else {
                        "Waiting for the balance payment".into()
                    }
                }
                Some(sh) if sh.delivered > 0 => "Delivered: confirm receipt".into(),
                Some(sh) if !sh.customs.status.is_empty() && sh.customs.cleared == 0 => {
                    format!("Customs: {}", sh.customs.status)
                }
                Some(_) => "In transit".into(),
                None => "Waiting for the buyer to confirm receipt".into(),
            },
            crate::wholesale::IN_DISPUTE => match o.dispute.as_ref().map(|d| d.status.as_str()) {
                Some("Escalated") => "Dispute: the platform decides".into(),
                Some("Awaiting return") => "Dispute: awaiting the return of the goods".into(),
                _ => "Dispute: the two sides negotiate".into(),
            },
            other => other.to_owned(),
        }
    }
    fn runs_order(&self, actor: &str, o: &Order) -> bool {
        self.suppliers
            .get(&o.supplier)
            .is_some_and(|s| s.runs(actor))
    }

    // ---- a draft and its confirmation ----------------------------------------------
    /// A store drafts an order for a buyer: the lines, the price and the terms. Nothing
    /// is owed and no stock is held until the buyer confirms it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draft_order(
        &mut self,
        actor: &str,
        buyer: &str,
        product: &str,
        title: &str,
        qty: u64,
        price_cents: u64,
        terms: Terms,
        inquiry: &str,
        tick: u64,
    ) -> std::result::Result<Order, String> {
        let store = self
            .store_of(actor)
            .ok_or("only a supplier drafts an order")?
            .id
            .clone();
        if buyer.trim().is_empty() || self.runs(buyer, &store) {
            return Err("name the buyer the order is for".into());
        }
        if qty == 0 || price_cents == 0 {
            return Err("a quantity and a unit price are required".into());
        }
        let terms = terms.checked()?;
        let (product, title) = match self.products.get(product) {
            Some(p) if p.supplier == store => (p.id.clone(), p.title.clone()),
            Some(_) => return Err("unknown listing".into()),
            None if !title.trim().is_empty() => (String::new(), title.trim().to_owned()),
            None => return Err("name a listing or describe the goods".into()),
        };
        let total = price_cents
            .checked_mul(qty)
            .ok_or("the order is too large")?;
        let id = self.take_order_id("");
        let mut order = Order {
            confirmation: crate::confirmation("TA", buyer, &id),
            id: id.clone(),
            buyer: buyer.to_owned(),
            tick,
            items: vec![OrderItem {
                product,
                title,
                qty,
                price_cents,
                ..OrderItem::default()
            }],
            total_cents: total,
            status: TO_CONFIRM.into(),
            supplier: store,
            inquiry: inquiry.to_owned(),
            ..Order::default()
        };
        order.trade = Trade {
            drafted_by: actor.to_owned(),
            drafted: tick.max(1),
            ..Trade::default()
        };
        order.set_terms(terms);
        order.note(tick, actor, "Order drafted by the supplier");
        self.orders.insert(id, order.clone());
        Ok(order)
    }
    /// The store rewrites its draft while the buyer has not confirmed it.
    pub(crate) fn revise_draft(
        &mut self,
        actor: &str,
        order: &str,
        qty: u64,
        price_cents: u64,
        terms: Terms,
        tick: u64,
    ) -> std::result::Result<Order, String> {
        let found = self.orders.get(order).ok_or("unknown order")?;
        if !self.runs(actor, &found.supplier) {
            return Err("unknown order".into());
        }
        if found.status != TO_CONFIRM {
            return Err("only a draft can be changed".into());
        }
        if qty == 0 || price_cents == 0 {
            return Err("a quantity and a unit price are required".into());
        }
        let terms = terms.checked()?;
        let o = self.orders.get_mut(order).ok_or("unknown order")?;
        if let Some(item) = o.items.first_mut() {
            item.qty = qty;
            item.price_cents = price_cents;
        }
        o.total_cents = price_cents
            .checked_mul(qty)
            .ok_or("the order is too large")?;
        o.set_terms(terms);
        o.trade.change_request.clear();
        o.trade.drafted_by = actor.to_owned();
        o.note(tick, actor, "Draft revised by the supplier");
        Ok(o.clone())
    }
    /// The answer to a draft, from the side that did not write it: `confirm` (the stock is
    /// held and the first payment falls due), `decline` (the order closes), or `change`
    /// with what should differ. A store's draft is the buyer's to answer; an order a buyer
    /// submitted for goods that have no listing price is the store's.
    pub(crate) fn answer_draft(
        &mut self,
        actor: &str,
        order: &str,
        step: &str,
        text: &str,
        tick: u64,
    ) -> std::result::Result<Order, String> {
        let found = self
            .orders
            .get(order)
            .filter(|o| o.buyer == actor || self.runs(actor, &o.supplier))
            .ok_or("unknown order")?
            .clone();
        if found.status != TO_CONFIRM {
            return Err(format!(
                "the order is {}",
                found.status.to_ascii_lowercase()
            ));
        }
        let by_store = self.runs(&found.trade.drafted_by, &found.supplier);
        let answers = if by_store {
            found.buyer == actor
        } else {
            self.runs(actor, &found.supplier)
        };
        if !answers {
            return Err("the other side answers this draft".into());
        }
        let who = if by_store { "buyer" } else { "supplier" };
        match step {
            "confirm" => {
                for item in &found.items {
                    if let Some(p) = self.products.get(&item.product) {
                        if item.qty > p.stock {
                            return Err(format!("only {} in stock", p.stock));
                        }
                    }
                }
                for item in &found.items {
                    if let Some(p) = self.products.get_mut(&item.product) {
                        p.stock -= item.qty;
                        p.sold += item.qty;
                    }
                }
                if let Some(i) = self.inquiries.get_mut(&found.inquiry) {
                    i.status = "Ordered".into();
                }
            }
            "decline" => {}
            "change" if text.trim().is_empty() => {
                return Err("say what should change".into());
            }
            "change" => {}
            _ => return Err("unknown order".into()),
        }
        let o = self.orders.get_mut(order).ok_or("unknown order")?;
        match step {
            "confirm" => {
                o.status = UNPAID.into();
                o.trade.confirmed = tick.max(1);
                o.note(tick, actor, format!("Order confirmed by the {who}"));
            }
            "decline" => {
                o.status = CLOSED.into();
                o.note(
                    tick,
                    actor,
                    format!("Draft declined by the {who}; the order is closed"),
                );
            }
            _ => {
                o.trade.change_request = text.trim().to_owned();
                o.note(tick, actor, format!("Changes requested: {}", text.trim()));
            }
        }
        Ok(o.clone())
    }

    // ---- what a payment that arrived changes ---------------------------------------
    /// A payment for an order's goods arrived.
    pub(crate) fn goods_paid(&mut self, p: &Payment, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let lead_days = self
            .orders
            .get(&p.order)
            .and_then(|o| o.items.first())
            .and_then(|i| self.products.get(&i.product))
            .map_or(15, |listing| listing.lead_days);
        let Some(o) = self.orders.get_mut(&p.order) else {
            return;
        };
        let how = p.method_words();
        match p.purpose.as_str() {
            BALANCE => {
                o.note(
                    tick,
                    &p.payer,
                    format!("Balance of {} paid {how}", money(p.amount_cents)),
                );
                if o.status == TO_RECEIVE && o.trade.received > 0 {
                    self.complete(&p.order, tick, effects);
                }
            }
            purpose => {
                if o.status != UNPAID {
                    return;
                }
                o.status = TO_SHIP.into();
                o.paid = tick.max(1);
                o.paid_with = p.method.clone();
                // An order placed straight from a listing ships in the listing's lead time.
                if o.trade.ship_days == 0 {
                    o.trade.ship_days = lead_days.max(1);
                }
                o.trade.ship_by = tick + o.trade.ship_days * DAY_US;
                let what = if purpose == INITIAL {
                    "Initial payment of"
                } else {
                    "Paid"
                };
                let line = format!(
                    "{what} {} {how}; to be shipped by {}",
                    money(p.amount_cents),
                    date(o.trade.ship_by)
                );
                o.note(tick, &p.payer, line);
            }
        }
    }
    /// The order is done: the buyer has the goods and nothing is owed. The store is paid.
    pub(crate) fn complete(&mut self, order: &str, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let Some(o) = self.orders.get_mut(order) else {
            return;
        };
        o.status = COMPLETED.into();
        o.note(tick, "platform", "Order completed");
        self.pay_out(order, tick, effects);
    }
}
impl Order {
    pub(crate) fn set_terms(&mut self, t: Terms) {
        let trade = &mut self.trade;
        trade.incoterm = t.incoterm;
        trade.ship_method = t.ship_method;
        trade.ship_days = t.ship_days;
        trade.shipping_cents = t.shipping_cents;
        trade.deposit_percent = t.deposit_percent;
        trade.balance_due = t.balance_due;
        trade.balance_days = t.balance_days;
        trade.requirements = t.requirements.trim().to_owned();
        trade.destination = t.destination.trim().to_owned();
    }
}

/// A payment of this module's arrived (`duties`, `inspection`, `freight`).
pub(crate) fn settled(s: &mut ShopState, p: &Payment, tick: u64, effects: &mut Vec<ServiceEffect>) {
    s.side_paid(p, tick, effects);
}
/// A page of this module, or `None` for a path that is not its. The pages of an order's
/// life (`/order/<id>`, the refunds, reviews, logistics and inspection pages) are older
/// than this hook and are routed by `wholesale.rs`; they are drawn in `view.rs`.
pub(crate) fn page(_view: &WView, _parts: &[&str]) -> Option<Result<HttpResponse>> {
    None
}
/// A `GET` that answers with data (`/api/...`).
pub(crate) fn get(
    s: &ShopState,
    c: &ServiceContext,
    r: &HttpRequest,
    parts: &[&str],
) -> Option<Result<HttpResponse>> {
    after::get(s, c, r, parts)
}
/// The terms of a draft, as a form or a JSON body names them.
pub(crate) fn terms_of(b: &Value) -> std::result::Result<Terms, String> {
    let text = |k: &str| web::text(b, k);
    let number = |k: &str| web::number(b, k).unwrap_or(0);
    let shipping = match text("shipping").trim() {
        "" => 0,
        price => crate::wholesale::cents(price)?,
    };
    Ok(Terms {
        incoterm: text("incoterm"),
        ship_method: text("ship_method"),
        ship_days: number("ship_days"),
        shipping_cents: shipping,
        deposit_percent: number("deposit_percent"),
        balance_due: text("balance_due"),
        balance_days: number("balance_days"),
        requirements: text("requirements"),
        destination: text("destination"),
    })
}
/// What a `POST` answers: the record for a JSON client and the page a form goes on to,
/// or why it was refused.
pub(crate) type Outcome = std::result::Result<(Value, (String, Params)), String>;
fn order_page(o: Order) -> (Value, (String, Params)) {
    let next = (format!("/order/{}", o.id), Params::new());
    (serde_json::json!(o), next)
}
/// A `POST` of this module: the record and the page a form goes on to.
pub(crate) fn post(
    s: &mut ShopState,
    c: &ServiceContext,
    r: &HttpRequest,
    parts: &[&str],
    b: &Value,
    effects: &mut Vec<ServiceEffect>,
) -> Option<Outcome> {
    let actor = c.actor.as_str();
    let text = |k: &str| web::text(b, k);
    let number = |k: &str| web::number(b, k).unwrap_or(0);
    let tick = c.tick;
    Some(match parts {
        // A store drafts an order for a buyer; the buyer answers it.
        ["api", "seller", "orders"] => crate::wholesale::cents(&text("price"))
            .and_then(|price| {
                let terms = terms_of(b)?;
                s.draft_order(
                    actor,
                    &text("buyer"),
                    &text("product"),
                    &text("title"),
                    number("qty"),
                    price,
                    terms,
                    &text("inquiry"),
                    tick,
                )
            })
            .map(order_page),
        ["api", "seller", "orders", id] => crate::wholesale::cents(&text("price"))
            .and_then(|price| {
                let terms = terms_of(b)?;
                s.revise_draft(actor, id, number("qty"), price, terms, tick)
            })
            .map(order_page),
        ["api", "orders", id, step @ ("confirm" | "decline" | "change")] => s
            .answer_draft(actor, id, step, &text("text"), tick)
            .map(order_page),
        _ => return after::post(s, c, r, parts, b, effects),
    })
}
/// A timer of this module (`trade:<what>:<id>`). Returns what to schedule next.
pub(crate) fn on_timer(s: &mut ShopState, token: &str, tick: u64) -> Vec<ServiceEffect> {
    s.trade_timer(token, tick)
}
