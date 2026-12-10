//! Sourcing on the wholesale marketplace: a request for quotation with its terms and its
//! limit of quotes, a supplier's quotation with everything a buyer compares (price,
//! minimum order, lead time, trade term, shipping, payment split, sample), the comparison
//! itself, sample orders, variants, a repeat of an earlier order, and dropshipping.
//!
//! The pages are in `wholesale_source_view.rs`; this file holds the rules and the routes.
#[path = "wholesale_source_view.rs"]
mod view;
use crate::wholesale::{cents, date, Inquiry, Params, Quote, Supplier, COMPLETED, UNPAID};
use crate::wholesale_chat::ATTACHMENT_LIMIT;
use crate::wholesale_trade::{Terms, INCOTERMS};
use crate::wholesale_view::WView;
use crate::{confirmation, Attachment, Order, OrderItem, Product, ShopState};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::{ServiceContext, ServiceEffect};
use cw_service_common as web;
use cw_service_common::civil::{civil, DAY_US, MINUTE_US};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// A request for quotation takes this many quotes and no more.
pub(crate) const QUOTE_SLOTS: usize = 10;
/// A request takes quotes for this long, and a quote stands for this long, when the form
/// names no date.
pub(crate) const RFQ_DAYS: u64 = 30;
pub(crate) const QUOTE_DAYS: u64 = 30;
/// The files one request carries.
const ATTACHMENTS: usize = 5;
/// `Order.kind` of an order for samples, and of one sent to a customer of the buyer's.
pub(crate) const SAMPLE: &str = "sample";
pub(crate) const DROPSHIP: &str = "dropship";
/// What a supplier charges to send one dropshipping order to its customer.
pub(crate) const DROPSHIP_SHIPPING_CENTS: u64 = 450;
/// Where a dropshipper's own store runs.
pub(crate) const PLATFORMS: &[&str] = &[
    "Own website",
    "Online store builder",
    "Marketplace storefront",
    "Social media shop",
];
/// What a request's page sorts its quotes by: the key and the link's words.
pub(crate) const SORTS: &[(&str, &str)] = &[
    ("price", "Price"),
    ("lead", "Lead time"),
    ("rating", "Rating"),
];

/// An imported listing as it stands in the buyer's own store.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StoreListing {
    pub retail_cents: u64,
    pub tick: u64,
}
/// What a buyer asks for: an inquiry about a listing, or with no listing a request for
/// quotation.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ask {
    pub product: String,
    pub sku: String,
    pub title: String,
    pub category: String,
    pub qty: u64,
    pub unit: String,
    pub target_cents: u64,
    pub destination: String,
    pub incoterm: String,
    pub text: String,
    /// The tick it stops taking quotes at; 0 is thirty days from now.
    pub expires: u64,
    pub attachments: Vec<Attachment>,
}
/// What a store offers on a request.
#[derive(Clone, Debug, Default)]
pub(crate) struct Bid {
    pub price_cents: u64,
    pub moq: u64,
    pub lead_days: u64,
    pub incoterm: String,
    pub shipping_cents: u64,
    pub deposit_percent: u64,
    /// The tick the offer lapses at; 0 is thirty days from now.
    pub valid_until: u64,
    pub sample_cents: u64,
    pub text: String,
}
/// One quote of a request as the comparison shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Compared<'a> {
    pub supplier: &'a str,
    pub quote: &'a Quote,
    /// The asked quantity at the quoted price, with the shipping.
    pub total_cents: u64,
    pub rating_tenths: u64,
    pub expired: bool,
    pub lowest: bool,
}

impl Inquiry {
    /// A request for quotation is open to every store; an inquiry goes to one.
    pub fn is_rfq(&self) -> bool {
        self.supplier.is_empty()
    }
    pub fn expired(&self, tick: u64) -> bool {
        self.expires > 0 && tick >= self.expires
    }
    pub fn slots_left(&self) -> usize {
        QUOTE_SLOTS.saturating_sub(self.quotes.len())
    }
    /// Whether a store that has not quoted yet still may, as far as the record says. The
    /// expiry is a timer's to record.
    pub(crate) fn taking_quotes(&self) -> bool {
        self.closed == 0
            && self.status != "Closed"
            && self.status != "Ordered"
            && (!self.is_rfq() || self.slots_left() > 0)
    }
    /// `Open` (`New` for an inquiry to one supplier), `Quoted`, `Closed` or `Ordered`.
    pub fn state(&self, tick: u64) -> &'static str {
        if self.status == "Ordered" {
            "Ordered"
        } else if self.closed > 0 || self.status == "Closed" || self.expired(tick) {
            "Closed"
        } else if !self.quotes.is_empty() {
            "Quoted"
        } else if self.is_rfq() {
            "Open"
        } else {
            "New"
        }
    }
    pub(crate) fn unit_word(&self, n: u64) -> String {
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
}
impl Quote {
    pub fn expired(&self, tick: u64) -> bool {
        self.valid_until > 0 && tick >= self.valid_until
    }
    /// The asked quantity at this price, with the shipping.
    pub fn total_cents(&self, qty: u64) -> u64 {
        self.price_cents
            .saturating_mul(qty)
            .saturating_add(self.shipping_cents)
    }
}
impl Order {
    /// What the order list and the order's page call an order that is not an ordinary one.
    pub fn kind_label(&self) -> Option<&'static str> {
        match self.kind.as_str() {
            SAMPLE => Some("Sample order"),
            DROPSHIP => Some("Dropshipping order"),
            _ => None,
        }
    }
}
impl Product {
    pub(crate) fn sku(&self, id: &str) -> Option<&crate::Sku> {
        self.skus.iter().find(|v| v.id == id)
    }
    /// A line's title: the listing's, with the variant's name when there is one.
    pub(crate) fn line_title(&self, sku: &str) -> String {
        match self.sku(sku) {
            Some(v) => format!("{} ({})", self.title, v.name),
            None => self.title.clone(),
        }
    }
}

