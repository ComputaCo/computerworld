//! `mode: wholesale`: alibaba.com, a marketplace between companies. A supplier lists products
//! with a minimum order and a price by quantity; a buyer searches products or manufacturers
//! (by words, by a picture, or by asking in AI Mode), chats with a supplier in the messenger,
//! sends an inquiry or posts a request for quotation, and places an order the site holds
//! payment for until the goods are received. Around the order sit what a buyer's account has
//! on the real site: coupons, payment terms, transactions, disputes and refunds, reviews,
//! freight with a forwarder, products to sell on, and the account's own settings. A
//! supplier's `members` are the actors who run its store: they list, edit and delist
//! products, answer inquiries and messages, ship orders, settle disputes and reply to
//! reviews under `/seller`.
//!
//! Every collection is a map by id, so a world can change one listing, add one message or
//! move one order with a merge patch of the state (`patch_service_state`) and a page shows it
//! on the next request. Message ids are zero-padded (`m0007`) so the map's order is the
//! conversation's order. Times are the world clock's, printed as dates.
use crate::wholesale_view::WView;
use crate::{tokens, Order, OrderItem, Product, ShopState};
use crate::{Attachment, Card, Decision, Evidence, Membership, PayoutBank, Proposal, StorePage};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::{ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_common as web;
use cw_service_common::civil::civil;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// What a factory can do, as the manufacturer search filters on it: seed key and label.
pub const CAPABILITIES: &[(&str, &str)] = &[
    ("low-moq", "Low MOQ for customization"),
    ("sample", "Sample-based customization"),
    ("quality-certified", "Quality management certified"),
    ("minor-customization", "Minor customization"),
    ("full-customization", "Full customization"),
    ("rnd", "R&D capabilities"),
    ("fortune-500", "Suppliers Fortune 500 companies"),
];
/// An order's life. Payment is held by the site from `To be shipped` until `Completed`.
pub(crate) const TO_CONFIRM: &str = "To be confirmed";
pub(crate) const UNPAID: &str = "Unpaid";
pub(crate) const TO_SHIP: &str = "To be shipped";
pub(crate) const TO_RECEIVE: &str = "To be received";
pub(crate) const IN_DISPUTE: &str = "In dispute";
pub(crate) const COMPLETED: &str = "Completed";
pub(crate) const CLOSED: &str = "Closed";
/// A freight order starts here and then moves through an order's own steps.
pub(crate) const AWAITING_QUOTE: &str = "Waiting for forwarder's quote";
/// The tabs of an order list: slug, the tab's words, the statuses under it.
pub(crate) const STATUSES: &[(&str, &str, &[&str])] = &[
    ("unpaid", "Unpaid", &[TO_CONFIRM, UNPAID]),
    ("to-ship", "To be shipped", &[TO_SHIP]),
    ("to-receive", "To be received", &[TO_RECEIVE]),
    ("in-dispute", "In dispute", &[IN_DISPUTE]),
    ("completed", "Completed/Closed", &[COMPLETED, CLOSED]),
];
/// How freight moves: the service, cents per kilogram, days in transit, the forwarder.
pub(crate) const FREIGHT: &[(&str, u64, u64, &str)] = &[
    ("Express", 900, 5, "Kestrel Express"),
    ("Air freight", 550, 9, "Tidewater Air Cargo"),
    ("Sea freight", 120, 32, "Longreach Ocean Lines"),
];
pub(crate) const FREIGHT_MINIMUM_CENTS: u64 = 4500;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Supplier {
    pub id: String,
    pub name: String,
    /// `Guangdong, CN`: the province and the country code, as the site prints it.
    pub location: String,
    pub years: u64,
    pub staff: u64,
    pub area_sqm: u64,
    /// Online revenue in whole dollars; the page rounds it down (`$930K+`).
    pub revenue_usd: u64,
    pub verified: bool,
    /// The supplier answers within this many hours; 0 says nothing.
    pub response_hours: u64,
    pub rating_sum: u64,
    pub rating_count: u64,
    pub certifications: Vec<String>,
    /// Keys of [`CAPABILITIES`].
    pub capabilities: Vec<String>,
    /// The person who answers for the store when none of its `members` has written.
    pub contact: String,
    pub about: String,
    /// The actors who run this store.
    pub members: Vec<String>,
    /// The paid membership, the account the site pays the store into, the store's page,
    /// the competitors it watches, what the site holds for it, and its penalty points.
    #[serde(skip_serializing_if = "crate::is_default")]
    pub membership: Membership,
    #[serde(skip_serializing_if = "crate::is_default")]
    pub payout: PayoutBank,
    #[serde(skip_serializing_if = "crate::is_default")]
    pub page: StorePage,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub watching: Vec<String>,
    #[serde(skip_serializing_if = "crate::zero")]
    pub balance_cents: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub points: u64,
    /// Buyers' reviews of orders for goods that have no listing (made to a quotation).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<crate::Review>,
    /// What the store's messenger says by itself: a welcome line and an auto-reply.
    #[serde(skip_serializing_if = "crate::is_default")]
    pub messenger: crate::wholesale_chat::Messenger,
    /// What the store took out of its balance, oldest first; and when the platform closed
    /// the store (0: open).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub withdrawals: Vec<crate::Withdrawal>,
    #[serde(skip_serializing_if = "crate::zero")]
    pub closed: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PriceTier {
    pub min_qty: u64,
    pub price_cents: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Account {
    pub name: String,
    pub company: String,
    pub country: String,
    /// Where orders are delivered, as the header prints it (`90291`).
    pub postcode: String,
    pub email: String,
    /// What `Pay now` charges: a card's or an account's label, never its number.
    pub payment_method: String,
    /// Payment terms: how much may be owed at once, and the days an order has.
    pub terms_limit_cents: u64,
    pub terms_days: u64,
    /// `Submitted` once a tax exemption was applied for, with the id given.
    pub tax_status: String,
    pub tax_id: String,
    /// What the dropshipping set-up asked: orders a month and how products are listed.
    pub store_orders: String,
    pub store_listing: String,
    /// The account's own store, where it sells on what it imports: its name, the platform
    /// it runs on, what a cost is multiplied by for the retail price (in hundredths: 250
    /// is 2.5), and the imported listings pushed to it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub store_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub store_platform: String,
    #[serde(skip_serializing_if = "crate::zero")]
    pub store_multiplier: u64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub store_products: BTreeMap<String, crate::StoreListing>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Conversation {
    pub id: String,
    pub buyer: String,
    pub supplier: String,
    /// The listing the conversation started from, if it started from one.
    pub product: String,
    pub messages: BTreeMap<String, ChatMessage>,
    /// A group chat: the people added to it and the end each was added on (`buyer` or
    /// `supplier`), and the name the group was given.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub members: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// What the buyer thought of the service in this conversation, 1 to 5 (0: not rated),
    /// and when they said so.
    #[serde(skip_serializing_if = "crate::zero")]
    pub rating: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub rated: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ChatMessage {
    pub id: String,
    /// The actor who wrote it; empty for a seeded line of the supplier's `contact`.
    pub from: String,
    /// `buyer` or `supplier`.
    pub side: String,
    pub text: String,
    /// What `Translate` shows under the text, when the seed gives one.
    pub translation: String,
    pub tick: u64,
    /// The other side has opened the conversation since.
    pub read: bool,
    pub recalled: bool,
    /// A file sent with the message; a card (a listing, an order, a quotation, an
    /// invoice) shown in it; the message it answers; and what readers said of it
    /// (actor -> `helpful` or `unhelpful`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment: Option<Attachment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<Card>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reply_to: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub feedback: BTreeMap<String, String>,
    /// The store's messenger wrote it (a welcome line, an auto-reply), not a person: a
    /// response time leaves such a line out.
    #[serde(skip_serializing_if = "crate::off")]
    pub auto: bool,
    /// The language a person a model decides for wrote it in (`en`, `zh`), when it said.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lang: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Inquiry {
    pub id: String,
    pub buyer: String,
    /// The supplier asked; empty for a request for quotation, which every supplier sees.
    pub supplier: String,
    pub product: String,
    pub title: String,
    pub qty: u64,
    pub unit: String,
    pub text: String,
    pub tick: u64,
    /// `New`, `Quoted` once a supplier has answered, `Ordered` once a quote was taken.
    pub status: String,
    /// supplier id -> its quote.
    pub quotes: BTreeMap<String, Quote>,
    /// A request for quotation's own terms: the category it is filed under, the unit
    /// price hoped for, where and on what trade term it is to be delivered, when it stops
    /// taking quotes (0: when closed), the files sent with it, and when the buyer closed it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub category: String,
    #[serde(skip_serializing_if = "crate::zero")]
    pub target_cents: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub destination: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub incoterm: String,
    #[serde(skip_serializing_if = "crate::zero")]
    pub expires: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(skip_serializing_if = "crate::zero")]
    pub closed: u64,
    /// The variant of the listing the inquiry is about.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sku: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Quote {
    pub price_cents: u64,
    pub text: String,
    pub by: String,
    pub tick: u64,
    /// The rest of a quotation: the smallest order at this price, days to make it, the
    /// trade term the price is on, the shipping charged, the share paid first, when the
    /// quote lapses (0: never), what one sample costs (0: none), and its document.
    #[serde(skip_serializing_if = "crate::zero")]
    pub moq: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub lead_days: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub incoterm: String,
    #[serde(skip_serializing_if = "crate::zero")]
    pub shipping_cents: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub deposit_percent: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub valid_until: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub sample_cents: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub document: String,
}
/// One line of a listing's history: what its store changed, and when.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Change {
    pub tick: u64,
    pub by: String,
    pub what: String,
}
/// One line of an order's or a freight order's history.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OrderEvent {
    pub tick: u64,
    pub by: String,
    pub what: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Dispute {
    pub reason: String,
    pub tick: u64,
    pub by: String,
    /// What kind of problem it is (`Product quality`, `Not received`, `Late shipment`,
    /// `Wrong or missing items`, `Other`); what the buyer asks back, and whether the
    /// goods go back with it; `Negotiating`, `Escalated` (the platform decides) or
    /// `Resolved`; what each side showed and offered; until when the supplier may answer;
    /// when the platform rules; its ruling; and where the order stood before.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(skip_serializing_if = "crate::zero")]
    pub requested_cents: u64,
    #[serde(skip_serializing_if = "crate::off")]
    pub return_goods: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<Evidence>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub proposals: Vec<Proposal>,
    #[serde(skip_serializing_if = "crate::zero")]
    pub respond_by: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub escalated: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub decide_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub was: String,
    /// What was agreed or ruled to go back to the buyer, and once the case is over
    /// what was sent; for a return, until when the buyer may send the goods back and
    /// the tracking number they gave; how the case ended (`Withdrawn`, `Accepted by the
    /// supplier`, `Settled by agreement`, `Quick refund`, `Decided by the platform`,
    /// `Closed: the goods were not sent back`) and when.
    #[serde(skip_serializing_if = "crate::zero")]
    pub refund_cents: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub return_by: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub return_tracking: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub outcome: String,
    #[serde(skip_serializing_if = "crate::zero")]
    pub closed: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Coupon {
    pub id: String,
    pub title: String,
    /// What it takes off: a fixed amount, or a share of the order (one of the two).
    pub off_cents: u64,
    pub percent: u64,
    /// The smallest order it applies to.
    pub min_cents: u64,
    /// The tick it expires at; 0 never does.
    pub expires: u64,
    /// The actors who collected it, and for each who used it, the order.
    pub collected: Vec<String>,
    pub used: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Freight {
    pub id: String,
    pub buyer: String,
    /// One of [`FREIGHT`]'s services.
    pub service: String,
    pub forwarder: String,
    pub origin: String,
    pub destination: String,
    pub product: String,
    pub weight_kg: u64,
    pub quote_cents: u64,
    pub status: String,
    pub tick: u64,
    pub paid: u64,
    pub events: Vec<OrderEvent>,
    /// The order whose goods this moves, when it was booked for one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub order: String,
    /// Its journey: the next milestone (as a shipment's `stage`) and when it was
    /// delivered.
    #[serde(skip_serializing_if = "crate::zero")]
    pub stage: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub delivered: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AiTurn {
    pub q: String,
    pub tick: u64,
    /// `thinking` until the model has answered, then `done` or `failed`.
    pub state: String,
    pub answer: String,
    /// When the answer came.
    pub answered: u64,
    /// The listings and suppliers the answer cites, by id.
    pub listings: Vec<String>,
    pub suppliers: Vec<String>,
    /// The tools the model called on the way, in order.
    pub steps: Vec<AiStep>,
    /// What its web searches found.
    pub web: Vec<WebHit>,
    /// The exchange with the model so far, while it is thinking.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub thread: Vec<crate::wholesale_people::AskMessage>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AiStep {
    /// `search_listings`, `supplier` or `web_search`.
    pub tool: String,
    pub query: String,
    pub found: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WebHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}
/// One payment or refund, as the transactions page lists it. Derived, never stored.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Transaction {
    pub tick: u64,
    pub kind: &'static str,
    pub reference: String,
    pub payee: String,
    pub method: String,
    pub amount_cents: u64,
}

pub(crate) fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(40).collect()
}
/// `12.50`, `$12.50` or `12` as cents. Money never passes through a float.
pub(crate) fn cents(text: &str) -> std::result::Result<u64, String> {
    let t = text.trim().trim_start_matches('$');
    let (whole, frac) = t.split_once('.').unwrap_or((t, ""));
    let bad = || format!("{text:?} is not a price");
    if whole.is_empty() || frac.len() > 2 || !frac.chars().all(|c| c.is_ascii_digit()) {
        return Err(bad());
    }
    let whole: u64 = whole.parse().map_err(|_| bad())?;
    let frac: u64 = format!("{frac:0<2}").parse().map_err(|_| bad())?;
    whole
        .checked_mul(100)
        .and_then(|w| w.checked_add(frac))
        .ok_or_else(bad)
}
/// `Sep 18, 2026, 14:00`: a tick of the world clock as the pages print it.
pub(crate) fn stamp(tick: u64) -> String {
    civil(tick).stamp()
}
/// `Sep 18, 2026`.
pub(crate) fn date(tick: u64) -> String {
    civil(tick).date()
}
/// A picture's identity: FNV-1a of its bytes, so a picture saved from a listing finds it.
fn fingerprint(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in bytes {
        h = (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
/// A listing's picture: 48 by 48, two tones from its id, as bytes a browser can save.
pub(crate) fn picture(id: &str) -> (u32, u32, Vec<u8>) {
    let h = fingerprint(id.as_bytes());
    let tone = |shift: u32| -> [u8; 3] {
        [
            96 + ((h >> shift) & 0x7f) as u8,
            96 + ((h >> (shift + 8)) & 0x7f) as u8,
            96 + ((h >> (shift + 16)) & 0x7f) as u8,
        ]
    };
    let (a, b) = (tone(0), tone(24));
    let mut rgba = Vec::with_capacity(48 * 48 * 4);
    for y in 0..48u32 {
        for x in 0..48u32 {
            let c = if x + y < 48 { a } else { b };
            rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    (48, 48, rgba)
}

impl Supplier {
    pub fn stars_tenths(&self) -> u64 {
        (self.rating_sum * 10)
            .checked_div(self.rating_count)
            .unwrap_or(0)
    }
    pub(crate) fn runs(&self, actor: &str) -> bool {
        self.members.iter().any(|m| m == actor)
    }
    /// `Guangdong` of `Guangdong, CN`.
    pub(crate) fn region(&self) -> &str {
        self.location.split(',').next().unwrap_or("").trim()
    }
}
impl Product {
    /// What one unit costs at this quantity: the deepest tier the quantity reaches.
    pub fn unit_price(&self, qty: u64) -> u64 {
        self.price_tiers
            .iter()
            .filter(|t| t.min_qty <= qty)
            .max_by_key(|t| t.min_qty)
            .map_or(self.price_cents, |t| t.price_cents)
    }
    /// The lowest and highest unit price across the tiers.
    pub fn price_range(&self) -> (u64, u64) {
        let prices = || {
            self.price_tiers
                .iter()
                .map(|t| t.price_cents)
                .chain((self.price_tiers.is_empty()).then_some(self.price_cents))
        };
        (prices().min().unwrap_or(0), prices().max().unwrap_or(0))
    }
    pub fn min_order(&self) -> u64 {
        self.moq.max(1)
    }
    pub fn unit_word(&self, n: u64) -> String {
        let unit = if self.unit.is_empty() {
            "piece"
        } else {
            self.unit.as_str()
        };
        if n == 1 {
            unit.to_owned()
        } else {
            format!("{unit}s")
        }
    }
    pub fn listed(&self) -> bool {
        self.status != "delisted"
    }
    fn note(&mut self, tick: u64, by: &str, what: String) {
        self.history.push(Change {
            tick,
            by: by.to_owned(),
            what,
        });
    }
}
impl Order {
    pub(crate) fn note(&mut self, tick: u64, by: &str, what: impl Into<String>) {
        self.events.push(OrderEvent {
            tick,
            by: by.to_owned(),
            what: what.into(),
        });
    }
    /// What the buyer pays: the goods and the shipping less the coupon.
    pub fn due_cents(&self) -> u64 {
        self.grand_cents()
    }
}
impl Conversation {
    /// The newest message, by tick and then by id.
    pub(crate) fn last(&self) -> Option<&ChatMessage> {
        self.messages.values().max_by_key(|m| (m.tick, &m.id))
    }
    pub(crate) fn unread_for(&self, side: &str) -> usize {
        self.messages
            .values()
            .filter(|m| m.side != side && !m.read && !m.recalled)
            .count()
    }
}
impl Coupon {
    pub(crate) fn off(&self, total: u64) -> u64 {
        if self.percent > 0 {
            total * self.percent.min(100) / 100
        } else {
            self.off_cents.min(total)
        }
    }
    /// `available`, `used` or `expired`, for someone who collected it.
    pub(crate) fn state_for(&self, actor: &str, tick: u64) -> &'static str {
        if self.used.contains_key(actor) {
            "used"
        } else if self.expires > 0 && tick >= self.expires {
            "expired"
        } else {
            "available"
        }
    }
}

impl ShopState {
    /// A product that names a `seller` and no `supplier` (a world's store listing, written
    /// for any marketplace) gets a supplier of that name, so every listing has a store page
    /// and a messenger contact. A product of a known supplier shows that supplier's name.
    pub(crate) fn adopt_sellers(&mut self) {
        for (id, supplier) in &mut self.suppliers {
            if supplier.id.is_empty() {
                supplier.id.clone_from(id);
            }
        }
        for (id, coupon) in &mut self.coupons {
            if coupon.id.is_empty() {
                coupon.id.clone_from(id);
            }
        }
        for product in self.products.values_mut() {
            if product.supplier.is_empty() && !product.seller.is_empty() {
                let id = slug(&product.seller);
                self.suppliers
                    .entry(id.clone())
                    .or_insert_with(|| Supplier {
                        id: id.clone(),
                        name: product.seller.clone(),
                        ..Supplier::default()
                    });
                product.supplier = id;
            }
            if let Some(supplier) = self.suppliers.get(&product.supplier) {
                product.seller.clone_from(&supplier.name);
            }
        }
    }
    /// The store this actor runs, if any. One actor runs at most one: the first by id.
    pub fn store_of(&self, actor: &str) -> Option<&Supplier> {
        self.suppliers.values().find(|s| s.runs(actor))
    }
    fn store_id(&self, actor: &str) -> std::result::Result<String, String> {
        self.store_of(actor)
            .map(|s| s.id.clone())
            .ok_or_else(|| "this account runs no store".to_owned())
    }
    pub(crate) fn runs(&self, actor: &str, supplier: &str) -> bool {
        self.suppliers.get(supplier).is_some_and(|s| s.runs(actor))
    }
    pub(crate) fn person(&self, actor: &str) -> String {
        match self.accounts.get(actor) {
            Some(a) if !a.name.is_empty() => a.name.clone(),
            _ => actor.to_owned(),
        }
    }
    /// What buyers can find: the listings that are not delisted, ranked as the shop ranks.
    pub fn listed(&self, query: &str, category: &str) -> Vec<&Product> {
        self.search(query, category)
            .into_iter()
            .filter(|p| p.listed())
            .collect()
    }
    /// A listing as this actor may see it: its store sees a delisted one, a buyer does not.
    pub(crate) fn listing_for(&self, actor: &str, id: &str) -> Option<&Product> {
        self.products
            .get(id)
            .filter(|p| p.listed() || self.runs(actor, &p.supplier))
    }

    // ---- the messenger ------------------------------------------------------------
    /// `buyer` or `supplier`: which end of the conversation the actor holds. Someone added
    /// to a group chat holds the end they were added on.
    pub(crate) fn side_in(&self, actor: &str, c: &Conversation) -> Option<&'static str> {
        if c.buyer == actor {
            Some("buyer")
        } else if self.runs(actor, &c.supplier) {
            Some("supplier")
        } else {
            match c.members.get(actor).map(String::as_str) {
                Some("buyer") => Some("buyer"),
                Some("supplier") => Some("supplier"),
                _ => None,
            }
        }
    }
    /// Every conversation the actor is in, newest message first.
    pub(crate) fn conversations_of(&self, actor: &str) -> Vec<&Conversation> {
        let mut v: Vec<&Conversation> = self
            .conversations
            .values()
            .filter(|c| self.side_in(actor, c).is_some())
            .collect();
        v.sort_by(|a, b| {
            let tick = |c: &Conversation| c.last().map_or(0, |m| m.tick);
            tick(b).cmp(&tick(a)).then_with(|| a.id.cmp(&b.id))
        });
        v
    }
    pub(crate) fn unread_total(&self, actor: &str) -> usize {
        self.conversations
            .values()
            .filter_map(|c| Some(c.unread_for(self.side_in(actor, c)?)))
            .sum()
    }
    /// The conversation between a buyer and a supplier, made when there is none yet.
    pub(crate) fn conversation_with(
        &mut self,
        buyer: &str,
        supplier: &str,
        product: &str,
    ) -> std::result::Result<String, String> {
        let store = self.suppliers.get(supplier).ok_or("unknown supplier")?;
        if store.runs(buyer) {
            return Err("this is your own store".into());
        }
        if let Some(c) = self
            .conversations
            .values()
            .find(|c| c.buyer == buyer && c.supplier == supplier)
        {
            return Ok(c.id.clone());
        }
        let mut n = self.conversations.len() + 1;
        while self.conversations.contains_key(&format!("c{n}")) {
            n += 1;
        }
        let id = format!("c{n}");
        self.conversations.insert(
            id.clone(),
            Conversation {
                id: id.clone(),
                buyer: buyer.to_owned(),
                supplier: supplier.to_owned(),
                product: product.to_owned(),
                messages: BTreeMap::new(),
                ..Conversation::default()
            },
        );
        Ok(id)
    }
    /// One message, from whichever end the actor holds. A buyer who names a supplier (or a
    /// listing) instead of a conversation opens the conversation with this message.
    pub fn send(
        &mut self,
        actor: &str,
        conversation: &str,
        supplier: &str,
        product: &str,
        text: &str,
        tick: u64,
    ) -> std::result::Result<(String, ChatMessage), String> {
        self.post_message(
            actor,
            conversation,
            supplier,
            product,
            text,
            crate::wholesale_chat::Extras::default(),
            tick,
        )
    }
    /// Takes back a message of one's own that the other end has not read yet: the text, the
    /// file and the card are gone for both ends, the line stays. Once it was read there is
    /// nothing to take back.
    pub fn recall(
        &mut self,
        actor: &str,
        conversation: &str,
        message: &str,
    ) -> std::result::Result<(), String> {
        let m = self
            .conversations
            .get_mut(conversation)
            .and_then(|c| c.messages.get_mut(message))
            .filter(|m| m.from == actor)
            .ok_or("unknown message")?;
        if m.recalled {
            return Err("this message was already recalled".into());
        }
        if m.read {
            return Err("this message was already read".into());
        }
        m.recalled = true;
        m.text.clear();
        m.translation.clear();
        m.attachment = None;
        m.card = None;
        Ok(())
    }
    /// Opening a conversation reads the other end's messages. Reports whether any changed.
    pub(crate) fn mark_read(&mut self, actor: &str, conversation: &str) -> bool {
        let Some(side) = self
            .conversations
            .get(conversation)
            .and_then(|c| self.side_in(actor, c))
        else {
            return false;
        };
        let mut changed = false;
        if let Some(c) = self.conversations.get_mut(conversation) {
            for m in c.messages.values_mut() {
                if m.side != side && !m.read {
                    m.read = true;
                    changed = true;
                }
            }
        }
        changed
    }
    /// "Mark all as read": every conversation the actor is an end of.
    pub fn read_all(&mut self, actor: &str) -> usize {
        let ids: Vec<String> = self
            .conversations_of(actor)
            .iter()
            .map(|c| c.id.clone())
            .collect();
        ids.iter().filter(|id| self.mark_read(actor, id)).count()
    }

    // ---- inquiries, quotes and placing an order (the rules are in wholesale_source.rs) ---
    pub(crate) fn take_inquiry_id(&self) -> String {
        let mut n = self.inquiries.len() + 1;
        while self.inquiries.contains_key(&format!("rfq-{n}")) {
            n += 1;
        }
        format!("rfq-{n}")
    }
    /// An inquiry about a listing goes to its supplier and into the messenger; with no
    /// listing it is a request for quotation, which any supplier may answer.
    #[allow(clippy::too_many_arguments)]
    pub fn inquire(
        &mut self,
        actor: &str,
        product: &str,
        title: &str,
        qty: u64,
        unit: &str,
        text: &str,
        tick: u64,
    ) -> std::result::Result<Inquiry, String> {
        self.send_inquiry(
            actor,
            crate::wholesale_source::Ask {
                product: product.to_owned(),
                title: title.to_owned(),
                qty,
                unit: unit.to_owned(),
                text: text.to_owned(),
                ..Default::default()
            },
            tick,
        )
    }
    /// A supplier's price for an inquiry. One quote per supplier; a second replaces it.
    pub fn quote(
        &mut self,
        actor: &str,
        inquiry: &str,
        price_cents: u64,
        text: &str,
        tick: u64,
    ) -> std::result::Result<Inquiry, String> {
        self.bid(
            actor,
            inquiry,
            crate::wholesale_source::Bid {
                price_cents,
                text: text.to_owned(),
                ..Default::default()
            },
            tick,
        )
    }
    /// A line in the conversation between a buyer and a store, written by `actor`: an
    /// inquiry and a quote are also messages, so each side sees them where they talk.
    pub(crate) fn tell(
        &mut self,
        actor: &str,
        buyer: &str,
        store: &str,
        product: &str,
        line: &str,
        tick: u64,
    ) -> std::result::Result<(), String> {
        let conversation = self.conversation_with(buyer, store, product)?;
        self.send(actor, &conversation, "", "", line, tick)?;
        Ok(())
    }
    /// The inquiries an actor sent, and for a store the ones it may answer: those sent to
    /// it, the requests for quotation still taking quotes, and the ones it has quoted.
    pub(crate) fn inquiries_of(&self, actor: &str, as_store: bool) -> Vec<&Inquiry> {
        let store = self.store_of(actor).map(|s| s.id.as_str());
        let mut v: Vec<&Inquiry> = self
            .inquiries
            .values()
            .filter(|i| match (as_store, store) {
                (true, Some(store)) => {
                    i.buyer != actor
                        && (i.supplier == store
                            || i.supplier.is_empty()
                                && (i.quotes.contains_key(store) || i.taking_quotes()))
                }
                (true, None) => false,
                (false, _) => i.buyer == actor,
            })
            .collect();
        v.sort_by(|a, b| b.tick.cmp(&a.tick).then_with(|| a.id.cmp(&b.id)));
        v
    }
    pub(crate) fn inquiry_for(&self, actor: &str, id: &str) -> Option<&Inquiry> {
        let i = self.inquiries.get(id)?;
        let store = self.store_of(actor).map(|s| s.id.as_str());
        (i.buyer == actor || i.supplier.is_empty() && store.is_some() || store == Some(&i.supplier))
            .then_some(i)
    }

    // ---- orders -------------------------------------------------------------------
    /// An order for one listing: at least the minimum, no more than the stock, priced by
    /// the tier the quantity reaches. Stock is held from this moment.
    pub fn start_order(
        &mut self,
        actor: &str,
        product: &str,
        qty: u64,
        tick: u64,
    ) -> std::result::Result<Order, String> {
        self.order_listing(actor, product, "", qty, "", "", tick)
    }
    /// The buyer takes a supplier's quote: an order on the quote's terms for the quantity
    /// asked. For a listing the stock is held as for any order.
    pub fn accept_quote(
        &mut self,
        actor: &str,
        inquiry: &str,
        supplier: &str,
        tick: u64,
    ) -> std::result::Result<Order, String> {
        self.take_quote(actor, inquiry, supplier, "", 0, tick)
    }
    /// An order's line leaves the listing's stock, and its variant's.
    pub(crate) fn take_stock(&mut self, actor: &str, order: &str, item: &OrderItem, tick: u64) {
        let Some(live) = self.products.get_mut(&item.product) else {
            return;
        };
        live.stock = live.stock.saturating_sub(item.qty);
        live.sold += item.qty;
        if let Some(v) = live.skus.iter_mut().find(|v| v.id == item.sku) {
            v.stock = v.stock.saturating_sub(item.qty);
        }
        let line = format!("Order {order} took {}: stock {}", item.qty, live.stock);
        live.note(tick, actor, line);
    }
    /// What the actor owes on payment terms: every order paid that way and not yet repaid.
    pub fn owed(&self, actor: &str) -> u64 {
        self.orders
            .values()
            .filter(|o| {
                o.buyer == actor && o.paid_with == "terms" && !o.repaid && o.status != CLOSED
            })
            .map(Order::due_cents)
            .sum()
    }
    /// The coupons an actor holds, with each one's state now.
    pub(crate) fn wallet(&self, actor: &str, tick: u64) -> Vec<(&Coupon, &'static str)> {
        self.coupons
            .values()
            .filter(|c| c.collected.iter().any(|a| a == actor))
            .map(|c| (c, c.state_for(actor, tick)))
            .collect()
    }
    pub fn collect(&mut self, actor: &str, coupon: &str) -> std::result::Result<(), String> {
        let c = self.coupons.get_mut(coupon).ok_or("unknown coupon")?;
        if c.collected.iter().any(|a| a == actor) {
            return Err("you already hold this coupon".into());
        }
        c.collected.push(actor.to_owned());
        Ok(())
    }
    /// An actor's orders: the ones they placed, or as a store the ones placed with it.
    pub(crate) fn trade_orders(&self, actor: &str, as_store: bool) -> Vec<&Order> {
        let store = self.store_of(actor).map(|s| s.id.as_str());
        let mut v: Vec<&Order> = self
            .orders
            .values()
            .filter(|o| {
                if as_store {
                    store == Some(&o.supplier)
                } else {
                    o.buyer == actor
                }
            })
            .collect();
        v.sort_by(|a, b| b.tick.cmp(&a.tick).then_with(|| b.id.cmp(&a.id)));
        v
    }
    pub(crate) fn order_for(&self, actor: &str, id: &str) -> Option<&Order> {
        let o = self.orders.get(id)?;
        (o.buyer == actor || self.runs(actor, &o.supplier)).then_some(o)
    }
    /// What the actor paid and was refunded, newest first: every payment that arrived and
    /// every refund sent back. An order or a freight order a seed wrote as paid, with no
    /// payment behind it, is listed from its own dates.
    pub fn transactions(&self, actor: &str) -> Vec<Transaction> {
        let mut out = Vec::new();
        let payee_of = |order: &str, freight: &str| -> String {
            if let Some(o) = self.orders.get(order) {
                return self
                    .suppliers
                    .get(&o.supplier)
                    .map_or_else(|| o.supplier.clone(), |s| s.name.clone());
            }
            match self.freight.get(freight) {
                Some(f) => f.forwarder.clone(),
                None => self.brand.clone(),
            }
        };
        for p in self.payments.values().filter(|p| p.payer == actor) {
            let reference = p.purpose_words();
            let payee = payee_of(&p.order, &p.freight);
            if p.settled() {
                out.push(Transaction {
                    tick: p.paid,
                    kind: "Payment",
                    reference: reference.clone(),
                    payee: payee.clone(),
                    method: p.method_name().to_owned(),
                    amount_cents: p.charge_cents(),
                });
            }
            for leg in p.refunds.iter().filter(|leg| leg.status != "failed") {
                out.push(Transaction {
                    tick: leg.tick,
                    kind: "Refund",
                    reference: reference.clone(),
                    payee: payee.clone(),
                    method: p.method_name().to_owned(),
                    amount_cents: leg.amount_cents,
                });
            }
        }
        let has_payment = |order: &str, freight: &str| {
            self.payments
                .values()
                .any(|p| p.order == order && p.freight == freight)
        };
        for o in self
            .orders
            .values()
            .filter(|o| o.buyer == actor && !has_payment(&o.id, ""))
        {
            let payee = payee_of(&o.id, "");
            let method = match o.paid_with.as_str() {
                "terms" => "Pay Later",
                "wire" => "Wire transfer (T/T)",
                "paypal" => "PayPal",
                _ => "Credit or debit card",
            };
            if o.paid > 0 {
                out.push(Transaction {
                    tick: o.paid,
                    kind: "Payment",
                    reference: format!("Order {}", o.id),
                    payee: payee.clone(),
                    method: method.to_owned(),
                    amount_cents: o.due_cents(),
                });
            }
            if o.refunded > 0 {
                out.push(Transaction {
                    tick: o.refunded,
                    kind: "Refund",
                    reference: format!("Order {}", o.id),
                    payee,
                    method: method.to_owned(),
                    amount_cents: o.due_cents(),
                });
            }
        }
        for f in self
            .freight
            .values()
            .filter(|f| f.buyer == actor && f.paid > 0 && !has_payment("", &f.id))
        {
            out.push(Transaction {
                tick: f.paid,
                kind: "Payment",
                reference: format!("Freight {}", f.id),
                payee: f.forwarder.clone(),
                method: "Credit or debit card".into(),
                amount_cents: f.quote_cents,
            });
        }
        out.sort_by(|a, b| {
            b.tick
                .cmp(&a.tick)
                .then_with(|| a.reference.cmp(&b.reference))
        });
        out
    }

    // ---- reviews ------------------------------------------------------------------
    /// The store's answer under a review of one of its listings.
    pub fn reply_review(
        &mut self,
        actor: &str,
        product: &str,
        review: &str,
        text: &str,
    ) -> std::result::Result<(), String> {
        let store = self.store_id(actor)?;
        if text.trim().is_empty() {
            return Err("a reply is required".into());
        }
        // `store` names the reviews of orders that had no listing.
        let r = if product == "store" {
            self.suppliers
                .get_mut(&store)
                .and_then(|s| s.reviews.iter_mut().find(|r| r.id == review))
        } else {
            self.products
                .get_mut(product)
                .filter(|p| p.supplier == store)
                .and_then(|p| p.reviews.iter_mut().find(|r| r.id == review))
        }
        .ok_or("unknown review")?;
        r.reply = text.trim().to_owned();
        Ok(())
    }

    // ---- a store's listings -------------------------------------------------------
    /// Opens a store for an actor who runs none.
    pub fn start_selling(
        &mut self,
        actor: &str,
        name: &str,
        location: &str,
    ) -> std::result::Result<Supplier, String> {
        if self.store_of(actor).is_some() {
            return Err("this account already runs a store".into());
        }
        let name = name.trim();
        if name.is_empty() {
            return Err("a company name is required".into());
        }
        let mut id = slug(name);
        if id.is_empty() {
            return Err("a company name is required".into());
        }
        while self.suppliers.contains_key(&id) {
            id.push_str("-2");
        }
        let store = Supplier {
            id: id.clone(),
            name: name.to_owned(),
            location: location.trim().to_owned(),
            contact: self.person(actor),
            members: vec![actor.to_owned()],
            ..Supplier::default()
        };
        self.suppliers.insert(id, store.clone());
        Ok(store)
    }
    /// Takes a listing off sale, or puts it back. Its page stays for the store.
    pub fn set_listed(
        &mut self,
        actor: &str,
        product: &str,
        on: bool,
        tick: u64,
    ) -> std::result::Result<Product, String> {
        let store = self.store_id(actor)?;
        if self.suppliers.get(&store).is_some_and(|s| s.closed != 0) {
            return Err("this store is closed".into());
        }
        let p = self
            .products
            .get_mut(product)
            .filter(|p| p.supplier == store)
            .ok_or("unknown listing")?;
        if p.listed() == on {
            return Err(if on {
                "this listing is already on sale".into()
            } else {
                "this listing is already delisted".into()
            });
        }
        p.status = if on { String::new() } else { "delisted".into() };
        p.note(tick, actor, if on { "Relisted" } else { "Delisted" }.into());
        Ok(p.clone())
    }
    /// Toggles a saved supplier, and reports the side it landed on.
    pub fn follow(&mut self, actor: &str, supplier: &str) -> std::result::Result<bool, String> {
        if !self.suppliers.contains_key(supplier) {
            return Err("unknown supplier".into());
        }
        let list = self.followed.entry(actor.to_owned()).or_default();
        match list.iter().position(|s| s == supplier) {
            Some(at) => {
                list.remove(at);
                if list.is_empty() {
                    self.followed.remove(actor);
                }
                Ok(false)
            }
            None => {
                list.push(supplier.to_owned());
                Ok(true)
            }
        }
    }
    /// Toggles a listing in the actor's import list (what they sell on in their own store).
    /// A listing taken off the list is also taken out of the actor's own store.
    pub fn import(&mut self, actor: &str, product: &str) -> std::result::Result<bool, String> {
        if self.listing_for(actor, product).is_none() {
            return Err("unknown product".into());
        }
        let list = self.imports.entry(actor.to_owned()).or_default();
        match list.iter().position(|p| p == product) {
            Some(at) => {
                list.remove(at);
                if list.is_empty() {
                    self.imports.remove(actor);
                }
                if let Some(a) = self.accounts.get_mut(actor) {
                    a.store_products.remove(product);
                }
                Ok(false)
            }
            None => {
                list.push(product.to_owned());
                Ok(true)
            }
        }
    }
    /// Remembers that the actor opened a listing: newest first, twenty kept.
    pub(crate) fn viewed(&mut self, actor: &str, product: &str) -> bool {
        let list = self.viewed.entry(actor.to_owned()).or_default();
        if list.first().is_some_and(|p| p == product) {
            return false;
        }
        list.retain(|p| p != product);
        list.insert(0, product.to_owned());
        list.truncate(20);
        true
    }
    /// The account's own settings; an empty field keeps what was there.
    pub fn update_account(&mut self, actor: &str, fields: &Value) -> Account {
        let a = self.accounts.entry(actor.to_owned()).or_default();
        let set = |slot: &mut String, key: &str| {
            let v = web::text(fields, key);
            if !v.trim().is_empty() {
                *slot = v.trim().to_owned();
            }
        };
        set(&mut a.name, "name");
        set(&mut a.company, "company");
        set(&mut a.country, "country");
        set(&mut a.postcode, "postcode");
        set(&mut a.email, "email");
        set(&mut a.payment_method, "payment_method");
        set(&mut a.store_orders, "store_orders");
        set(&mut a.store_listing, "store_listing");
        let tax = web::text(fields, "tax_id");
        if !tax.trim().is_empty() {
            a.tax_id = tax.trim().to_owned();
            a.tax_status = "Submitted".into();
        }
        a.clone()
    }

    // ---- search -------------------------------------------------------------------
    /// Suppliers by name, place and what they make; an empty query is all of them, verified
    /// first. `category` keeps the ones with a listing in it, `capability` (one key, or
    /// several with commas) the ones able in every way named, `region` the ones there.
    pub fn find_suppliers(
        &self,
        query: &str,
        category: &str,
        capability: &str,
        region: &str,
    ) -> Vec<&Supplier> {
        let terms = tokens(query);
        let mut hits: Vec<(u64, &Supplier)> = self
            .suppliers
            .values()
            .filter(|s| {
                capability
                    .split(',')
                    .filter(|key| !key.is_empty())
                    .all(|key| s.capabilities.iter().any(|c| c == key))
            })
            .filter(|s| region.is_empty() || s.region() == region)
            .filter(|s| s.closed == 0)
            .filter_map(|s| {
                let listings: Vec<&Product> = self
                    .products
                    .values()
                    .filter(|p| p.supplier == s.id && p.listed())
                    .collect();
                if !category.is_empty() && !listings.iter().any(|p| p.category == category) {
                    return None;
                }
                if terms.is_empty() {
                    return Some((1, s));
                }
                let own = format!("{} {} {}", s.name, s.location, s.about).to_ascii_lowercase();
                let score: u64 = terms
                    .iter()
                    .map(|t| {
                        8 * u64::from(own.contains(t))
                            + u64::from(
                                listings
                                    .iter()
                                    .any(|p| p.title.to_ascii_lowercase().contains(t)),
                            )
                    })
                    .sum();
                (score > 0).then_some((score, s))
            })
            .collect();
        hits.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.verified.cmp(&a.1.verified))
                .then_with(|| a.1.id.cmp(&b.1.id))
        });
        hits.into_iter().map(|(_, s)| s).collect()
    }
    /// Image search. A picture saved from a listing finds that listing and the others of
    /// its category; any other file is searched by the words of its name.
    pub fn find_by_picture(&self, filename: &str, bytes: &[u8]) -> Vec<&Product> {
        let print = fingerprint(bytes);
        let exact = self.products.values().find(|p| {
            p.listed() && !bytes.is_empty() && {
                let (w, h, rgba) = picture(&p.id);
                web::rgba_response(w, h, &rgba).is_ok_and(|r| fingerprint(&r.body) == print)
            }
        });
        if let Some(found) = exact {
            let mut out = vec![found];
            out.extend(
                self.listed("", &found.category)
                    .into_iter()
                    .filter(|p| p.id != found.id),
            );
            return out;
        }
        let stem = filename.rsplit_once('.').map_or(filename, |(s, _)| s);
        if tokens(stem).is_empty() {
            return vec![];
        }
        self.listed(stem, "")
    }

    /// What a timer or another site's answer changes. Returns what to schedule next.
    pub(crate) fn on_effect(
        &mut self,
        token: &str,
        result: &ServiceEffectResult,
        tick: u64,
    ) -> Vec<ServiceEffect> {
        if token.starts_with("pay:") {
            let effects = self.on_pay_effect(token, result, tick);
            self.watch(tick);
            return effects;
        }
        if token.starts_with("trade:") {
            let effects = crate::wholesale_trade::on_timer(self, token, tick);
            self.watch(tick);
            return effects;
        }
        if token.starts_with("source:") {
            let effects = crate::wholesale_source::on_timer(self, token, tick);
            self.watch(tick);
            return effects;
        }
        if token.starts_with("store:") {
            let effects = crate::wholesale_store::on_timer(self, token, result, tick);
            self.watch(tick);
            return effects;
        }
        let parts: Vec<&str> = token.splitn(3, ':').collect();
        if let (["freight-quote", id], ServiceEffectResult::Timer { .. }) =
            (parts.as_slice(), result)
        {
            self.freight_quoted(id, tick);
        }
        Vec::new()
    }
}

/// What a store's dashboard counts, also served as JSON for a monitor that polls.
pub(crate) fn summary(s: &ShopState, actor: &str, tick: u64) -> Value {
    let store = s.store_of(actor);
    let orders = s.trade_orders(actor, store.is_some());
    let count = |status: &str| orders.iter().filter(|o| o.status == status).count();
    let mine = |p: &&Product| store.is_some_and(|x| p.supplier == x.id);
    let mut out = json!({
        "store": store.map(|x| x.id.clone()),
        "listings": s.products.values().filter(mine).filter(|p| p.listed()).count(),
        "delisted": s.products.values().filter(mine).filter(|p| !p.listed()).count(),
        "reviews": s.products.values().filter(mine).map(|p| p.reviews.len()).sum::<usize>(),
        "reviews_unanswered": s.products.values().filter(mine)
            .map(|p| p.reviews.iter().filter(|r| r.reply.is_empty()).count()).sum::<usize>(),
        "unread_messages": s.unread_total(actor),
        "new_inquiries": s.inquiries_of(actor, true).iter()
            .filter(|i| i.status != "Ordered" && store.is_some_and(|x| !i.quotes.contains_key(&x.id))).count(),
        "orders_unpaid": count(UNPAID),
        "orders_to_ship": count(TO_SHIP),
        "orders_to_receive": count(TO_RECEIVE),
        "orders_in_dispute": count(IN_DISPUTE),
        "orders_completed": count(COMPLETED),
        "orders_closed": count(CLOSED),
    });
    // The rest of the store's back office: answers, quotations, requests, notices, funds.
    if let (Some(store), Value::Object(all)) = (store, &mut out) {
        if let Value::Object(more) = crate::wholesale_store::summary_more(s, store, actor, tick) {
            all.extend(more);
        }
    }
    out
}
/// Every change to the store's listings, newest first: what a monitor reads.
pub(crate) fn listing_history(s: &ShopState, actor: &str) -> Vec<Value> {
    let Some(store) = s.store_of(actor) else {
        return vec![];
    };
    let mut lines: Vec<(u64, usize, Value)> = Vec::new();
    for p in s.products.values().filter(|p| p.supplier == store.id) {
        for (n, c) in p.history.iter().enumerate() {
            lines.push((
                c.tick,
                n,
                json!({"product": p.id, "title": p.title, "tick": c.tick, "at": stamp(c.tick),
                       "by": c.by, "what": c.what}),
            ));
        }
    }
    lines.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    lines.into_iter().map(|(_, _, v)| v).collect()
}

/// The query keys the pages read, gathered once so a page after a form is rendered the same
/// way as a page asked for.
const KEYS: &[&str] = &[
    "SearchText",
    "tab",
    "c",
    "q",
    "cap",
    "region",
    "sort",
    "cats",
    "pg",
    "supplier",
    "filter",
    "group",
    "t",
    "status",
    "role",
    "show",
    "step",
    "f",
    "order",
    "freight",
    "membership",
    "for",
    "store",
    "kind",
    "days",
    "since",
    "product",
    "inquiry",
    "buyer",
    "doc",
    "reply",
    "origin",
    "destination",
    "weight",
];
pub(crate) type Params = BTreeMap<String, String>;
/// What a `POST` did: the record a JSON client gets and the page a form goes on to, or
/// the refusal in words.
pub(crate) type Posted = std::result::Result<(Value, (String, Params)), String>;

/// A path and its parameters as an address, the way the pages' own links write it.
fn address(path: &str, p: &Params) -> String {
    let pairs: Vec<(&str, &str)> = KEYS
        .iter()
        .filter_map(|k| Some((*k, p.get(*k)?.as_str())))
        .collect();
    web::html::href(path, &pairs)
}
pub(crate) fn render(
    s: &ShopState,
    c: &ServiceContext,
    here: &str,
    path: &str,
    p: &Params,
) -> Result<HttpResponse> {
    let view = WView::new(s, &c.actor, here, c.tick, p);
    let q = |k: &str| p.get(k).map_or("", String::as_str);
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    match parts.as_slice() {
        [""] => view.home(),
        ["factory", "index.html"] => view.manufacturers(),
        ["trade", "search"] => view.results(q("SearchText"), q("c")),
        ["product-detail", file] => view.detail(file.strip_suffix(".html").unwrap_or(file)),
        ["supplier", id] => view.supplier(id),
        ["ai"] => view.ai(),
        ["image-search"] => view.image_search(None),
        ["region"] => view.regions(),
        ["info", page] => view.info(page),
        ["cart"] => view.cart(),
        ["message", "messenger.htm"] => view.messenger(),
        ["order", "list.htm"] => view.orders(),
        ["order", id] => view.order(id),
        ["rfq", "post.htm"] => view.rfq_form(),
        ["rfq", "list.htm"] => view.inquiries(false),
        ["seller", "requests"] => view.inquiries(true),
        ["rfq", id] => view.inquiry(id),
        ["favorites"] => view.saved(),
        ["account"] => view.account(),
        ["account", "settings"] => view.settings(),
        ["review", "reviewList.htm"] => view.reviews(),
        ["coupon", "buyer_coupon_list.htm"] => view.coupons(),
        ["buyer", "wallet", "transactionLocalization.html"] => view.transactions(),
        ["payment", "terms"] => view.payment_terms(),
        ["refund", "list.htm"] => view.refunds(),
        ["tax"] => view.tax(),
        ["buyer", "luyou", "blg", "buyer_market_list.htm"] => view.logistics(),
        ["buyer", "dropshipping", "products"] => view.dropshipping(),
        ["luyou", "oa", "supplement.htm"] => view.more_services(),
        ["inspection"] => view.inspection(),
        ["seller"] => view.seller(),
        ["seller", "start"] => view.start_selling(),
        ["seller", "products"] => view.listings(),
        ["seller", "products", "new"] => view.new_listing(),
        ["seller", "products", id] => view.listing(id),
        ["seller", "reviews"] => view.store_reviews(),
        ["seller", "history"] => view.store_history(),
        _ => crate::wholesale_pay::page(&view, &parts)
            .or_else(|| crate::wholesale_chargeback::page(&view, &parts))
            .or_else(|| crate::wholesale_trade::page(&view, &parts))
            .or_else(|| crate::wholesale_source::page(&view, &parts))
            .or_else(|| crate::wholesale_chat::page(&view, &parts))
            .or_else(|| crate::wholesale_store::page(&view, &parts))
            .unwrap_or_else(|| match form_home(&parts) {
                Some(home) => Ok(web::desk::see_other(home)),
                None => web::error(404, "route not found"),
            }),
    }
}

/// Where a browser that asks for a form's own address is sent. A form's answer is drawn at
/// the address it was posted to, so that address is in the address bar afterwards, and a
/// reload asks for it again with GET. Nothing is there to read: the reload goes to the part
/// of the site the form belongs to, as a site that redirects after a post would show.
/// Before, the reload was answered `route not found`, and an agent that reloaded the
/// monitor after watching a store could not read the monitor again.
fn form_home(parts: &[&str]) -> Option<&'static str> {
    match parts {
        ["api", "seller", "watching"] => Some("/seller/monitor"),
        ["api", "seller", "products", ..] => Some("/seller/products"),
        ["api", "seller", ..] => Some("/seller"),
        ["api", "messages", ..] | ["api", "documents", ..] | ["api", "conversations", ..] => {
            Some("/message/messenger.htm")
        }
        ["api", "inquiries", ..] => Some("/rfq/list.htm"),
        ["api", "orders", ..] | ["api", "payments", ..] => Some("/order/list.htm"),
        ["api", ..] => Some("/"),
        _ => None,
    }
}

/// Where the root of a host that names one part of the site leads: the hosts a person who
/// knows the site types for its seller backend, its requests for quotation and its orders.
/// The part is a page of `www`, so the links around it (the wordmark, the header) lead where
/// they do everywhere else. Every other path of such a host, and every path of the other
/// hosts, is served as on `www`.
fn landing(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', ':', '?']).next()?;
    let path = match host.strip_suffix(".alibaba.com")? {
        "seller" | "supplier" => "/seller",
        "sourcing" => "/rfq/post.htm",
        "trade" | "order" => "/order/list.htm",
        _ => return None,
    };
    Some(format!("{scheme}://www.alibaba.com{path}"))
}

pub(crate) fn handle(
    state: &mut Value,
    mut s: ShopState,
    c: &ServiceContext,
    r: &HttpRequest,
) -> Result<ServiceTransition> {
    let path = web::path(r);
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let method = r.method.to_ascii_uppercase();
    let actor = c.actor.as_str();
    let plain = |response: HttpResponse| ServiceTransition {
        response,
        effects: vec![],
    };
    // The card network speaks to its acquirer here; nobody else may.
    if parts.first() == Some(&"network") {
        let mut effects = Vec::new();
        return match s.network(c, r, &parts, &mut effects) {
            Some(answer) => {
                s.watch(c.tick);
                web::save(state, &s)?;
                Ok(ServiceTransition {
                    response: HttpResponse::json(200, &answer)?,
                    effects,
                })
            }
            None => web::error(403, "not a member of this network").map(plain),
        };
    }
    // Whatever changed a listing since the last request, the monitor records it now.
    if s.watch(c.tick) {
        web::save(state, &s)?;
    }
    // The address as it was asked for, so a link that repeats it can say it is this page.
    let here = r
        .url
        .split_once("://")
        .and_then(|(_, rest)| rest.find('/').map(|at| rest[at..].to_owned()))
        .unwrap_or_else(|| path.clone());
    if let Some(response) = crate::wholesale_guard::gate(state, &mut s, c, r, &path, &here)? {
        // A form's answer is the page it came from, which now says what happened.
        let form = r
            .header("content-type")
            .is_some_and(|h| h.starts_with("application/x-www-form-urlencoded"));
        if form && response.status == 200 && method == "POST" {
            return render(&s, c, "/", "/", &Params::new()).map(plain);
        }
        return Ok(plain(response));
    }
    if method == "GET" && path == "/" {
        if let Some(landing) = landing(&r.url) {
            return Ok(plain(HttpResponse {
                status: 302,
                headers: BTreeMap::from([("location".to_owned(), landing)]),
                body: vec![],
            }));
        }
    }
    if method == "GET" {
        let params: Params = KEYS
            .iter()
            .filter_map(|k| Some(((*k).to_owned(), web::query(r, k)?)))
            .collect();
        let get = |k: &str| params.get(k).map_or("", String::as_str);
        let response = match parts.as_slice() {
            ["api", "products"] => HttpResponse::json(200, &s.products),
            ["api", "products", id] => web::domain(s.product(id).map(|x| json!(x))),
            ["api", "suppliers"] => HttpResponse::json(200, &s.suppliers),
            ["api", "conversations"] => {
                HttpResponse::json(200, &crate::wholesale_chat::conversations_json(&s, actor))
            }
            ["api", "inquiries"] => HttpResponse::json(
                200,
                &json!({"sent": s.inquiries_of(actor, false), "received": s.inquiries_of(actor, true)}),
            ),
            ["api", "orders"] => HttpResponse::json(
                200,
                &json!({"placed": s.trade_orders(actor, false), "received": s.trade_orders(actor, true)}),
            ),
            ["api", "transactions"] => HttpResponse::json(200, &s.transactions(actor)),
            ["api", "freight"] => HttpResponse::json(200, &s.freight_of(actor)),
            ["api", "seller", "summary"] => HttpResponse::json(200, &summary(&s, actor, c.tick)),
            ["api", "seller", "history"] => HttpResponse::json(200, &listing_history(&s, actor)),
            ["img", file] => {
                let id = file.strip_suffix(".png").unwrap_or(file);
                match s.products.get(id) {
                    Some(_) => {
                        let (w, h, rgba) = picture(id);
                        web::rgba_response(w, h, &rgba)
                    }
                    None => web::error(404, "unknown picture"),
                }
            }
            ["message", "messenger.htm"] => {
                // Reading is what a page does to the state: the sender's "Unread" becomes
                // "Read" because the other end opened the conversation.
                let open = match get("c") {
                    "" => s
                        .conversations
                        .values()
                        .find(|x| x.buyer == actor && x.supplier == get("supplier"))
                        .map(|x| x.id.clone())
                        .unwrap_or_default(),
                    id => id.to_owned(),
                };
                if s.mark_read(actor, &open) {
                    web::save(state, &s)?;
                }
                render(&s, c, &here, &path, &params)
            }
            ["product-detail", file] => {
                // And a listing someone opened goes into their history.
                let id = file.strip_suffix(".html").unwrap_or(file);
                let opened = s.listing_for(actor, id).is_some() && s.viewed(actor, id);
                if crate::wholesale_store::observe(&mut s, c, &parts, &params) || opened {
                    web::save(state, &s)?;
                }
                render(&s, c, &here, &path, &params)
            }
            _ => {
                let data = crate::wholesale_pay::get(&s, c, &parts)
                    .or_else(|| crate::wholesale_chargeback::get(&s, c, &parts))
                    .or_else(|| crate::wholesale_trade::get(&s, c, r, &parts))
                    .or_else(|| crate::wholesale_source::get(&s, c, r, &parts))
                    .or_else(|| crate::wholesale_chat::get(&s, c, &parts))
                    .or_else(|| crate::wholesale_store::get(&s, c, r, &parts));
                match data {
                    Some(answer) => answer,
                    None => {
                        if crate::wholesale_store::observe(&mut s, c, &parts, &params) {
                            web::save(state, &s)?;
                        }
                        render(&s, c, &here, &path, &params)
                    }
                }
            }
        };
        return response.map(plain);
    }
    if method != "POST" {
        return web::error(405, "method not allowed").map(plain);
    }
    let mut effects = Vec::new();
    // A picture is the one body that is not a form of text fields.
    if let ["image-search"] = parts.as_slice() {
        let upload = web::uploads(r).into_iter().next();
        let params = Params::new();
        let view = WView::new(&s, actor, "/image-search", c.tick, &params);
        return match upload {
            Some(file) => view.image_search(Some((&file.filename, &file.bytes))),
            None => web::error(400, "choose a picture to search with"),
        }
        .map(plain);
    }
    let b = web::body(r)?;
    let text = |k: &str| web::text(&b, k);
    let to = |path: &str, pairs: &[(&str, &str)]| -> (String, Params) {
        (
            path.to_owned(),
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        )
    };
    let chat = |id: &str| to("/message/messenger.htm", &[("c", id)]);
    let tick = c.tick;
    // A returned payment on goods that already left stops a new order.
    let starts_order = matches!(
        parts.as_slice(),
        ["api", "orders"]
            | ["api", "checkout"]
            | ["api", "inquiries", _, "order"]
            | ["api", "orders", _, "reorder"]
            | ["api", "documents", _, "order"]
    );
    if starts_order {
        if let Some(why) = s.payment_hold(actor) {
            return web::domain::<Value>(Err(why)).map(plain);
        }
    }
    // The newer parts of the site answer first, so each can take a step of an order.
    let mut handled = crate::wholesale_pay::post(&mut s, c, r, &parts, &b, &mut effects);
    if handled.is_none() {
        handled = crate::wholesale_chargeback::post(&mut s, c, &parts, &b, &mut effects);
    }
    if handled.is_none() {
        handled = crate::wholesale_trade::post(&mut s, c, r, &parts, &b, &mut effects);
    }
    if handled.is_none() {
        handled = crate::wholesale_source::post(&mut s, c, r, &parts, &b, &mut effects);
    }
    if handled.is_none() {
        handled = crate::wholesale_chat::post(&mut s, c, r, &parts, &b, &mut effects);
    }
    if handled.is_none() {
        handled = crate::wholesale_store::post(&mut s, c, r, &parts, &b, &mut effects);
    }
    let outcome: std::result::Result<(Value, (String, Params)), String> = match handled {
        Some(outcome) => outcome,
        None => match parts.as_slice() {
            ["api", "messages", "recall"] => s
                .recall(actor, &text("conversation"), &text("message"))
                .map(|()| {
                    (
                        json!({"conversation": text("conversation"), "recalled": text("message")}),
                        chat(&text("conversation")),
                    )
                }),
            ["api", "messages", "read-all"] => {
                let n = s.read_all(actor);
                Ok((json!({"read": n}), to("/message/messenger.htm", &[])))
            }
            // The steps of an order are answered above, each by the part of the site
            // that owns it; a step nobody knows is no order's.
            ["api", "orders", _, _] => Err("unknown order".to_owned()),
            ["api", "products", id, "favorite"] => s.favorite(actor, id).map(|on| {
                (
                    json!({"product": id, "favorite": on}),
                    to("/favorites", &[]),
                )
            }),
            ["api", "suppliers", id, "favorite"] => s.follow(actor, id).map(|on| {
                (
                    json!({"supplier": id, "favorite": on}),
                    to("/favorites", &[]),
                )
            }),
            ["api", "coupons", id, "collect"] => s.collect(actor, id).map(|()| {
                (
                    json!({"coupon": id, "collected": true}),
                    to("/coupon/buyer_coupon_list.htm", &[]),
                )
            }),
            ["api", "account"] => {
                let account = s.update_account(actor, &b);
                let next = match text("next").as_str() {
                    "dropshipping" => to("/buyer/dropshipping/products", &[]),
                    "tax" => to("/tax", &[]),
                    _ => to("/account/settings", &[]),
                };
                Ok((json!(account), next))
            }
            ["api", "seller", "start"] => s
                .start_selling(actor, &text("name"), &text("location"))
                .map(|store| (json!(store), to("/seller", &[]))),
            ["api", "seller", "products", id, step @ ("delist" | "relist")] => {
                s.set_listed(actor, id, *step == "relist", tick).map(|p| {
                    let next = to(&format!("/seller/products/{}", p.id), &[]);
                    (json!(p), next)
                })
            }
            ["api", "seller", "reviews", product, review] => s
                .reply_review(actor, product, review, &text("text"))
                .map(|()| {
                    (
                        json!({"product": product, "review": review}),
                        to("/seller/reviews", &[]),
                    )
                }),
            _ => return web::error(404, "route not found").map(plain),
        },
    };
    s.watch(tick);
    let (value, (next, params)) = match outcome {
        Ok(v) => v,
        Err(e) => return web::domain::<Value>(Err(e)).map(plain),
    };
    web::save(state, &s)?;
    // A browser form wants the page it just changed; an API client wants the record.
    let submitted = r.header("content-type").is_some_and(|h| {
        h.starts_with("application/x-www-form-urlencoded") || h.starts_with("multipart/form-data")
    });
    let response = if submitted {
        render(&s, c, &address(&next, &params), &next, &params)?
    } else {
        HttpResponse::json(200, &value)?
    };
    Ok(ServiceTransition { response, effects })
}