/// A cart line's key: the listing, and its variant after a `#`.
pub(crate) fn cart_key(product: &str, sku: &str) -> String {
    if sku.is_empty() {
        product.to_owned()
    } else {
        format!("{product}#{sku}")
    }
}
pub(crate) fn cart_parts(key: &str) -> (&str, &str) {
    key.split_once('#').unwrap_or((key, ""))
}
fn print_of(bytes: &[u8]) -> String {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in bytes {
        h = (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub(crate) fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
pub(crate) fn unbase64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if c == b'=' {
            break;
        }
        let v = B64.iter().position(|x| *x == c)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}
/// A file as the site keeps it.
pub(crate) fn attachment(
    name: &str,
    mime: &str,
    bytes: &[u8],
) -> std::result::Result<Attachment, String> {
    if bytes.len() > ATTACHMENT_LIMIT {
        return Err(format!(
            "{name} is too large: a file may be at most {} KB",
            ATTACHMENT_LIMIT / 1024
        ));
    }
    if name.trim().is_empty() {
        return Err("a file needs a name".into());
    }
    Ok(Attachment {
        name: name.trim().to_owned(),
        mime: if mime.trim().is_empty() {
            "application/octet-stream".to_owned()
        } else {
            mime.trim().to_owned()
        },
        size: bytes.len() as u64,
        print: print_of(bytes),
        data: base64(bytes),
    })
}

/// A line that can be ordered: the store it is with, and the line.
type Line = (String, OrderItem);

impl ShopState {
    // ---- requests and quotes ----------------------------------------------------------
    /// An inquiry about a listing goes to its supplier and into the messenger; with no
    /// listing it is a request for quotation, open to every store until it has ten quotes,
    /// expires or is closed.
    pub(crate) fn send_inquiry(
        &mut self,
        actor: &str,
        a: Ask,
        tick: u64,
    ) -> std::result::Result<Inquiry, String> {
        if a.qty == 0 {
            return Err("a quantity is required".into());
        }
        let incoterm = a.incoterm.trim().to_ascii_uppercase();
        if !incoterm.is_empty() && !INCOTERMS.iter().any(|(t, ..)| *t == incoterm) {
            return Err("the trade term is one of EXW, FOB, CIF and DDP".into());
        }
        if a.attachments.len() > ATTACHMENTS {
            return Err(format!("a request carries at most {ATTACHMENTS} files"));
        }
        let mut inquiry = Inquiry {
            id: self.take_inquiry_id(),
            buyer: actor.to_owned(),
            qty: a.qty,
            unit: a.unit.trim().to_owned(),
            text: a.text.trim().to_owned(),
            tick,
            target_cents: a.target_cents,
            destination: a.destination.trim().to_owned(),
            incoterm,
            attachments: a.attachments,
            ..Inquiry::default()
        };
        if a.product.is_empty() {
            if a.title.trim().is_empty() {
                return Err("say what you are looking for".into());
            }
            if !a.category.is_empty() && !self.categories.iter().any(|c| c.id == a.category) {
                return Err("choose one of the site's categories".into());
            }
            inquiry.expires = match a.expires {
                0 => tick + RFQ_DAYS * DAY_US,
                at if at <= tick => return Err("the request must stay open past today".into()),
                at => at,
            };
            inquiry.title = a.title.trim().to_owned();
            inquiry.category = a.category;
            inquiry.status = "Open".into();
            if inquiry.unit.is_empty() {
                inquiry.unit = "piece".into();
            }
        } else {
            let p = self
                .listing_for(actor, &a.product)
                .ok_or("unknown product")?
                .clone();
            if self.runs(actor, &p.supplier) {
                return Err("this is your own listing".into());
            }
            if !a.sku.is_empty() && p.sku(&a.sku).is_none() {
                return Err("unknown variant".into());
            }
            inquiry.product = p.id.clone();
            inquiry.sku = a.sku;
            inquiry.supplier = p.supplier.clone();
            inquiry.title = p.line_title(&inquiry.sku);
            inquiry.unit = p.unit_word(1);
            inquiry.category = p.category.clone();
            inquiry.status = "New".into();
            let line = format!(
                "Inquiry {}: {} {} of {}. {}",
                inquiry.id,
                a.qty,
                p.unit_word(a.qty),
                inquiry.title,
                inquiry.text
            );
            self.tell(actor, actor, &p.supplier, &p.id, line.trim(), tick)?;
        }
        self.inquiries.insert(inquiry.id.clone(), inquiry.clone());
        Ok(inquiry)
    }
    /// Why a store may not send a new quote on a request, if it may not.
    pub(crate) fn quote_refusal(&self, store: &Supplier, i: &Inquiry, tick: u64) -> Option<String> {
        let revising = i.quotes.contains_key(&store.id);
        match i.state(tick) {
            "Ordered" => return Some("this request was already ordered".into()),
            "Closed" => return Some("this request is closed".into()),
            _ => {}
        }
        if revising || !i.is_rfq() {
            return None;
        }
        if i.slots_left() == 0 {
            return Some(format!("this request already has {QUOTE_SLOTS} quotes"));
        }
        let quota = store.quote_quota();
        (store.quotes_used(tick) >= quota).then(|| {
            format!("your store has used its {quota} quotes on requests for quotation this month")
        })
    }
    /// A store's quotation on a request. One quote a store: a second revises the first and
    /// spends nothing; a first one on a request for quotation spends one of the store's
    /// quotes of the month.
    pub(crate) fn bid(
        &mut self,
        actor: &str,
        inquiry: &str,
        b: Bid,
        tick: u64,
    ) -> std::result::Result<Inquiry, String> {
        let store = self
            .store_of(actor)
            .ok_or("only a supplier can quote")?
            .clone();
        let found = self.inquiries.get(inquiry).ok_or("unknown inquiry")?;
        if !found.supplier.is_empty() && found.supplier != store.id {
            return Err("unknown inquiry".into());
        }
        if found.buyer == actor {
            return Err("this is your own request".into());
        }
        if let Some(why) = self.quote_refusal(&store, found, tick) {
            return Err(why);
        }
        if b.price_cents == 0 {
            return Err("a unit price is required".into());
        }
        let incoterm = b.incoterm.trim().to_ascii_uppercase();
        if !incoterm.is_empty() && !INCOTERMS.iter().any(|(t, ..)| *t == incoterm) {
            return Err("the trade term is one of EXW, FOB, CIF and DDP".into());
        }
        if b.deposit_percent > 100 {
            return Err("the initial payment is a share of 100".into());
        }
        let valid_until = match b.valid_until {
            0 => tick + QUOTE_DAYS * DAY_US,
            at if at <= tick => return Err("the quote must be valid past today".into()),
            at => at,
        };
        let (buyer, product) = (found.buyer.clone(), found.product.clone());
        let first = !found.quotes.contains_key(&store.id);
        let spends = first && found.is_rfq();
        let line = format!(
            "Quote for {}: {} per {}. {}",
            found.id,
            crate::money(b.price_cents),
            found.unit_word(1),
            b.text.trim()
        );
        // The quote is also a message, so the buyer sees it where they talk to suppliers.
        self.tell(actor, &buyer, &store.id, &product, line.trim(), tick)?;
        let found = self.inquiries.get_mut(inquiry).ok_or("unknown inquiry")?;
        let document = found
            .quotes
            .get(&store.id)
            .map(|q| q.document.clone())
            .unwrap_or_default();
        found.quotes.insert(
            store.id.clone(),
            Quote {
                price_cents: b.price_cents,
                text: b.text.trim().to_owned(),
                by: actor.to_owned(),
                tick,
                moq: b.moq,
                lead_days: b.lead_days,
                incoterm,
                shipping_cents: b.shipping_cents,
                deposit_percent: b.deposit_percent,
                valid_until,
                sample_cents: b.sample_cents,
                document,
            },
        );
        found.status = "Quoted".into();
        let found = found.clone();
        if spends {
            if let Some(s) = self.suppliers.get_mut(&store.id) {
                *s.membership
                    .quotes
                    .entry(civil(tick).month_key())
                    .or_default() += 1;
            }
        }
        Ok(found)
    }
    /// The buyer stops a request taking quotes. The quotes it has can still be taken.
    pub(crate) fn close_request(
        &mut self,
        actor: &str,
        inquiry: &str,
        tick: u64,
    ) -> std::result::Result<Inquiry, String> {
        let i = self
            .inquiries
            .get_mut(inquiry)
            .filter(|i| i.buyer == actor)
            .ok_or("unknown inquiry")?;
        match i.state(tick) {
            "Ordered" => return Err("this request was already ordered".into()),
            "Closed" => return Err("this request is already closed".into()),
            _ => {}
        }
        i.closed = tick.max(1);
        i.status = "Closed".into();
        Ok(i.clone())
    }
    /// The quotes of a request side by side, in the order asked for: `price` (the unit
    /// price, lowest first), `lead` (the shortest lead time first; a quote that names none
    /// comes last) or `rating` (the best rated supplier first). The lowest total among
    /// the quotes that still stand is marked.
    pub(crate) fn compare<'a>(
        &'a self,
        i: &'a Inquiry,
        sort: &str,
        tick: u64,
    ) -> Vec<Compared<'a>> {
        let mut rows: Vec<Compared<'a>> = i
            .quotes
            .iter()
            .map(|(supplier, quote)| Compared {
                supplier,
                quote,
                total_cents: quote.total_cents(i.qty),
                rating_tenths: self
                    .suppliers
                    .get(supplier)
                    .map_or(0, Supplier::stars_tenths),
                expired: quote.expired(tick),
                lowest: false,
            })
            .collect();
        let best = rows
            .iter()
            .filter(|r| !r.expired)
            .map(|r| (r.total_cents, r.supplier))
            .min()
            .map(|(_, supplier)| supplier.to_owned());
        for row in &mut rows {
            row.lowest = best.as_deref() == Some(row.supplier);
        }
        match sort {
            "lead" => rows.sort_by_key(|r| {
                (
                    r.quote.lead_days == 0,
                    r.quote.lead_days,
                    r.quote.price_cents,
                    r.supplier,
                )
            }),
            "rating" => rows.sort_by(|a, b| {
                b.rating_tenths
                    .cmp(&a.rating_tenths)
                    .then_with(|| a.quote.price_cents.cmp(&b.quote.price_cents))
                    .then_with(|| a.supplier.cmp(b.supplier))
            }),
            _ => rows.sort_by_key(|r| (r.quote.price_cents, r.total_cents, r.supplier)),
        }
        rows
    }

    // ---- placing an order -------------------------------------------------------------
    /// One line of an order for a listing, checked: the listing is on sale and not the
    /// actor's own, the variant exists, the quantity reaches the minimum (an ordinary
    /// order), stays within the samples a buyer may take (a sample order) and within the
    /// stock of the listing and of the variant. Priced at the tier the quantity reaches
    /// plus what the variant adds; a sample at the sample price.
    pub(crate) fn line_for(
        &self,
        actor: &str,
        product: &str,
        sku: &str,
        qty: u64,
        kind: &str,
    ) -> std::result::Result<Line, String> {
        let p = self.listing_for(actor, product).ok_or("unknown product")?;
        if self.runs(actor, &p.supplier) {
            return Err("this is your own listing".into());
        }
        if !p.listed() {
            return Err("this listing is not on sale".into());
        }
        let variant = match (p.skus.is_empty(), sku) {
            (true, "") => None,
            (true, _) => return Err("this listing has no variants".into()),
            (false, "") => return Err("choose a variant".into()),
            (false, id) => Some(p.sku(id).ok_or("unknown variant")?),
        };
        if qty == 0 {
            return Err("a quantity is required".into());
        }
        let extra = variant.map_or(0, |v| v.extra_cents);
        let price = match kind {
            "" => {
                if qty < p.min_order() {
                    return Err(format!(
                        "the minimum order is {} {}",
                        p.min_order(),
                        p.unit_word(p.min_order())
                    ));
                }
                p.unit_price(qty) + extra
            }
            DROPSHIP => p.unit_price(qty) + extra,
            SAMPLE => {
                if p.sample_cents == 0 {
                    return Err("this listing offers no sample".into());
                }
                let most = p.sample_max.max(1);
                if qty > most {
                    return Err(format!(
                        "a buyer may order at most {most} {} as a sample",
                        p.unit_word(most)
                    ));
                }
                p.sample_cents
            }
            _ => return Err("an order is ordinary, a sample or a dropshipping order".into()),
        };
        if qty > p.stock {
            return Err(format!("only {} in stock", p.stock));
        }
        if let Some(v) = variant.filter(|v| qty > v.stock) {
            return Err(format!("only {} of {} in stock", v.stock, v.name));
        }
        Ok((
            p.supplier.clone(),
            OrderItem {
                product: p.id.clone(),
                title: p.line_title(sku),
                qty,
                price_cents: price,
                sku: sku.to_owned(),
            },
        ))
    }
    /// Writes an order for lines already checked, unpaid, and takes their stock.
    fn place_order(
        &mut self,
        actor: &str,
        supplier: &str,
        items: Vec<OrderItem>,
        what: &str,
        tick: u64,
        dress: impl FnOnce(&mut Order),
    ) -> std::result::Result<Order, String> {
        let mut total = 0u64;
        for item in &items {
            total = item
                .price_cents
                .checked_mul(item.qty)
                .and_then(|line| total.checked_add(line))
                .ok_or("the order is too large")?;
        }
        let id = self.take_order_id("");
        let mut order = Order {
            confirmation: confirmation("TA", actor, &id),
            id: id.clone(),
            buyer: actor.to_owned(),
            tick,
            items,
            total_cents: total,
            status: UNPAID.into(),
            supplier: supplier.to_owned(),
            ..Order::default()
        };
        dress(&mut order);
        // An order ships to the buyer's own address when nothing named another, as the
        // address book of a real account fills a checkout. An order taken at a quote on a
        // request that named no place had none, and its supplier's sales person, paid in
        // full on a CIF order, wrote that the freight waited for the buyer's zip code and
        // never shipped (the agent evaluation, gemini, seeds 3 and 4).
        if order.trade.destination.is_empty() {
            if let Some(a) = self.accounts.get(actor) {
                let country = if a.country.is_empty() {
                    "US"
                } else {
                    a.country.as_str()
                };
                order.trade.destination = if a.postcode.is_empty() {
                    country.to_owned()
                } else {
                    format!("{}, {country}", a.postcode)
                };
            }
        }
        order.note(tick, actor, what);
        for item in &order.items {
            self.take_stock(actor, &id, item, tick);
        }
        self.orders.insert(id, order.clone());
        Ok(order)
    }
    /// An order for one listing. `kind` is empty for an ordinary order (at least the
    /// minimum order), `sample` (at the sample price, paid in full, no minimum) or
    /// `dropship` (one unit or more of a product the buyer imported, sent to `ship_to`).
    /// Stock is held from this moment.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn order_listing(
        &mut self,
        actor: &str,
        product: &str,
        sku: &str,
        qty: u64,
        kind: &str,
        ship_to: &str,
        tick: u64,
    ) -> std::result::Result<Order, String> {
        let (supplier, item) = self.line_for(actor, product, sku, qty, kind)?;
        let ship_to = ship_to.trim();
        if kind == DROPSHIP {
            let imported = self
                .imports
                .get(actor)
                .is_some_and(|l| l.iter().any(|p| p == product));
            if !imported {
                return Err("import this product to your store first".into());
            }
            if ship_to.is_empty() {
                return Err("the customer's name and address are required".into());
            }
        }
        let what = match kind {
            SAMPLE => "Sample order placed".to_owned(),
            DROPSHIP => format!("Dropshipping order placed, to be sent to {ship_to}"),
            _ => "Order placed".to_owned(),
        };
        self.place_order(actor, &supplier, vec![item], &what, tick, |o| {
            kind.clone_into(&mut o.kind);
            if kind == DROPSHIP {
                ship_to.clone_into(&mut o.ship_to);
                o.trade.shipping_cents = DROPSHIP_SHIPPING_CENTS;
                ship_to.clone_into(&mut o.trade.destination);
            }
        })
    }
    /// The order a buyer would place on a quote, checked: the store it is with, the line
    /// and the terms. `kind` is empty (the quoted price for `qty`, or for the quantity
    /// asked when `qty` is 0) or `sample` (one unit at the quote's sample price, paid in
    /// full). An expired quote cannot be taken, and a request is ordered once.
    pub(crate) fn quote_line(
        &self,
        actor: &str,
        inquiry: &str,
        supplier: &str,
        kind: &str,
        qty: u64,
        tick: u64,
    ) -> std::result::Result<(Line, Terms), String> {
        let found = self
            .inquiries
            .get(inquiry)
            .filter(|i| i.buyer == actor)
            .ok_or("unknown inquiry")?;
        let quote = found.quotes.get(supplier).ok_or("no such quote")?;
        let sample = match kind {
            "" => false,
            SAMPLE => true,
            _ => return Err("a quote is taken as an order or as a sample order".into()),
        };
        if !sample && found.status == "Ordered" {
            return Err("this request was already ordered".into());
        }
        if quote.expired(tick) {
            return Err(format!("this quote expired on {}", date(quote.valid_until)));
        }
        let (qty, price) = if sample {
            if quote.sample_cents == 0 {
                return Err("this quote offers no sample".into());
            }
            (1, quote.sample_cents)
        } else {
            let qty = if qty == 0 { found.qty } else { qty };
            if qty < quote.moq {
                return Err(format!(
                    "the quote's minimum order is {} {}",
                    quote.moq,
                    found.unit_word(quote.moq)
                ));
            }
            (qty, quote.price_cents)
        };
        if let Some(p) = self.products.get(&found.product) {
            if qty > p.stock {
                return Err(format!("only {} in stock", p.stock));
            }
            if let Some(v) = p.sku(&found.sku).filter(|v| qty > v.stock) {
                return Err(format!("only {} of {} in stock", v.stock, v.name));
            }
        }
        let terms = Terms {
            incoterm: if sample {
                String::new()
            } else if quote.incoterm.is_empty() {
                found.incoterm.clone()
            } else {
                quote.incoterm.clone()
            },
            // A sample goes by courier to the door in a few days, whatever the quote's
            // term for the full quantity.
            ship_days: if sample { 3 } else { quote.lead_days },
            shipping_cents: if sample { 0 } else { quote.shipping_cents },
            deposit_percent: if sample { 100 } else { quote.deposit_percent },
            requirements: found.text.clone(),
            destination: found.destination.clone(),
            ..Terms::default()
        }
        .checked()?;
        let item = OrderItem {
            product: found.product.clone(),
            title: found.title.clone(),
            qty,
            price_cents: price,
            sku: found.sku.clone(),
        };
        Ok(((supplier.to_owned(), item), terms))
    }
    /// The buyer takes a supplier's quote: an order on the quote's terms, unpaid.
    pub(crate) fn take_quote(
        &mut self,
        actor: &str,
        inquiry: &str,
        supplier: &str,
        kind: &str,
        qty: u64,
        tick: u64,
    ) -> std::result::Result<Order, String> {
        let ((store, item), terms) = self.quote_line(actor, inquiry, supplier, kind, qty, tick)?;
        let sample = kind == SAMPLE;
        let what = if sample {
            "Sample order placed"
        } else {
            "Order placed"
        };
        let order = self.place_order(actor, &store, vec![item], what, tick, |o| {
            inquiry.clone_into(&mut o.inquiry);
            o.set_terms(terms);
            if sample {
                o.kind = SAMPLE.into();
            }
        })?;
        if !sample {
            if let Some(i) = self.inquiries.get_mut(inquiry) {
                i.status = "Ordered".into();
            }
        }
        Ok(order)
    }
    /// The lines of a completed order as they would be ordered again today: each at
    /// today's price for its quantity. The reason, when a line cannot be.
    pub(crate) fn reorder_lines(
        &self,
        actor: &str,
        o: &Order,
    ) -> std::result::Result<Vec<OrderItem>, String> {
        if o.buyer != actor {
            return Err("unknown order".into());
        }
        if o.status != COMPLETED {
            return Err("only a completed order can be bought again".into());
        }
        if o.kind == SAMPLE {
            return Err("a sample is ordered once: order the full quantity instead".into());
        }
        if o.items.is_empty() {
            return Err("this order has no lines".into());
        }
        let mut lines = Vec::new();
        for item in &o.items {
            // Goods made to a quotation have no listing price: the line repeats as it
            // was agreed, and the store confirms the new order before it is payable.
            if item.product.is_empty() {
                lines.push(item.clone());
                continue;
            }
            let on_sale = self
                .products
                .get(&item.product)
                .is_some_and(|p| p.listed() && p.supplier == o.supplier);
            if !on_sale {
                return Err(format!("{} is no longer on sale", item.title));
            }
            let (_, line) = self
                .line_for(actor, &item.product, &item.sku, item.qty, &o.kind)
                .map_err(|why| match why.as_str() {
                    "unknown variant" | "choose a variant" | "this listing has no variants" => {
                        format!("{} is no longer sold in this variant", item.title)
                    }
                    _ => format!("{}: {why}", item.title),
                })?;
            lines.push(line);
        }
        Ok(lines)
    }
    /// "Buy again": a new order with the lines and the terms of a completed one, at
    /// today's price.
    pub(crate) fn reorder(
        &mut self,
        actor: &str,
        order: &str,
        tick: u64,
    ) -> std::result::Result<Order, String> {
        let old = self
            .orders
            .get(order)
            .filter(|o| o.buyer == actor)
            .ok_or("unknown order")?
            .clone();
        let lines = self.reorder_lines(actor, &old)?;
        let custom = lines.iter().any(|line| line.product.is_empty());
        let what = if custom {
            format!(
                "Order submitted again for the supplier to confirm: it repeats order {}",
                old.id
            )
        } else {
            format!("Order placed again: it repeats order {}", old.id)
        };
        self.place_order(actor, &old.supplier, lines, &what, tick, |o| {
            if custom {
                o.status = crate::wholesale::TO_CONFIRM.into();
                o.trade.drafted_by = actor.to_owned();
                o.trade.drafted = tick.max(1);
            }
            o.kind.clone_from(&old.kind);
            o.ship_to.clone_from(&old.ship_to);
            o.reorder_of.clone_from(&old.id);
            let t = &old.trade;
            o.set_terms(Terms {
                incoterm: t.incoterm.clone(),
                ship_method: t.ship_method.clone(),
                ship_days: t.ship_days,
                shipping_cents: t.shipping_cents,
                deposit_percent: t.deposit_percent,
                balance_due: t.balance_due.clone(),
                balance_days: t.balance_days,
                requirements: t.requirements.clone(),
                destination: t.destination.clone(),
            });
        })
    }
    /// What "Order the full quantity" on a completed sample order would send, when it
    /// would be accepted: the route and its fields.
    pub(crate) fn full_order(
        &self,
        actor: &str,
        o: &Order,
        tick: u64,
    ) -> std::result::Result<(String, Vec<(String, String)>), String> {
        if o.buyer != actor || o.kind != SAMPLE || o.status != COMPLETED {
            return Err("only a completed sample order leads to a full order".into());
        }
        let pair = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        if let Some(i) = self.inquiries.get(&o.inquiry) {
            let qty = i.qty.max(i.quotes.get(&o.supplier).map_or(0, |q| q.moq));
            self.quote_line(actor, &i.id, &o.supplier, "", qty, tick)?;
            return Ok((
                format!("/api/inquiries/{}/order", i.id),
                vec![pair("supplier", &o.supplier), pair("qty", &qty.to_string())],
            ));
        }
        let item = o.items.first().ok_or("this order has no lines")?;
        let p = self
            .products
            .get(&item.product)
            .filter(|p| p.listed())
            .ok_or_else(|| format!("{} is no longer on sale", item.title))?;
        let qty = p.min_order();
        self.line_for(actor, &p.id, &item.sku, qty, "")?;
        Ok((
            "/api/orders".to_owned(),
            vec![
                pair("product", &p.id),
                pair("sku", &item.sku),
                pair("qty", &qty.to_string()),
            ],
        ))
    }

    // ---- the cart ---------------------------------------------------------------------
    /// Sets a cart line; a quantity of 0 removes it. A line is a listing and, where the
    /// listing has variants, one of them.
    pub(crate) fn set_cart_line(
        &mut self,
        actor: &str,
        product: &str,
        sku: &str,
        qty: u64,
    ) -> std::result::Result<u64, String> {
        let key = cart_key(product, sku);
        if qty > 0 {
            self.line_for(actor, product, sku, qty, "")?;
        } else if !self.products.contains_key(product) {
            return Err("unknown product".into());
        }
        let cart = self.carts.entry(actor.to_owned()).or_default();
        if qty == 0 {
            cart.remove(&key);
        } else {
            cart.insert(key, qty);
        }
        if cart.is_empty() {
            self.carts.remove(actor);
        }
        Ok(qty)
    }
    /// One order a cart line, all or none: a line that cannot be ordered stops the lot.
    pub(crate) fn checkout_cart(
        &mut self,
        actor: &str,
        tick: u64,
    ) -> std::result::Result<Vec<Order>, String> {
        let lines = self.carts.get(actor).cloned().unwrap_or_default();
        if lines.is_empty() {
            return Err("the cart is empty".into());
        }
        let mut trial = self.clone();
        let mut orders = Vec::new();
        for (key, qty) in &lines {
            let (product, sku) = cart_parts(key);
            orders.push(trial.order_listing(actor, product, sku, *qty, "", "", tick)?);
        }
        trial.carts.remove(actor);
        *self = trial;
        Ok(orders)
    }

    // ---- dropshipping -----------------------------------------------------------------
    /// The buyer's own store: its name, where it runs, and what a cost is multiplied by.
    pub(crate) fn set_store(
        &mut self,
        actor: &str,
        name: &str,
        platform: &str,
        multiplier: &str,
    ) -> std::result::Result<crate::Account, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("your store needs a name".into());
        }
        let platform = PLATFORMS
            .iter()
            .find(|p| **p == platform.trim())
            .ok_or_else(|| format!("the platform is one of: {}", PLATFORMS.join(", ")))?;
        let times =
            cents(multiplier).map_err(|_| "the price multiplier is a number such as 2.5")?;
        if !(100..=10_000).contains(&times) {
            return Err("the price multiplier is between 1 and 100".into());
        }
        let a = self.accounts.entry(actor.to_owned()).or_default();
        name.clone_into(&mut a.store_name);
        a.store_platform = (*platform).to_owned();
        a.store_multiplier = times;
        Ok(a.clone())
    }
    /// What the buyer's store asks for one unit: the cost times the store's multiplier,
    /// plus the shipping. 0 while the store has no multiplier.
    pub(crate) fn retail_cents(&self, actor: &str, p: &Product) -> u64 {
        let times = self.accounts.get(actor).map_or(0, |a| a.store_multiplier);
        if times == 0 {
            return 0;
        }
        (p.unit_price(1).saturating_mul(times)).div_ceil(100) + DROPSHIP_SHIPPING_CENTS
    }
    /// Lists an imported product in the buyer's own store at today's retail price, or
    /// takes it out again. Reports the listing it now has there, if any.
    pub(crate) fn push(
        &mut self,
        actor: &str,
        product: &str,
        tick: u64,
    ) -> std::result::Result<Option<StoreListing>, String> {
        let imported = self
            .imports
            .get(actor)
            .is_some_and(|l| l.iter().any(|p| p == product));
        if !imported {
            return Err("import this product to your store first".into());
        }
        let p = self.products.get(product).ok_or("unknown product")?;
        let retail = self.retail_cents(actor, p);
        let listed = p.listed();
        let a = self.accounts.entry(actor.to_owned()).or_default();
        if a.store_products.remove(product).is_some() {
            return Ok(None);
        }
        if a.store_name.is_empty() || retail == 0 {
            return Err("set up your store first: its name, platform and price multiplier".into());
        }
        if !listed {
            return Err("this listing is not on sale".into());
        }
        let listing = StoreListing {
            retail_cents: retail,
            tick: tick.max(1),
        };
        a.store_products.insert(product.to_owned(), listing.clone());
        Ok(Some(listing))
    }
    /// The buyer's dropshipping orders, newest first.
    pub(crate) fn dropship_orders(&self, actor: &str) -> Vec<&Order> {
        self.trade_orders(actor, false)
            .into_iter()
            .filter(|o| o.kind == DROPSHIP)
            .collect()
    }
}

/// A request as a program reads it: the record, its state now, the quote slots left, and
/// the comparison in the order asked for. A store sees its own quote only.
pub(crate) fn inquiry_json(
    s: &ShopState,
    actor: &str,
    i: &Inquiry,
    sort: &str,
    tick: u64,
) -> Value {
    let mine = i.buyer == actor;
    let store = s.store_of(actor).map(|x| x.id.as_str());
    let rows: Vec<Value> = s
        .compare(i, sort, tick)
        .into_iter()
        .filter(|r| mine || store == Some(r.supplier))
        .map(|r| {
            let x = s.suppliers.get(r.supplier);
            json!({
                "supplier": r.supplier,
                "name": x.map(|x| x.name.clone()),
                "rating_tenths": r.rating_tenths,
                "years": x.map_or(0, |x| x.years),
                "verified": x.is_some_and(|x| x.verified),
                "price_cents": r.quote.price_cents,
                "total_cents": r.total_cents,
                "moq": r.quote.moq,
                "lead_days": r.quote.lead_days,
                "incoterm": r.quote.incoterm,
                "shipping_cents": r.quote.shipping_cents,
                "deposit_percent": r.quote.deposit_percent,
                "sample_cents": r.quote.sample_cents,
                "valid_until": r.quote.valid_until,
                "text": r.quote.text,
                "expired": r.expired,
                "lowest": mine && r.lowest,
            })
        })
        .collect();
    let mut record = json!(i);
    if !mine {
        record["quotes"] = json!(i
            .quotes
            .iter()
            .filter(|(id, _)| store == Some(id.as_str()))
            .collect::<BTreeMap<_, _>>());
    }
    json!({
        "inquiry": record,
        "state": i.state(tick),
        "quotes": i.quotes.len(),
        "slots_left": if i.is_rfq() { json!(i.slots_left()) } else { Value::Null },
        "comparison": rows,
    })
}
/// The buyer's own store and what is in it, as a program reads it.
pub(crate) fn dropshipping_json(s: &ShopState, actor: &str) -> Value {
    let a = s.accounts.get(actor).cloned().unwrap_or_default();
    let imports: Vec<Value> = s
        .imports
        .get(actor)
        .into_iter()
        .flatten()
        .filter_map(|id| s.products.get(id))
        .map(|p| {
            json!({
                "product": p.id,
                "title": p.title,
                "cost_cents": p.unit_price(1),
                "shipping_cents": DROPSHIP_SHIPPING_CENTS,
                "retail_cents": s.retail_cents(actor, p),
                "listed": a.store_products.get(&p.id),
            })
        })
        .collect();
    json!({
        "store": {"name": a.store_name, "platform": a.store_platform, "multiplier": a.store_multiplier},
        "imports": imports,
        "orders": s.dropship_orders(actor),
    })
}

/// A page of this module, or `None` for a path that is not its.
pub(crate) fn page(view: &WView, parts: &[&str]) -> Option<Result<HttpResponse>> {
    Some(match parts {
        ["seller", "orders", "new"] => view.draft_form(),
        ["buyer", "dropshipping", "order"] => view.dropship_form(),
        ["order", id, "again"] => view.again(id),
        _ => return None,
    })
}
/// A `GET` that answers with data (`/api/...`) or with a file of a request.
pub(crate) fn get(
    s: &ShopState,
    c: &ServiceContext,
    r: &HttpRequest,
    parts: &[&str],
) -> Option<Result<HttpResponse>> {
    let actor = c.actor.as_str();
    Some(match parts {
        ["api", "inquiries", id] => match s.inquiry_for(actor, id) {
            Some(i) => {
                let sort = web::query(r, "sort").unwrap_or_default();
                HttpResponse::json(200, &inquiry_json(s, actor, i, &sort, c.tick))
            }
            None => web::error(404, "unknown inquiry"),
        },
        ["api", "dropshipping"] => HttpResponse::json(200, &dropshipping_json(s, actor)),
        ["api", "seller", "quota"] => match s.store_of(actor) {
            Some(store) => {
                let (limit, used) = (store.quote_quota(), store.quotes_used(c.tick));
                HttpResponse::json(
                    200,
                    &json!({"month": civil(c.tick).month_key(), "limit": limit, "used": used,
                            "left": limit.saturating_sub(used)}),
                )
            }
            None => web::error(404, "this account runs no store"),
        },
        ["rfq", id, "file", n] => {
            let file = s
                .inquiry_for(actor, id)
                .and_then(|i| i.attachments.get(n.parse::<usize>().ok()?))
                .and_then(|a| Some((a, unbase64(&a.data)?)));
            match file {
                Some((a, bytes)) => Ok(HttpResponse {
                    status: 200,
                    headers: BTreeMap::from([
                        ("content-type".to_owned(), a.mime.clone()),
                        (
                            "content-disposition".to_owned(),
                            format!("attachment; filename=\"{}\"", a.name.replace('"', "")),
                        ),
                    ]),
                    body: bytes,
                }),
                None => web::error(404, "unknown file"),
            }
        }
        _ => return None,
    })
}

/// A price a form or a JSON body may leave out.
fn price(b: &Value, key: &str) -> std::result::Result<u64, String> {
    match web::text(b, key).trim() {
        "" => Ok(0),
        text => cents(text),
    }
}
/// A date a form or a JSON body may leave out: `2026-10-17` (through the end of that
/// day), `2026-10-17 14:00`, or a tick of the world clock as a number. 0 when left out.
fn day(b: &Value, key: &str) -> std::result::Result<u64, String> {
    if let Some(tick) = b.get(key).and_then(Value::as_u64) {
        return Ok(tick);
    }
    let text = web::text(b, key);
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    let at = web::civil::parse(text)
        .ok_or_else(|| format!("{text:?} is not a date: write it as 2026-10-17"))?;
    Ok(if text.len() <= 10 {
        at + DAY_US - MINUTE_US
    } else {
        at
    })
}
/// The files of a request: a browser's uploads, or a JSON body's `attachments`
/// (`name`, `mime`, `data` in base64).
fn files(r: &HttpRequest, b: &Value) -> std::result::Result<Vec<Attachment>, String> {
    let mut out = Vec::new();
    for u in web::uploads(r) {
        out.push(attachment(&u.filename, &u.content_type, &u.bytes)?);
    }
    for f in b
        .get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let bytes = unbase64(&web::text(f, "data")).ok_or("a file's data is base64")?;
        out.push(attachment(
            &web::text(f, "name"),
            &web::text(f, "mime"),
            &bytes,
        )?);
    }
    Ok(out)
}
fn to(path: impl Into<String>) -> (String, Params) {
    (path.into(), Params::new())
}
fn post_request(
    s: &mut ShopState,
    actor: &str,
    r: &HttpRequest,
    b: &Value,
    tick: u64,
    effects: &mut Vec<ServiceEffect>,
) -> std::result::Result<Inquiry, String> {
    let text = |k: &str| web::text(b, k);
    let ask = Ask {
        product: text("product"),
        sku: text("sku"),
        title: text("title"),
        category: text("category"),
        qty: web::number(b, "qty").unwrap_or(0),
        unit: text("unit"),
        target_cents: price(b, "target")?,
        destination: text("destination"),
        incoterm: text("incoterm"),
        text: text("text"),
        expires: day(b, "expires")?,
        attachments: files(r, b)?,
    };
    let i = s.send_inquiry(actor, ask, tick)?;
    // The timer closes the request on the day it stops taking quotes.
    if i.expires > tick {
        effects.push(ServiceEffect::Schedule {
            delay_us: i.expires - tick,
            token: format!("source:rfq-expire:{}", i.id),
            data: Value::Null,
        });
    }
    Ok(i)
}
fn post_quote(
    s: &mut ShopState,
    actor: &str,
    inquiry: &str,
    b: &Value,
    tick: u64,
) -> std::result::Result<Inquiry, String> {
    let number = |k: &str| web::number(b, k).unwrap_or(0);
    let bid = Bid {
        price_cents: cents(&web::text(b, "price"))?,
        moq: number("moq"),
        lead_days: number("lead_days"),
        incoterm: web::text(b, "incoterm"),
        shipping_cents: price(b, "shipping")?,
        deposit_percent: number("deposit_percent"),
        valid_until: day(b, "valid_until")?,
        sample_cents: price(b, "sample")?,
        text: web::text(b, "text"),
    };
    s.bid(actor, inquiry, bid, tick)
}
/// What a `POST` answers: the record, and the page a form goes on to with its parameters.
type Posted = std::result::Result<(Value, (String, Params)), String>;
/// A `POST` of this module: the record and the page a form goes on to.
pub(crate) fn post(
    s: &mut ShopState,
    c: &ServiceContext,
    r: &HttpRequest,
    parts: &[&str],
    b: &Value,
    effects: &mut Vec<ServiceEffect>,
) -> Option<Posted> {
    let actor = c.actor.as_str();
    let text = |k: &str| web::text(b, k);
    let number = |k: &str| web::number(b, k).unwrap_or(0);
    let tick = c.tick;
    let request = |i: Inquiry| {
        let next = to(format!("/rfq/{}", i.id));
        (json!(i), next)
    };
    let order = |o: Order| {
        let next = to(format!("/order/{}", o.id));
        (json!(o), next)
    };
    Some(match parts {
        ["api", "inquiries"] => post_request(s, actor, r, b, tick, effects).map(request),
        ["api", "inquiries", id, "quote"] => post_quote(s, actor, id, b, tick).map(request),
        ["api", "inquiries", id, "order"] => s
            .take_quote(
                actor,
                id,
                &text("supplier"),
                &text("kind"),
                number("qty"),
                tick,
            )
            .map(order),
        ["api", "inquiries", id, "close"] => s.close_request(actor, id, tick).map(request),
        ["api", "orders"] => {
            let ship_to = match (text("customer"), text("address")) {
                (name, address) if !name.trim().is_empty() && !address.trim().is_empty() => {
                    format!("{}, {}", name.trim(), address.trim())
                }
                (name, address) if name.trim().is_empty() && address.trim().is_empty() => {
                    text("ship_to")
                }
                _ => String::new(),
            };
            s.order_listing(
                actor,
                &text("product"),
                &text("sku"),
                number("qty"),
                &text("kind"),
                &ship_to,
                tick,
            )
            .map(order)
        }
        ["api", "orders", id, "reorder"] => s.reorder(actor, id, tick).map(order),
        ["api", "cart"] => {
            let (product, sku, qty) = (text("product"), text("sku"), number("qty"));
            s.set_cart_line(actor, &product, &sku, qty).map(|qty| {
                (
                    json!({"product": product, "sku": sku, "qty": qty}),
                    to("/cart"),
                )
            })
        }
        ["api", "checkout"] => s
            .checkout_cart(actor, tick)
            .map(|orders| (json!(orders), to("/order/list.htm"))),
        ["api", "products", id, "import"] => s.import(actor, id).map(|on| {
            (
                json!({"product": id, "imported": on}),
                to("/buyer/dropshipping/products"),
            )
        }),
        ["api", "dropshipping", "store"] => s
            .set_store(actor, &text("name"), &text("platform"), &text("multiplier"))
            .map(|a| (json!(a), to("/buyer/dropshipping/products"))),
        ["api", "dropshipping", "push"] => {
            let product = text("product");
            s.push(actor, &product, tick).map(|listed| {
                (
                    json!({"product": product, "listed": listed}),
                    to("/buyer/dropshipping/products"),
                )
            })
        }
        _ => return None,
    })
}
/// A timer of this module (`source:<what>:<id>`). Returns what to schedule next.
///
/// `source:rfq-expire:<id>`: the request stops taking quotes.
pub(crate) fn on_timer(s: &mut ShopState, token: &str, tick: u64) -> Vec<ServiceEffect> {
    let parts: Vec<&str> = token.splitn(3, ':').collect();
    if let ["source", "rfq-expire", id] = parts.as_slice() {
        if let Some(i) = s.inquiries.get_mut(*id) {
            if i.expired(tick) && i.closed == 0 && i.status != "Ordered" {
                i.closed = tick.max(1);
                i.status = "Closed".into();
            }
        }
    }
    Vec::new()
}
