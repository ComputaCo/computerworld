//! What happens to an order after it is paid: production, inspection, shipment, customs,
//! receipt, the guarantees, a dispute and the review. Everything moves on the world clock
//! by timers (`trade:<what>:<order>[:<mark>]`), and every step is a route a form posts to
//! and a JSON client calls.
//!
//! What a world may write into the state, and what the site then does with it:
//!
//! - **An inspection's result.** `orders.<id>.trade.inspection.result = "Failed"` (and
//!   `report`, the inspector's words) before the report is due: the report is issued as
//!   failed. Anything else passes. A world may also write `status` (`Passed`, `Failed`)
//!   and `reported` itself; the timer then leaves the report alone.
//! - **A shipment.** `trade.shipment.events` (a line of tracking), `delivered` (the
//!   tracking stops; the buyer can confirm receipt), `customs.status`: `Held` with a
//!   `hold_reason` stops the journey at whatever milestone is next, and it goes on within
//!   a day once the world writes `Cleared` or `Clearance in progress`, or the buyer sends
//!   the document asked for; `Duties due` asks the buyer to pay `duty_cents + tax_cents`;
//!   `Cleared` skips the clearance.
//! - **A ruling.** `orders.<id>.dispute.decision = {"refund_cents": n, "text": "..."}`
//!   while the case is escalated: the platform rules exactly that when the ruling falls
//!   due, instead of by its own rule.
//! - Any status of an order, a dispute or a freight order: the pages draw whatever
//!   consistent state they are given.
use super::*;
use crate::wholesale::{
    cents, Coupon, Dispute, Freight, OrderEvent, AWAITING_QUOTE, FREIGHT, FREIGHT_MINIMUM_CENTS,
    IN_DISPUTE,
};
use crate::wholesale_chat::ATTACHMENT_LIMIT;
use crate::Review;
use cw_service_common::civil::{HOUR_US, MINUTE_US};
use serde_json::json;

/// The stages a store reports production in, in order. The last makes a balance that is
/// due before shipment payable.
pub(crate) const PRODUCTION_STAGES: &[&str] = &[
    "Materials prepared",
    "In production",
    "Quality check",
    "Packed",
    "Ready to ship",
];
/// The inspection service: key, name, fee in cents, days from payment to the report.
pub(crate) const INSPECTIONS: &[(&str, &str, u64, u64)] = &[
    ("monitoring", "Production monitoring", 4_800, 2),
    ("standard", "Inspection: Standard", 11_800, 3),
    ("advanced", "Inspection: Advanced", 17_800, 3),
    ("premium", "Inspection: Premium", 18_800, 4),
    (
        "premium-loading",
        "Inspection: Premium with loading supervision",
        21_800,
        4,
    ),
];
const INSPECTOR: &str = "Northgate Inspection Services";
/// An inspection is ordered this long before the ship-by date, or not at all.
const INSPECTION_NOTICE: u64 = 7 * DAY_US;
pub(crate) const DISPUTE_KINDS: &[&str] = &[
    "Product quality",
    "Not received",
    "Late shipment",
    "Wrong or missing items",
    "Other",
];
/// Hours between a shipment's milestones, by method: to export clearance, departure,
/// arrival in the destination country, import customs, out for delivery, delivery. Each
/// row adds up to the method's days in `FREIGHT` (5, 9 and 32).
pub(crate) const LEGS: &[(&str, [u64; 6])] = &[
    ("Express", [12, 12, 48, 24, 16, 8]),
    ("Air freight", [24, 24, 96, 36, 24, 12]),
    ("Sea freight", [48, 48, 528, 72, 48, 24]),
];
/// Days past the method's transit time that delivery is still on time.
const DELIVERY_MARGIN: &[(&str, u64)] = &[("Express", 3), ("Air freight", 5), ("Sea freight", 10)];
/// Import duty by the category of the goods, in hundredths of a percent of their value;
/// every other category pays `DUTY_DEFAULT_BPS`. On top comes a processing tax.
const DUTY_BPS: &[(&str, u64)] = &[
    ("apparel", 1200),
    ("sportswear", 1200),
    ("shoes", 1000),
    ("luggage", 800),
    ("jewelry", 600),
    ("furniture", 0),
    ("toys", 0),
    ("consumer-electronics", 0),
    ("lighting", 390),
    ("tools", 350),
    ("electrical", 270),
    ("components", 250),
    ("machinery", 250),
    ("power-transmission", 250),
    ("vehicle-parts", 250),
];
const DUTY_DEFAULT_BPS: u64 = 300;
const TAX_BPS: u64 = 35;
const RECEIPT_COURIER: u64 = 15 * DAY_US;
const RECEIPT_FREIGHT: u64 = 60 * DAY_US;
const POSTPONE: u64 = 15 * DAY_US;
const NO_REASON_WINDOW: u64 = 2 * HOUR_US;
const CLAIM_WINDOW: u64 = 30 * DAY_US;
const COMPENSATION_CAP: u64 = 10_000;
const COUPON_LIFE: u64 = 90 * DAY_US;
const DISPUTE_WINDOW: u64 = 30 * DAY_US;
const ESCALATE_AFTER: u64 = 3 * DAY_US;
const EVIDENCE_WINDOW: u64 = 3 * DAY_US;
const RETURN_WINDOW: u64 = 15 * DAY_US;
const QUICK_REFUND_LIMIT: u64 = 500_000;
pub(crate) const REVIEW_WINDOW: u64 = 90 * DAY_US;

/// The day of the week a tick falls on; 0 is Sunday. The clock starts on a Thursday.
fn weekday(tick: u64) -> u64 {
    (4 + (tick / MINUTE_US + 9 * 60) / 1440) % 7
}
/// The same time of day `n` business days later.
pub(crate) fn business_days(tick: u64, n: u64) -> u64 {
    let (mut t, mut left) = (tick, n);
    while left > 0 {
        t += DAY_US;
        if !matches!(weekday(t), 0 | 6) {
            left -= 1;
        }
    }
    t
}
fn later(effects: &mut Vec<ServiceEffect>, delay_us: u64, token: String) {
    effects.push(ServiceEffect::Schedule {
        delay_us: delay_us.max(1),
        token,
        data: Value::Null,
    });
}
fn yes(text: &str) -> bool {
    matches!(
        text.trim().to_ascii_lowercase().as_str(),
        "yes" | "true" | "on" | "1"
    )
}
fn order_is(o: &Order) -> String {
    format!("the order is {}", o.status.to_ascii_lowercase())
}
/// One of `FREIGHT`'s services, by any of the names people give it.
pub(crate) fn method_named(text: &str) -> Option<&'static str> {
    Some(match text.trim().to_ascii_lowercase().as_str() {
        "express" | "courier" => "Express",
        "air" | "air freight" => "Air freight",
        "sea" | "sea freight" | "ocean" => "Sea freight",
        _ => return None,
    })
}
/// A service's days in transit and its forwarder; Express for a name that is none.
pub(crate) fn service(method: &str) -> (&'static str, u64, u64, &'static str) {
    *FREIGHT
        .iter()
        .find(|(name, ..)| *name == method)
        .unwrap_or(&FREIGHT[0])
}
fn legs(method: &str) -> [u64; 6] {
    LEGS.iter()
        .find(|(name, _)| *name == method)
        .map_or(LEGS[0].1, |(_, legs)| *legs)
}
/// What a forwarder asks for a weight on a service.
pub(crate) fn freight_price(method: &str, weight_kg: u64) -> u64 {
    (service(method).1 * weight_kg).max(FREIGHT_MINIMUM_CENTS)
}
/// Whether the supplier pays the main freight, and the import duties, on a trade term.
/// An order placed straight from a listing names no term and is delivered duty paid.
pub(crate) fn supplier_ships(incoterm: &str) -> bool {
    INCOTERMS
        .iter()
        .find(|(t, ..)| *t == incoterm)
        .is_none_or(|t| t.2)
}
fn supplier_clears(incoterm: &str) -> bool {
    INCOTERMS
        .iter()
        .find(|(t, ..)| *t == incoterm)
        .is_none_or(|t| t.3)
}

// ---- files -----------------------------------------------------------------------
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
fn encode(bytes: &[u8]) -> String {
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
pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
    {
        let v = B64.iter().position(|b| *b == c)? as u32;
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
fn attachment(name: &str, mime: &str, bytes: &[u8]) -> std::result::Result<Attachment, String> {
    if bytes.len() > ATTACHMENT_LIMIT {
        return Err(format!(
            "the file is larger than {} KB",
            ATTACHMENT_LIMIT / 1024
        ));
    }
    let mut print = 0xcbf2_9ce4_8422_2325u64;
    for b in bytes {
        print = (print ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    let name = match name.trim() {
        "" => "file",
        name => name,
    };
    Ok(Attachment {
        name: name.to_owned(),
        mime: if mime.trim().is_empty() {
            "application/octet-stream".to_owned()
        } else {
            mime.trim().to_owned()
        },
        size: bytes.len() as u64,
        print: format!("{print:016x}"),
        data: encode(bytes),
    })
}
/// The file sent with a request: a browser's upload (`multipart/form-data`, the first
/// file), or in a JSON body `"file": {"name", "mime", "data"}` with the bytes in base64.
pub(crate) fn attachment_of(
    r: &HttpRequest,
    b: &Value,
) -> std::result::Result<Option<Attachment>, String> {
    if let Some(u) = web::uploads(r).into_iter().next() {
        return attachment(&u.filename, &u.content_type, &u.bytes).map(Some);
    }
    let f = &b["file"];
    let data = web::text(f, "data");
    if data.is_empty() {
        return Ok(None);
    }
    let bytes = decode(&data).ok_or("the file's data is not base64")?;
    attachment(&web::text(f, "name"), &web::text(f, "mime"), &bytes).map(Some)
}
fn file_response(a: &Attachment) -> Result<HttpResponse> {
    Ok(HttpResponse {
        status: 200,
        headers: std::collections::BTreeMap::from([
            ("content-type".to_owned(), a.mime.clone()),
            (
                "content-disposition".to_owned(),
                format!("attachment; filename=\"{}\"", a.name.replace('"', "")),
            ),
        ]),
        body: decode(&a.data).unwrap_or_default(),
    })
}

impl Order {
    /// When the order was completed, as far as its record says; 0 when it does not.
    pub(crate) fn completed_at(&self) -> u64 {
        self.trade.received.max(self.trade.payout.tick)
    }
    /// The goods' value at customs: what they cost, less the coupon.
    fn customs_value(&self) -> u64 {
        self.total_cents.saturating_sub(self.discount_cents)
    }
}

impl ShopState {
    // ---- who and where ---------------------------------------------------------------
    pub(crate) fn origin_of(&self, o: &Order) -> String {
        match self.suppliers.get(&o.supplier) {
            Some(s) if !s.location.is_empty() => s.location.clone(),
            _ => "Origin".to_owned(),
        }
    }
    pub(crate) fn destination_of(&self, o: &Order) -> String {
        if !o.trade.destination.is_empty() {
            return o.trade.destination.clone();
        }
        if !o.ship_to.is_empty() {
            return o.ship_to.clone();
        }
        match self.accounts.get(&o.buyer) {
            Some(a) if !a.postcode.is_empty() && !a.country.is_empty() => {
                format!("{}, {}", a.postcode, a.country)
            }
            Some(a) if !a.country.is_empty() => a.country.clone(),
            _ => "Destination".to_owned(),
        }
    }
    /// Whether a balance that is due before shipment is still owed.
    pub(crate) fn balance_before_shipment(&self, o: &Order) -> bool {
        self.balance_open(o) && o.trade.balance_due != AFTER_DELIVERY
    }
    /// Whether every payment for the goods came by card or wallet.
    fn paid_online(&self, order: &str) -> bool {
        let mut paid = self
            .payments
            .values()
            .filter(|p| p.order == order && p.settled() && p.for_goods())
            .peekable();
        paid.peek().is_some() && paid.all(|p| p.method == "card" || p.method == "paypal")
    }
    /// The buyer's paid freight order for an order, waiting for the goods.
    pub(crate) fn forwarder_for(&self, order: &str) -> Option<&Freight> {
        self.freight
            .values()
            .find(|f| f.order == order && f.status == TO_SHIP && f.paid > 0)
    }
    /// The freight order booked for an order that is not over.
    pub(crate) fn freight_booked(&self, order: &str) -> Option<&Freight> {
        self.freight
            .values()
            .find(|f| f.order == order && f.status != CLOSED)
    }
    /// The duty and the tax on an order's goods.
    pub(crate) fn duties(&self, o: &Order) -> (u64, u64) {
        let category = o
            .items
            .first()
            .and_then(|i| self.products.get(&i.product))
            .map_or("", |p| p.category.as_str());
        let bps = DUTY_BPS
            .iter()
            .find(|(c, _)| *c == category)
            .map_or(DUTY_DEFAULT_BPS, |(_, bps)| *bps);
        let value = o.customs_value();
        (
            (value * bps + 5_000) / 10_000,
            (value * TAX_BPS + 5_000) / 10_000,
        )
    }

    // ---- the steps of an order -------------------------------------------------------
    /// One step of an order after it is paid, by whoever may take it. Each is refused
    /// out of its turn.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fulfil(
        &mut self,
        actor: &str,
        id: &str,
        step: &str,
        b: &Value,
        file: Option<Attachment>,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Order, String> {
        let o = self.orders.get(id).ok_or("unknown order")?.clone();
        let buyer = o.buyer == actor;
        let store = self.runs(actor, &o.supplier);
        if !buyer && !store {
            return Err("unknown order".into());
        }
        let text = |k: &str| web::text(b, k).trim().to_owned();
        match step {
            "production" if store => {
                self.production(actor, &o, &text("stage"), &text("note"), file, tick)?;
            }
            "inspect" if buyer => self.order_inspection(actor, &o, &text("kind"), tick)?,
            "inspect-cancel" if buyer => self.cancel_inspection(actor, &o, tick)?,
            "ship" if store => self.ship(
                actor,
                &o,
                &text("tracking"),
                &text("carrier"),
                &text("method"),
                tick,
                effects,
            )?,
            "receive" if buyer => {
                if o.status != TO_RECEIVE {
                    return Err(order_is(&o));
                }
                if o.trade.received > 0 {
                    return Err("receipt was already confirmed".into());
                }
                let customs = o
                    .trade
                    .shipment
                    .as_ref()
                    .map(|sh| sh.customs.status.as_str());
                if matches!(customs, Some("Duties due" | "Held")) {
                    return Err("the shipment is waiting at customs".into());
                }
                self.receipt(id, actor, tick, effects);
            }
            "postpone" => {
                self.postpone(actor, &o, if buyer { "buyer" } else { "supplier" }, tick)?
            }
            "cancel" if buyer => self.cancel(actor, &o, tick, effects)?,
            "compensation" if buyer => self.compensate(actor, &o, tick)?,
            "customs-document" if buyer => {
                self.customs_document(actor, &o, &text("note"), file, tick)?;
            }
            "dispute" if buyer => self.open_dispute(actor, &o, b, file, tick, effects)?,
            "withdraw" if buyer => {
                let d = self.case(&o)?;
                if d.status == "Awaiting return" && !d.return_tracking.is_empty() {
                    return Err("the goods are on their way back".into());
                }
                self.close_case(id, "Withdrawn", 0, tick);
                if let Some(live) = self.orders.get_mut(id) {
                    live.note(tick, actor, "Dispute withdrawn");
                }
            }
            "refund" if store => {
                let d = self.case(&o)?;
                if d.status == "Awaiting return" {
                    return Err("the refund is paid when the goods are sent back".into());
                }
                let (amount, all) = self.asked(&o, d);
                let back = d.return_goods;
                if let Some(live) = self.orders.get_mut(id) {
                    live.note(tick, actor, "The supplier accepted the refund request");
                }
                self.conclude(
                    id,
                    amount,
                    all,
                    back,
                    "Accepted by the supplier",
                    tick,
                    effects,
                );
            }
            "propose" if store => self.propose(actor, &o, b, tick, effects)?,
            "reject" if store => self.reject(actor, &o, &text("note"), file, tick, effects)?,
            "accept" if buyer => self.accept(actor, &o, &text("proposal"), tick, effects)?,
            "escalate" => {
                let d = self.case(&o)?;
                if !d.status.is_empty() && d.status != "Negotiating" {
                    return Err(format!("the case is {}", d.status.to_ascii_lowercase()));
                }
                let answered = d.answered();
                if tick < d.tick + ESCALATE_AFTER && !(buyer && answered) {
                    return Err(
                        "a case is escalated 3 days after the request, or by the buyer \
                                once the supplier has answered"
                            .into(),
                    );
                }
                self.escalate(id, actor, tick, effects);
            }
            "evidence" => {
                let side = if buyer { "buyer" } else { "supplier" };
                self.add_evidence(actor, &o, side, &text("note"), file, tick)?;
            }
            "return" if buyer => self.send_back(actor, &o, &text("tracking"), tick, effects)?,
            _ => return Err("unknown order".into()),
        }
        Ok(self.orders[id].clone())
    }

    // ---- production ------------------------------------------------------------------
    fn production(
        &mut self,
        actor: &str,
        o: &Order,
        stage: &str,
        note: &str,
        file: Option<Attachment>,
        tick: u64,
    ) -> std::result::Result<(), String> {
        if o.status != TO_SHIP {
            return Err(order_is(o));
        }
        let at = PRODUCTION_STAGES
            .iter()
            .position(|s| s.eq_ignore_ascii_case(stage))
            .ok_or_else(|| format!("the stage is one of {}", PRODUCTION_STAGES.join(", ")))?;
        let last = o
            .trade
            .production
            .last()
            .and_then(|u| PRODUCTION_STAGES.iter().position(|s| *s == u.stage));
        if last.is_some_and(|last| at < last) {
            return Err("production does not go back a stage".into());
        }
        let ready = at + 1 == PRODUCTION_STAGES.len();
        let balance = (ready && o.trade.ready == 0 && self.balance_before_shipment(o))
            .then(|| o.balance_cents());
        let live = self.orders.get_mut(&o.id).ok_or("unknown order")?;
        live.trade.production.push(Update {
            tick,
            by: actor.to_owned(),
            stage: PRODUCTION_STAGES[at].to_owned(),
            note: note.to_owned(),
            attachment: file,
        });
        if ready && live.trade.ready == 0 {
            live.trade.ready = tick.max(1);
        }
        live.note(
            tick,
            actor,
            match balance {
                Some(cents) => format!(
                    "Production update: {}; the balance of {} is due before shipment",
                    PRODUCTION_STAGES[at],
                    money(cents)
                ),
                None => format!("Production update: {}", PRODUCTION_STAGES[at]),
            },
        );
        Ok(())
    }

    // ---- inspection ------------------------------------------------------------------
    fn order_inspection(
        &mut self,
        actor: &str,
        o: &Order,
        kind: &str,
        tick: u64,
    ) -> std::result::Result<(), String> {
        if o.status != TO_SHIP {
            return Err(order_is(o));
        }
        if let Some(i) = &o.trade.inspection {
            if i.status == "Requested" || i.status == "Scheduled" {
                return Err("an inspection is already ordered for this order".into());
            }
        }
        let wanted = if kind.is_empty() { "standard" } else { kind };
        let (_, name, fee, _) = INSPECTIONS
            .iter()
            .find(|(key, name, ..)| *key == wanted || name.eq_ignore_ascii_case(wanted))
            .ok_or_else(|| {
                format!(
                    "the inspection is one of {}",
                    INSPECTIONS
                        .iter()
                        .map(|(key, ..)| *key)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
        if o.trade.ship_by > 0 && tick + INSPECTION_NOTICE > o.trade.ship_by {
            return Err("an inspection is ordered at least 7 days before the ship-by date".into());
        }
        let live = self.orders.get_mut(&o.id).ok_or("unknown order")?;
        live.trade.inspection = Some(Inspection {
            kind: (*name).to_owned(),
            fee_cents: *fee,
            status: "Requested".into(),
            requested: tick.max(1),
            ..Inspection::default()
        });
        live.note(
            tick,
            actor,
            format!("Inspection ordered: {name}, {}; to be paid", money(*fee)),
        );
        Ok(())
    }
    fn cancel_inspection(
        &mut self,
        actor: &str,
        o: &Order,
        tick: u64,
    ) -> std::result::Result<(), String> {
        if o.trade.inspection.as_ref().map(|i| i.status.as_str()) != Some("Requested") {
            return Err("no unpaid inspection is ordered for this order".into());
        }
        if self
            .payments
            .values()
            .any(|p| p.order == o.id && p.purpose == "inspection" && p.open())
        {
            return Err("a payment for the inspection is under way".into());
        }
        let live = self.orders.get_mut(&o.id).ok_or("unknown order")?;
        live.trade.inspection = None;
        live.note(tick, actor, "Inspection order withdrawn");
        Ok(())
    }
    fn report_inspection(&mut self, order: &str, tick: u64) {
        let Some(o) = self.orders.get_mut(order) else {
            return;
        };
        let units: u64 = o.items.iter().map(|i| i.qty).sum();
        let Some(i) = o
            .trade
            .inspection
            .as_mut()
            .filter(|i| i.status == "Scheduled")
        else {
            return;
        };
        let failed = i.result == "Failed";
        i.status = if failed { "Failed" } else { "Passed" }.into();
        i.reported = tick.max(1);
        if i.report.is_empty() {
            i.report = if failed {
                format!(
                    "A sample of the {units} units was checked against the order's requirements: \
                     defects beyond the acceptable limit."
                )
            } else {
                format!(
                    "A sample of the {units} units was checked against the order's requirements: \
                     no major defects."
                )
            };
        }
        let line = format!("Inspection report issued: {}", i.status);
        o.note(tick, INSPECTOR, line);
    }

    // ---- shipment --------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ship(
        &mut self,
        actor: &str,
        o: &Order,
        tracking: &str,
        carrier: &str,
        method: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<(), String> {
        if o.status != TO_SHIP {
            return Err(order_is(o));
        }
        if self.balance_before_shipment(o) {
            return Err("the balance is paid before the order ships".into());
        }
        if o.trade.inspection.as_ref().map(|i| i.status.as_str()) == Some("Scheduled") {
            return Err("the inspection report is not issued yet".into());
        }
        let (carrier, method, tracking, freight) = if supplier_ships(&o.trade.incoterm) {
            if tracking.is_empty() {
                return Err("a tracking number is required".into());
            }
            let named = if method.is_empty() {
                o.trade.ship_method.as_str()
            } else {
                method
            };
            let method = match named {
                "" => "Express",
                named => {
                    method_named(named).ok_or("shipping is Express, Air freight or Sea freight")?
                }
            };
            let carrier = if carrier.is_empty() {
                service(method).3
            } else {
                carrier
            };
            (
                carrier.to_owned(),
                method.to_owned(),
                tracking.to_owned(),
                String::new(),
            )
        } else {
            // The buyer arranged the main freight: the goods go to their forwarder.
            let f = self.forwarder_for(&o.id).ok_or(
                "the buyer arranges the freight on this trade term and has not booked and paid \
                 a forwarder yet",
            )?;
            let waybill = if tracking.is_empty() {
                format!("WB-{}-{}", f.id.to_ascii_uppercase(), o.id)
            } else {
                tracking.to_owned()
            };
            (
                f.forwarder.clone(),
                f.service.clone(),
                waybill,
                f.id.clone(),
            )
        };
        let (_, _, days, _) = service(&method);
        let margin = DELIVERY_MARGIN
            .iter()
            .find(|(name, _)| *name == method)
            .map_or(3, |(_, days)| *days);
        let origin = self.origin_of(o);
        let shipped = tick.max(1);
        let auto = shipped
            + if method == "Express" {
                RECEIPT_COURIER
            } else {
                RECEIPT_FREIGHT
            };
        let deliver_by = shipped + (days + margin) * DAY_US;
        let live = self.orders.get_mut(&o.id).ok_or("unknown order")?;
        live.status = TO_RECEIVE.into();
        live.tracking.clone_from(&tracking);
        live.trade.shipment = Some(Shipment {
            carrier: carrier.clone(),
            tracking: tracking.clone(),
            method: method.clone(),
            shipped,
            eta: shipped + days * DAY_US,
            events: vec![TrackEvent {
                tick,
                place: origin,
                what: format!("Picked up by {carrier}"),
            }],
            customs: Customs {
                payer: if supplier_clears(&o.trade.incoterm) {
                    "supplier"
                } else {
                    "buyer"
                }
                .into(),
                ..Customs::default()
            },
            freight: freight.clone(),
            stage: 1,
            ..Shipment::default()
        });
        live.trade.deliver_by = deliver_by;
        live.trade.auto_confirm = auto;
        // An inspection nobody paid for is not coming any more.
        if live.trade.inspection.as_ref().map(|i| i.status.as_str()) == Some("Requested") {
            live.trade.inspection = None;
        }
        live.note(
            tick,
            actor,
            format!(
                "Shipped by {carrier} ({method}), tracking {tracking}; delivery guaranteed by {}",
                date(deliver_by)
            ),
        );
        if let Some(f) = self.freight.get_mut(&freight) {
            f.status = TO_RECEIVE.into();
            f.stage = 1;
            f.events.push(OrderEvent {
                tick,
                by: actor.to_owned(),
                what: "Goods handed over by the supplier".into(),
            });
        }
        later(
            effects,
            legs(&method)[0] * HOUR_US,
            format!("trade:track:{}:1", o.id),
        );
        later(effects, auto - shipped, format!("trade:confirm:{}", o.id));
        Ok(())
    }
    /// The next milestone of a shipment's journey.
    fn track(&mut self, order: &str, stage: u64, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let Some(o) = self.orders.get(order).cloned() else {
            return;
        };
        let Some(mut sh) = o.trade.shipment.clone() else {
            return;
        };
        if sh.stage != stage || sh.delivered > 0 || o.status == CLOSED || !(1..=6).contains(&stage)
        {
            return;
        }
        let token = |stage: u64| format!("trade:track:{order}:{stage}");
        let origin = self.origin_of(&o);
        let destination = self.destination_of(&o);
        let mut notes: Vec<String> = Vec::new();
        let mut events: Vec<TrackEvent> = Vec::new();
        let mut say = |place: &str, what: String| {
            events.push(TrackEvent {
                tick,
                place: place.to_owned(),
                what,
            });
        };
        // A hold stops the journey wherever it is; the site looks again each day.
        let mut waits = sh.customs.status == "Held";
        if waits {
            let line = format!("Held at customs: {}", sh.customs.hold_reason);
            if sh.events.last().map(|e| e.what.as_str()) != Some(line.as_str()) {
                say(&destination, line.clone());
                notes.push(line);
            }
        } else {
            match stage {
                1 => say(&origin, "Export clearance completed".into()),
                2 => say(&origin, "Departed the origin country".into()),
                3 => {
                    say(&destination, "Arrived in the destination country".into());
                    if sh.customs.status.is_empty() {
                        sh.customs.status = "Clearance in progress".into();
                    }
                    if sh.customs.entry.is_empty() {
                        sh.customs.entry = format!("CE-{order}");
                    }
                }
                4 => {
                    if sh.customs.status == "Cleared" || sh.customs.cleared > 0 {
                        sh.customs.status = "Cleared".into();
                        if sh.customs.cleared == 0 {
                            sh.customs.cleared = tick.max(1);
                            say(&destination, "Import customs cleared".into());
                        }
                    } else if sh.customs.status == "Duties due" {
                        waits = true;
                    } else {
                        let (duty, tax) = self.duties(&o);
                        sh.customs.duty_cents = duty;
                        sh.customs.tax_cents = tax;
                        if sh.customs.payer != "buyer" {
                            sh.customs.status = "Cleared".into();
                            sh.customs.cleared = tick.max(1);
                            say(
                                &destination,
                                "Import customs cleared; duties and taxes paid by the supplier"
                                    .into(),
                            );
                        } else if duty + tax == 0 {
                            sh.customs.status = "Cleared".into();
                            sh.customs.cleared = tick.max(1);
                            say(
                                &destination,
                                "Import customs cleared; no duties or taxes due".into(),
                            );
                        } else {
                            sh.customs.status = "Duties due".into();
                            let line = format!(
                                "Import duties and taxes of {} are due from the buyer",
                                money(duty + tax)
                            );
                            say(&destination, line.clone());
                            notes.push(line);
                            waits = true;
                        }
                    }
                }
                5 => say(&destination, "Out for delivery".into()),
                _ => {
                    say(&destination, "Delivered".into());
                    sh.delivered = tick.max(1);
                    notes.push("Delivered".into());
                }
            }
        }
        if waits {
            later(effects, DAY_US, token(stage));
        } else {
            sh.stage = stage + 1;
            if stage < 6 {
                later(
                    effects,
                    legs(&sh.method)[stage as usize] * HOUR_US,
                    token(stage + 1),
                );
            }
        }
        let carrier = sh.carrier.clone();
        if let Some(f) = self.freight.get_mut(&sh.freight) {
            f.stage = sh.stage;
            f.delivered = sh.delivered;
            f.events.extend(events.iter().map(|e| OrderEvent {
                tick,
                by: carrier.clone(),
                what: e.what.clone(),
            }));
        }
        sh.events.extend(events);
        if let Some(live) = self.orders.get_mut(order) {
            live.trade.shipment = Some(sh);
            for line in notes {
                live.note(tick, &carrier, line);
            }
        }
    }
    fn customs_document(
        &mut self,
        actor: &str,
        o: &Order,
        note: &str,
        file: Option<Attachment>,
        tick: u64,
    ) -> std::result::Result<(), String> {
        let held = o
            .trade
            .shipment
            .as_ref()
            .is_some_and(|sh| sh.customs.status == "Held");
        if !held {
            return Err("this shipment is not held at customs".into());
        }
        if note.is_empty() && file.is_none() {
            return Err("send the document customs asked for, or say where it is".into());
        }
        let destination = self.destination_of(o);
        let live = self.orders.get_mut(&o.id).ok_or("unknown order")?;
        if let Some(sh) = live.trade.shipment.as_mut() {
            sh.customs.document = file;
            sh.customs.document_note = note.to_owned();
            sh.customs.hold_reason.clear();
            sh.customs.status = if sh.customs.cleared > 0 {
                "Cleared"
            } else if sh.stage > 3 {
                "Clearance in progress"
            } else {
                ""
            }
            .into();
            sh.events.push(TrackEvent {
                tick,
                place: destination,
                what: "Document received by customs; the hold is lifted".into(),
            });
        }
        live.note(tick, actor, "Document sent to customs; the hold is lifted");
        Ok(())
    }

    // ---- receipt ---------------------------------------------------------------------
    /// The buyer has the goods: by their word, or by the site's once the time ran out.
    fn receipt(&mut self, order: &str, by: &str, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let Some(o) = self.orders.get(order).cloned() else {
            return;
        };
        let owed = self.balance_open(&o).then(|| o.balance_cents());
        let auto = by == "platform";
        let Some(live) = self.orders.get_mut(order) else {
            return;
        };
        live.trade.received = tick.max(1);
        let said = if auto {
            "Receipt confirmed automatically"
        } else {
            "Receipt confirmed"
        };
        if let Some(f) = live
            .trade
            .shipment
            .as_ref()
            .and_then(|sh| self.freight.get_mut(&sh.freight))
        {
            f.status = COMPLETED.into();
            f.events.push(OrderEvent {
                tick,
                by: by.to_owned(),
                what: "Received".into(),
            });
        }
        match owed {
            Some(cents) => {
                let days = live.trade.balance_days.max(1);
                let due = tick + days * DAY_US;
                live.note(
                    tick,
                    by,
                    format!(
                        "{said}; the balance of {} is due by {}",
                        money(cents),
                        date(due)
                    ),
                );
                later(effects, days * DAY_US, format!("trade:balance:{order}"));
            }
            None => {
                live.note(tick, by, said);
                self.complete(order, tick, effects);
            }
        }
    }
    fn auto_confirm(&mut self, order: &str, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let Some(o) = self.orders.get(order).cloned() else {
            return;
        };
        let token = format!("trade:confirm:{order}");
        if o.status == IN_DISPUTE {
            later(effects, DAY_US, token);
            return;
        }
        let Some(sh) = o.trade.shipment.as_ref() else {
            return;
        };
        if o.status != TO_RECEIVE || o.trade.received > 0 {
            return;
        }
        if tick < o.trade.auto_confirm {
            later(effects, o.trade.auto_confirm - tick, token);
            return;
        }
        // A courier shipment that has not arrived in 15 days waits as freight does.
        let freight_time = sh.shipped + RECEIPT_FREIGHT + POSTPONE * o.trade.extended.len() as u64;
        if sh.delivered == 0 && o.trade.auto_confirm < freight_time {
            if let Some(live) = self.orders.get_mut(order) {
                live.trade.auto_confirm = freight_time;
            }
            later(effects, freight_time - tick, token);
            return;
        }
        if matches!(sh.customs.status.as_str(), "Duties due" | "Held") {
            later(effects, DAY_US, token);
            return;
        }
        self.receipt(order, "platform", tick, effects);
    }
    fn postpone(
        &mut self,
        actor: &str,
        o: &Order,
        side: &str,
        tick: u64,
    ) -> std::result::Result<(), String> {
        if o.status != TO_RECEIVE || o.trade.received > 0 || o.trade.auto_confirm == 0 {
            return Err("there is no confirmation of receipt to postpone".into());
        }
        if o.trade.extended.iter().any(|s| s == side) {
            return Err("the confirmation of receipt was already postponed once".into());
        }
        let live = self.orders.get_mut(&o.id).ok_or("unknown order")?;
        live.trade.extended.push(side.to_owned());
        live.trade.auto_confirm += POSTPONE;
        let line = format!(
            "Confirmation of receipt postponed by 15 days, to {}",
            date(live.trade.auto_confirm)
        );
        live.note(tick, actor, line);
        Ok(())
    }

    // ---- the guarantees --------------------------------------------------------------
    /// Why the buyer may cancel a paid order that has not shipped, if they may:
    /// `no-reason` (within 2 hours of payment) or `late-shipment`.
    pub(crate) fn cancellable(&self, o: &Order, tick: u64) -> Option<&'static str> {
        if o.status != TO_SHIP {
            return None;
        }
        let waiting_for_buyer = self.balance_before_shipment(o) && o.trade.ready > 0;
        if o.trade.ship_by > 0 && tick > o.trade.ship_by && !waiting_for_buyer {
            Some("late-shipment")
        } else if o.paid > 0 && tick <= o.paid + NO_REASON_WINDOW {
            Some("no-reason")
        } else {
            None
        }
    }
    fn cancel(
        &mut self,
        actor: &str,
        o: &Order,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<(), String> {
        if o.status != TO_SHIP {
            return Err(order_is(o));
        }
        let why = self.cancellable(o, tick).ok_or(
            "an order is cancelled within 2 hours of payment, or once its ship-by date has \
             passed",
        )?;
        let amount = self.refundable(&o.id);
        // Not shipping in time is the supplier's doing: the method's fee goes back too.
        let sent = self.refund_order_as(
            &o.id,
            amount,
            "order cancelled",
            why == "late-shipment",
            tick,
            effects,
        );
        self.close_refunded(&o.id, tick, effects);
        for item in &o.items {
            if let Some(p) = self.products.get_mut(&item.product) {
                p.stock += item.qty;
                p.sold = p.sold.saturating_sub(item.qty);
            }
        }
        let live = self.orders.get_mut(&o.id).ok_or("unknown order")?;
        if why == "late-shipment" {
            let days_late = (tick - o.trade.ship_by).div_ceil(DAY_US);
            live.trade.claim = Some(Claim {
                kind: why.into(),
                days_late,
                amount_cents: sent,
                tick,
                status: "Refunded".into(),
                ..Claim::default()
            });
            live.note(
                tick,
                actor,
                format!(
                    "Cancelled: not shipped by {}; {} refunded and the order is closed",
                    date(o.trade.ship_by),
                    money(sent)
                ),
            );
        } else {
            live.note(
                tick,
                actor,
                format!(
                    "Cancelled within 2 hours of payment; {} refunded and the order is closed",
                    money(sent)
                ),
            );
        }
        Ok(())
    }
    /// Closes an order whose money all went back: nothing more is payable on it.
    fn close_refunded(&mut self, order: &str, tick: u64, effects: &mut Vec<ServiceEffect>) {
        for p in self.payments.values_mut() {
            if p.order == order && p.status == "awaiting" && p.received_cents == 0 {
                p.status = "cancelled".into();
            }
        }
        // A forwarder booked for goods that will not be handed over is let go: a booking
        // not yet paid is cancelled, a paid one is refunded the way it was paid.
        let booked: Vec<String> = self
            .freight
            .values()
            .filter(|f| {
                f.order == order && matches!(f.status.as_str(), AWAITING_QUOTE | UNPAID | TO_SHIP)
            })
            .map(|f| f.id.clone())
            .collect();
        for id in booked {
            let paid: Vec<(String, u64)> = self
                .payments
                .values()
                .filter(|p| p.freight == id && p.settled())
                .map(|p| {
                    (
                        p.id.clone(),
                        p.amount_cents.saturating_sub(p.refunded_cents),
                    )
                })
                .collect();
            let mut back = 0;
            for (payment, amount) in paid {
                if amount > 0 {
                    self.refund_payment(&payment, amount, 0, "order closed", tick, effects);
                    back += amount;
                }
            }
            if let Some(f) = self.freight.get_mut(&id) {
                f.status = CLOSED.into();
                f.events.push(OrderEvent {
                    tick,
                    by: "platform".into(),
                    what: if back > 0 {
                        format!(
                            "Cancelled: order {order} was closed before the goods were handed \
                             over; {} refunded",
                            money(back)
                        )
                    } else {
                        format!("Cancelled: order {order} was closed")
                    },
                });
            }
        }
        if let Some(o) = self.orders.get_mut(order) {
            o.status = CLOSED.into();
            o.refunded = tick.max(1);
            if o.trade.inspection.as_ref().map(|i| i.status.as_str()) == Some("Requested") {
                o.trade.inspection = None;
            }
        }
    }
    /// Whether the buyer may apply for compensation for a late delivery now.
    pub(crate) fn compensable(&self, o: &Order, tick: u64) -> std::result::Result<u64, String> {
        let t = &o.trade;
        let sh = t
            .shipment
            .as_ref()
            .filter(|_| t.deliver_by > 0)
            .ok_or("this order has no delivery guarantee")?;
        if !matches!(o.status.as_str(), TO_RECEIVE | COMPLETED | IN_DISPUTE) {
            return Err(order_is(o));
        }
        if t.claim.is_some() {
            return Err("compensation was already claimed for this order".into());
        }
        let end = if sh.delivered > 0 { sh.delivered } else { tick };
        if end <= t.deliver_by {
            return Err("the order is not late".into());
        }
        if tick > t.deliver_by + CLAIM_WINDOW {
            return Err("compensation is claimed within 30 days of the promised date".into());
        }
        Ok((end - t.deliver_by).div_ceil(DAY_US))
    }
    fn compensate(&mut self, actor: &str, o: &Order, tick: u64) -> std::result::Result<(), String> {
        let days_late = self.compensable(o, tick)?;
        let amount = (o.grand_cents() / 10).min(COMPENSATION_CAP);
        let coupon = format!("otd-{}", o.id);
        self.coupons.insert(
            coupon.clone(),
            Coupon {
                id: coupon.clone(),
                title: format!("On-time delivery compensation, order {}", o.id),
                off_cents: amount,
                expires: tick + COUPON_LIFE,
                collected: vec![o.buyer.clone()],
                ..Coupon::default()
            },
        );
        let live = self.orders.get_mut(&o.id).ok_or("unknown order")?;
        live.trade.claim = Some(Claim {
            kind: "late-delivery".into(),
            days_late,
            amount_cents: amount,
            tick,
            status: "Coupon issued".into(),
            coupon,
        });
        live.note(
            tick,
            actor,
            format!(
                "Compensation for late delivery: a coupon of {}, valid until {}",
                money(amount),
                date(tick + COUPON_LIFE)
            ),
        );
        Ok(())
    }

    // ---- disputes --------------------------------------------------------------------
    fn case<'a>(&self, o: &'a Order) -> std::result::Result<&'a Dispute, String> {
        match &o.dispute {
            Some(d) if o.status == IN_DISPUTE => Ok(d),
            _ => Err(order_is(o)),
        }
    }
    /// Whether the buyer may open a dispute on the order now.
    pub(crate) fn disputable(&self, o: &Order, tick: u64) -> bool {
        let in_window = tick <= o.trade.received + DISPUTE_WINDOW;
        match o.status.as_str() {
            TO_SHIP | TO_RECEIVE => o.trade.received == 0 || in_window,
            COMPLETED => o.trade.received > 0 && in_window,
            _ => false,
        }
    }
    /// What the buyer asks back, capped at what the order still holds, and whether that
    /// is all of it.
    pub(crate) fn asked(&self, o: &Order, d: &Dispute) -> (u64, bool) {
        let held = self.refundable(&o.id);
        if d.requested_cents == 0 || d.requested_cents >= held {
            (held, true)
        } else {
            (d.requested_cents, false)
        }
    }
    fn open_dispute(
        &mut self,
        actor: &str,
        o: &Order,
        b: &Value,
        file: Option<Attachment>,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<(), String> {
        let text = |k: &str| web::text(b, k).trim().to_owned();
        if o.status == IN_DISPUTE {
            return Err("a dispute is already open on this order".into());
        }
        if !self.disputable(o, tick) {
            return Err(
                "a dispute is opened from payment until 30 days after receipt is confirmed".into(),
            );
        }
        let reason = text("reason");
        if reason.is_empty() {
            return Err("say what is wrong".into());
        }
        let kind = match text("kind").as_str() {
            "" => "Other",
            named => DISPUTE_KINDS
                .iter()
                .copied()
                .find(|k| k.eq_ignore_ascii_case(named))
                .ok_or_else(|| format!("the problem is one of {}", DISPUTE_KINDS.join(", ")))?,
        };
        let held = self.refundable(&o.id);
        let requested = match text("refund").as_str() {
            "" => held,
            amount => cents(amount)?,
        };
        if requested > held {
            return Err(format!(
                "at most {} can be refunded on this order",
                money(held)
            ));
        }
        if requested == 0 && held > 0 {
            return Err("a refund amount is required".into());
        }
        let back = yes(&text("return_goods"));
        if back && o.trade.shipment.is_none() && o.tracking.is_empty() {
            return Err("goods that were not shipped cannot be sent back".into());
        }
        let mut evidence = Vec::new();
        if yes(&text("inspection")) {
            let report = o
                .trade
                .inspection
                .as_ref()
                .filter(|i| i.status == "Failed")
                .ok_or("this order has no failed inspection report")?;
            evidence.push(Evidence {
                by: if report.inspector.is_empty() {
                    INSPECTOR.to_owned()
                } else {
                    report.inspector.clone()
                },
                side: "buyer".into(),
                tick: report.reported,
                note: format!(
                    "Inspection report ({}): Failed. {}",
                    report.kind, report.report
                ),
                file: None,
            });
        }
        let note = text("note");
        if !note.is_empty() || file.is_some() {
            evidence.push(Evidence {
                by: actor.to_owned(),
                side: "buyer".into(),
                tick,
                note,
                file,
            });
        }
        let respond_by = business_days(tick, 3);
        let live = self.orders.get_mut(&o.id).ok_or("unknown order")?;
        live.dispute = Some(Dispute {
            reason: reason.clone(),
            tick,
            by: actor.to_owned(),
            kind: kind.to_owned(),
            requested_cents: requested,
            return_goods: back,
            status: "Negotiating".into(),
            evidence,
            respond_by,
            was: o.status.clone(),
            ..Dispute::default()
        });
        live.status = IN_DISPUTE.into();
        live.note(tick, actor, format!("Dispute opened ({kind}): {reason}"));
        later(
            effects,
            respond_by - tick,
            format!("trade:respond:{}:{respond_by}", o.id),
        );
        Ok(())
    }
    fn negotiating<'a>(&self, o: &'a Order) -> std::result::Result<&'a Dispute, String> {
        let d = self.case(o)?;
        if d.status.is_empty() || d.status == "Negotiating" {
            Ok(d)
        } else {
            Err(format!("the case is {}", d.status.to_ascii_lowercase()))
        }
    }
    fn propose(
        &mut self,
        actor: &str,
        o: &Order,
        b: &Value,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<(), String> {
        let d = self.negotiating(o)?;
        let text = |k: &str| web::text(b, k).trim().to_owned();
        let amount = cents(&text("refund"))?;
        let held = self.refundable(&o.id);
        if amount == 0 {
            return Err("to offer no refund, reject the request with your evidence".into());
        }
        if amount > held {
            return Err(format!(
                "at most {} can be refunded on this order",
                money(held)
            ));
        }
        let back = yes(&text("return_goods"));
        if back && o.trade.shipment.is_none() && o.tracking.is_empty() {
            return Err("goods that were not shipped cannot be sent back".into());
        }
        let id = format!("p{}", d.proposals.len() + 1);
        self.answer(
            &o.id,
            Proposal {
                id,
                by: actor.to_owned(),
                side: "supplier".into(),
                refund_cents: amount,
                return_goods: back,
                text: text("text"),
                tick,
                state: "Open".into(),
            },
            None,
            tick,
            effects,
        );
        Ok(())
    }
    fn reject(
        &mut self,
        actor: &str,
        o: &Order,
        note: &str,
        file: Option<Attachment>,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<(), String> {
        let d = self.negotiating(o)?;
        if note.is_empty() {
            return Err("say why, with your evidence".into());
        }
        let id = format!("p{}", d.proposals.len() + 1);
        self.answer(
            &o.id,
            Proposal {
                id,
                by: actor.to_owned(),
                side: "supplier".into(),
                text: note.to_owned(),
                tick,
                state: "Open".into(),
                ..Proposal::default()
            },
            Some(Evidence {
                by: actor.to_owned(),
                side: "supplier".into(),
                tick,
                note: note.to_owned(),
                file,
            }),
            tick,
            effects,
        );
        Ok(())
    }
    /// The store's answer to a request: an offer (of nothing, when it rejects). The
    /// buyer has 3 business days from here before the case escalates.
    fn answer(
        &mut self,
        order: &str,
        offer: Proposal,
        evidence: Option<Evidence>,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) {
        let respond_by = business_days(tick, 3);
        let Some(o) = self.orders.get_mut(order) else {
            return;
        };
        let line = if offer.refund_cents == 0 {
            "The supplier rejected the refund request".to_owned()
        } else {
            format!(
                "The supplier offered a refund of {}{}",
                money(offer.refund_cents),
                if offer.return_goods {
                    " for the goods sent back"
                } else {
                    ""
                }
            )
        };
        let by = offer.by.clone();
        if let Some(d) = o.dispute.as_mut() {
            for p in d.proposals.iter_mut().filter(|p| p.state == "Open") {
                p.state = "Replaced".into();
            }
            d.proposals.push(offer);
            d.evidence.extend(evidence);
            d.respond_by = respond_by;
            d.status = "Negotiating".into();
        }
        o.note(tick, &by, line);
        later(
            effects,
            respond_by - tick,
            format!("trade:respond:{order}:{respond_by}"),
        );
    }
    fn accept(
        &mut self,
        actor: &str,
        o: &Order,
        proposal: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<(), String> {
        let d = self.negotiating(o)?;
        let p = d
            .proposals
            .iter()
            .rev()
            .find(|p| p.state == "Open" && (proposal.is_empty() || p.id == proposal))
            .ok_or("there is no open offer to accept")?
            .clone();
        if p.refund_cents == 0 {
            return Err(
                "the supplier offered no refund: withdraw the dispute or escalate it".into(),
            );
        }
        let held = self.refundable(&o.id);
        let live = self.orders.get_mut(&o.id).ok_or("unknown order")?;
        if let Some(d) = live.dispute.as_mut() {
            for open in d.proposals.iter_mut().filter(|x| x.id == p.id) {
                open.state = "Accepted".into();
            }
        }
        live.note(
            tick,
            actor,
            format!("The buyer accepted the offer of {}", money(p.refund_cents)),
        );
        self.conclude(
            &o.id,
            p.refund_cents.min(held),
            p.refund_cents >= held,
            p.return_goods,
            "Settled by agreement",
            tick,
            effects,
        );
        Ok(())
    }
    fn add_evidence(
        &mut self,
        actor: &str,
        o: &Order,
        side: &str,
        note: &str,
        file: Option<Attachment>,
        tick: u64,
    ) -> std::result::Result<(), String> {
        let d = self.case(o)?;
        let open = match d.status.as_str() {
            "" | "Negotiating" => true,
            "Escalated" => tick < d.escalated + EVIDENCE_WINDOW,
            _ => false,
        };
        if !open {
            return Err("this case takes no more evidence".into());
        }
        if note.is_empty() && file.is_none() {
            return Err("a note or a file is required".into());
        }
        let live = self.orders.get_mut(&o.id).ok_or("unknown order")?;
        if let Some(d) = live.dispute.as_mut() {
            d.evidence.push(Evidence {
                by: actor.to_owned(),
                side: side.to_owned(),
                tick,
                note: note.to_owned(),
                file,
            });
        }
        live.note(tick, actor, "Evidence added to the dispute");
        Ok(())
    }
    /// The platform takes the case: evidence for 3 days, a ruling 2 business days later.
    fn escalate(&mut self, order: &str, by: &str, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let decide_at = business_days(tick + EVIDENCE_WINDOW, 2);
        let Some(o) = self.orders.get_mut(order) else {
            return;
        };
        if let Some(d) = o.dispute.as_mut() {
            d.status = "Escalated".into();
            d.escalated = tick.max(1);
            d.decide_at = decide_at;
        }
        o.note(
            tick,
            by,
            format!(
                "Dispute escalated to the platform: evidence until {}, a decision by {}",
                date(tick + EVIDENCE_WINDOW),
                date(decide_at)
            ),
        );
        later(
            effects,
            decide_at - tick,
            format!("trade:decide:{order}:{decide_at}"),
        );
    }
    /// What the platform rules from the record, when no ruling was written for it.
    fn ruling(&self, o: &Order, d: &Dispute, tick: u64) -> (u64, String) {
        let (ask, _) = self.asked(o, d);
        let failed = o
            .trade
            .inspection
            .as_ref()
            .is_some_and(|i| i.status == "Failed");
        let sh = o.trade.shipment.as_ref();
        let delivered = sh.is_some_and(|sh| sh.delivered > 0);
        let gave = |side: &str| d.evidence.iter().any(|e| e.side == side);
        let ship_by = o.trade.ship_by;
        let (refund, why) = match d.kind.as_str() {
            "Product quality" | "Wrong or missing items" if failed => {
                (ask, "the inspection report failed")
            }
            "Not received" if delivered => (0, "the tracking shows the shipment was delivered"),
            "Not received" => (ask, "the tracking shows no delivery"),
            "Late shipment"
                if ship_by > 0 && sh.map_or(tick > ship_by, |sh| sh.shipped > ship_by) =>
            {
                (ask, "the order was not shipped by the agreed date")
            }
            "Late shipment" => (0, "the order was shipped by the agreed date"),
            _ => match (gave("buyer"), gave("supplier")) {
                (true, false) => (ask, "only the buyer gave evidence"),
                (true, true) => (ask / 2, "both sides gave evidence"),
                _ => (0, "the buyer gave no evidence"),
            },
        };
        let text = if refund == 0 {
            format!("No refund: {why}.")
        } else {
            format!("The buyer is refunded {}: {why}.", money(refund))
        };
        (refund, text)
    }
    /// Carries out what was agreed or ruled. A refund with a return waits for the goods
    /// to be sent back; any other is paid now.
    #[allow(clippy::too_many_arguments)]
    fn conclude(
        &mut self,
        order: &str,
        amount: u64,
        all: bool,
        back: bool,
        how: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) {
        if back && (amount > 0 || all) {
            let return_by = tick + RETURN_WINDOW;
            if let Some(o) = self.orders.get_mut(order) {
                if let Some(d) = o.dispute.as_mut() {
                    d.status = "Awaiting return".into();
                    d.refund_cents = amount;
                    d.return_by = return_by;
                    d.outcome = how.to_owned();
                }
                o.note(
                    tick,
                    "platform",
                    format!(
                        "Awaiting return: the buyer sends the goods back by {} and is then \
                         refunded {}",
                        date(return_by),
                        money(amount)
                    ),
                );
            }
            later(
                effects,
                RETURN_WINDOW,
                format!("trade:return:{order}:{return_by}"),
            );
        } else {
            self.resolve(order, amount, all, how, tick, effects);
        }
    }
    fn send_back(
        &mut self,
        actor: &str,
        o: &Order,
        tracking: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<(), String> {
        let d = self.case(o)?;
        if d.status != "Awaiting return" {
            return Err("no return is awaited on this order".into());
        }
        if !d.return_tracking.is_empty() {
            return Err("the return was already sent".into());
        }
        if tracking.is_empty() {
            return Err("the return's tracking number is required".into());
        }
        let (amount, how) = (d.refund_cents, d.outcome.clone());
        let all = amount >= self.refundable(&o.id);
        let live = self.orders.get_mut(&o.id).ok_or("unknown order")?;
        if let Some(d) = live.dispute.as_mut() {
            d.return_tracking = tracking.to_owned();
        }
        live.note(tick, actor, format!("Goods sent back, tracking {tracking}"));
        self.resolve(&o.id, amount, all, &how, tick, effects);
        Ok(())
    }
    /// Ends a case: the refund goes back the way the money came, and the order closes
    /// (all of it refunded) or goes on from where it stood (the rest is the store's).
    fn resolve(
        &mut self,
        order: &str,
        amount: u64,
        all: bool,
        how: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) {
        let held = self.refundable(order);
        let amount = amount.min(held);
        let all = all || (amount > 0 && amount >= held);
        let late = self
            .orders
            .get(order)
            .and_then(|o| o.dispute.as_ref())
            .is_some_and(|d| d.kind == "Late shipment");
        let sent = if amount > 0 {
            self.refund_order_as(order, amount, "dispute", late, tick, effects)
        } else {
            0
        };
        if sent > 0 {
            self.claw_back(order, sent, tick);
        }
        self.close_case(order, how, sent, tick);
        if all {
            self.close_refunded(order, tick, effects);
        }
        let Some(o) = self.orders.get_mut(order) else {
            return;
        };
        let line = if all {
            format!("Refunded {}; the order is closed", money(sent))
        } else if sent > 0 {
            format!(
                "Refunded {} of the order; the rest stays with the supplier",
                money(sent)
            )
        } else {
            "Dispute closed without a refund".to_owned()
        };
        o.note(tick, "platform", line);
    }
    /// Files the open dispute among the order's closed cases and puts the order back
    /// where it stood.
    pub(crate) fn close_case(&mut self, order: &str, how: &str, sent: u64, tick: u64) {
        let Some(o) = self.orders.get_mut(order) else {
            return;
        };
        let Some(mut d) = o.dispute.take() else {
            return;
        };
        o.status = if !d.was.is_empty() {
            d.was.clone()
        } else if o.tracking.is_empty() {
            TO_SHIP.into()
        } else {
            TO_RECEIVE.into()
        };
        d.status = "Resolved".into();
        d.outcome = how.to_owned();
        d.refund_cents = sent;
        d.closed = tick.max(1);
        o.trade.cases.push(d);
    }
    /// A refund after the store was paid: the store owes it back, less the fee the site
    /// kept on that part. It is taken from what the site holds for the store, and what
    /// is left comes off the store's next payouts.
    pub(crate) fn claw_back(&mut self, order: &str, sent: u64, tick: u64) {
        let bps = self.rails.supplier_fee_bps;
        let Some(o) = self.orders.get_mut(order) else {
            return;
        };
        if o.trade.payout.status.is_empty() {
            return;
        }
        let owed = sent - (sent * bps + 5_000) / 10_000;
        let held = self
            .suppliers
            .get_mut(&o.supplier)
            .map(|s| {
                let take = owed.min(s.balance_cents);
                s.balance_cents -= take;
                take
            })
            .unwrap_or(0);
        o.trade.payout.clawback_cents += owed;
        o.trade.payout.recovered_cents += held;
        let line = format!(
            "The supplier was paid before this refund and owes {} back{}",
            money(owed),
            if held == owed {
                "; taken from the amount held for it".to_owned()
            } else {
                format!("; {} comes off its next payouts", money(owed - held))
            }
        );
        o.note(tick, "platform", line);
    }
    /// Takes what a store owes out of a payout of `available`, oldest debt first.
    /// Returns what was taken.
    pub(crate) fn recover(
        &mut self,
        supplier: &str,
        paying: &str,
        available: u64,
        tick: u64,
    ) -> u64 {
        let mut left = available;
        for o in self.orders.values_mut().filter(|o| o.supplier == supplier) {
            let p = &mut o.trade.payout;
            let take = p.clawback_cents.saturating_sub(p.recovered_cents).min(left);
            p.recovered_cents += take;
            left -= take;
        }
        let taken = available - left;
        if taken > 0 {
            if let Some(o) = self.orders.get_mut(paying) {
                o.note(
                    tick,
                    "platform",
                    format!(
                        "{} withheld from this order's payout for refunds after earlier payouts",
                        money(taken)
                    ),
                );
            }
        }
        taken
    }

    // ---- reviews ---------------------------------------------------------------------
    /// Whether the buyer may still review a completed order.
    pub(crate) fn reviewable(&self, o: &Order, tick: u64) -> bool {
        o.status == COMPLETED
            && !o.reviewed
            && (o.completed_at() == 0 || tick <= o.completed_at() + REVIEW_WINDOW)
    }
    /// A buyer's review of a completed order, within 90 days of its completion: the
    /// product, the supplier's service and the shipment, 1 to 5 each. It lands on the
    /// listing and in the store's rating. One review an order.
    #[allow(clippy::too_many_arguments)]
    pub fn review_order(
        &mut self,
        actor: &str,
        order: &str,
        stars: u64,
        service_stars: u64,
        shipping_stars: u64,
        title: &str,
        body: &str,
        tick: u64,
    ) -> std::result::Result<Review, String> {
        let found = self
            .orders
            .get(order)
            .filter(|o| o.buyer == actor)
            .ok_or("unknown order")?
            .clone();
        if found.status != COMPLETED {
            return Err("only a completed order can be reviewed".into());
        }
        if found.reviewed {
            return Err("this order was already reviewed".into());
        }
        if !self.reviewable(&found, tick) {
            return Err("an order is reviewed within 90 days of its completion".into());
        }
        if !(1..=5).contains(&stars) || service_stars > 5 || shipping_stars > 5 {
            return Err("stars must be 1 through 5".into());
        }
        if title.trim().is_empty() {
            return Err("review title required".into());
        }
        let product = found
            .items
            .first()
            .map(|i| i.product.clone())
            .unwrap_or_default();
        // The review lands on the listing; goods made to a quotation have none, and
        // their review is the store's own.
        let count = match self.products.get(&product) {
            Some(p) => p.reviews.len(),
            None => self
                .suppliers
                .get(&found.supplier)
                .map_or(0, |s| s.reviews.len()),
        };
        let review = Review {
            id: format!("rv{}", count + 1),
            author: actor.to_owned(),
            stars,
            title: title.trim().to_owned(),
            body: body.trim().to_owned(),
            tick,
            order: order.to_owned(),
            service_stars,
            shipping_stars,
            ..Review::default()
        };
        let listed = match self.products.get_mut(&product) {
            Some(p) => {
                p.rating_sum += stars;
                p.rating_count += 1;
                p.reviews.push(review.clone());
                true
            }
            None => false,
        };
        if let Some(s) = self.suppliers.get_mut(&found.supplier) {
            s.rating_sum += stars;
            s.rating_count += 1;
            if !listed {
                s.reviews.push(review.clone());
            }
        }
        if let Some(o) = self.orders.get_mut(order) {
            o.reviewed = true;
            o.note(tick, actor, format!("Reviewed: {stars} of 5"));
        }
        Ok(review)
    }
    /// The completed orders an actor can still review.
    pub(crate) fn to_review(&self, actor: &str, tick: u64) -> Vec<&Order> {
        self.trade_orders(actor, false)
            .into_iter()
            .filter(|o| self.reviewable(o, tick))
            .collect()
    }
    /// The review of an order, on its listing.
    pub(crate) fn review_of(&self, o: &Order) -> Option<&Review> {
        let product = &o.items.first()?.product;
        match self.products.get(product) {
            Some(p) => p.reviews.iter(),
            None => self.suppliers.get(&o.supplier)?.reviews.iter(),
        }
        .find(|r| r.order == o.id)
    }

    // ---- freight ---------------------------------------------------------------------
    /// A freight order with one of the site's forwarders, for goods of the buyer's own or
    /// for an order on a term where the buyer arranges the freight. The forwarder's
    /// quote comes an hour later.
    #[allow(clippy::too_many_arguments)]
    pub fn request_freight(
        &mut self,
        actor: &str,
        service_name: &str,
        origin: &str,
        destination: &str,
        product: &str,
        weight_kg: u64,
        order: &str,
        tick: u64,
    ) -> std::result::Result<Freight, String> {
        let method =
            method_named(service_name).ok_or("choose Express, Air freight or Sea freight")?;
        let (name, _, _, forwarder) = service(method);
        let (mut origin, mut destination, mut product) = (
            origin.trim().to_owned(),
            destination.trim().to_owned(),
            product.trim().to_owned(),
        );
        if !order.is_empty() {
            let o = self
                .orders
                .get(order)
                .filter(|o| o.buyer == actor)
                .ok_or("unknown order")?;
            if supplier_ships(&o.trade.incoterm) {
                return Err("the supplier arranges the freight on this order's trade term".into());
            }
            if o.status != TO_SHIP {
                return Err(order_is(o));
            }
            if self.freight_booked(order).is_some() {
                return Err("a forwarder is already booked for this order".into());
            }
            if origin.is_empty() {
                origin = self.origin_of(o);
            }
            if destination.is_empty() {
                destination = self.destination_of(o);
            }
            if product.is_empty() {
                product = o.items.first().map_or("", |i| i.title.as_str()).to_owned();
            }
        }
        if origin.is_empty() || destination.is_empty() {
            return Err("an origin and a destination are required".into());
        }
        if weight_kg == 0 {
            return Err("a weight in kilograms is required".into());
        }
        let mut n = self.freight.len() + 1;
        while self.freight.contains_key(&format!("lg-{n}")) {
            n += 1;
        }
        let f = Freight {
            id: format!("lg-{n}"),
            buyer: actor.to_owned(),
            service: name.to_owned(),
            forwarder: forwarder.to_owned(),
            origin,
            destination,
            product,
            weight_kg,
            status: AWAITING_QUOTE.into(),
            tick,
            events: vec![OrderEvent {
                tick,
                by: actor.to_owned(),
                what: "Quote requested".into(),
            }],
            order: order.to_owned(),
            ..Freight::default()
        };
        self.freight.insert(f.id.clone(), f.clone());
        Ok(f)
    }
    /// The forwarder answers a request with its price.
    pub(crate) fn freight_quoted(&mut self, id: &str, tick: u64) {
        if let Some(f) = self.freight.get_mut(id) {
            if f.status == AWAITING_QUOTE {
                f.quote_cents = freight_price(&f.service, f.weight_kg);
                f.status = UNPAID.into();
                f.events.push(OrderEvent {
                    tick,
                    by: f.forwarder.clone(),
                    what: format!("Quoted {}", money(f.quote_cents)),
                });
            }
        }
    }
    /// The buyer's steps on a freight order: `receive` the goods, or `cancel` a booking
    /// that is not paid. Paying it is the checkout's.
    pub fn advance_freight(
        &mut self,
        actor: &str,
        id: &str,
        step: &str,
        tick: u64,
    ) -> std::result::Result<Freight, String> {
        let f = self
            .freight
            .get_mut(id)
            .filter(|f| f.buyer == actor)
            .ok_or("unknown freight order")?;
        let is = |f: &Freight| format!("the freight order is {}", f.status.to_ascii_lowercase());
        let what = match step {
            "pay" if f.status == UNPAID => return Ok(f.clone()),
            "receive" if f.status == TO_RECEIVE && !f.order.is_empty() => {
                return Err(format!(
                    "confirm receipt on order {}, whose goods this moves",
                    f.order
                ));
            }
            "receive" if f.status == TO_RECEIVE => {
                f.status = COMPLETED.into();
                "Received"
            }
            "cancel" if f.status == UNPAID || f.status == AWAITING_QUOTE => {
                f.status = CLOSED.into();
                "Cancelled"
            }
            "pay" | "receive" | "cancel" => return Err(is(f)),
            _ => return Err("unknown freight order".into()),
        };
        f.events.push(OrderEvent {
            tick,
            by: actor.to_owned(),
            what: what.into(),
        });
        Ok(f.clone())
    }
    pub(crate) fn freight_of(&self, actor: &str) -> Vec<&Freight> {
        let mut v: Vec<&Freight> = self.freight.values().filter(|f| f.buyer == actor).collect();
        v.sort_by(|a, b| b.tick.cmp(&a.tick).then_with(|| b.id.cmp(&a.id)));
        v
    }
    /// The next milestone of a freight order that moves goods of the buyer's own.
    fn freight_moves(&mut self, id: &str, stage: u64, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let Some(f) = self.freight.get_mut(id) else {
            return;
        };
        if !f.order.is_empty() || f.stage + 1 != stage || f.delivered > 0 {
            return;
        }
        let what = match (stage, f.status.as_str()) {
            (1, TO_SHIP) => {
                f.status = TO_RECEIVE.into();
                "Collected at origin"
            }
            (2, TO_RECEIVE) => "Export clearance completed",
            (3, TO_RECEIVE) => "Departed the origin country",
            (4, TO_RECEIVE) => "Arrived in the destination country",
            (5, TO_RECEIVE) => "Import customs cleared",
            (6, TO_RECEIVE) => "Out for delivery",
            (7, TO_RECEIVE) => {
                f.delivered = tick.max(1);
                "Delivered"
            }
            _ => return,
        };
        f.stage = stage;
        f.events.push(OrderEvent {
            tick,
            by: f.forwarder.clone(),
            what: what.into(),
        });
        if stage < 7 {
            later(
                effects,
                legs(&f.service)[(stage - 1) as usize] * HOUR_US,
                format!("trade:freight:{id}:{}", stage + 1),
            );
        }
    }

    // ---- payments of this part, and timers -------------------------------------------
    /// A payment for duties, an inspection or a freight order arrived.
    pub(crate) fn side_paid(&mut self, p: &Payment, tick: u64, effects: &mut Vec<ServiceEffect>) {
        let how = p.method_words();
        match p.purpose.as_str() {
            "duties" => {
                let Some(o) = self.orders.get(&p.order).cloned() else {
                    return;
                };
                let destination = self.destination_of(&o);
                let Some(live) = self.orders.get_mut(&p.order) else {
                    return;
                };
                let Some(sh) = live.trade.shipment.as_mut() else {
                    return;
                };
                sh.customs.status = "Cleared".into();
                sh.customs.cleared = tick.max(1);
                sh.customs.payment.clone_from(&p.id);
                sh.events.push(TrackEvent {
                    tick,
                    place: destination,
                    what: "Duties and taxes paid; import customs cleared".into(),
                });
                if sh.stage == 4 && sh.delivered == 0 {
                    sh.stage = 5;
                    later(
                        effects,
                        legs(&sh.method)[4] * HOUR_US,
                        format!("trade:track:{}:5", p.order),
                    );
                }
                live.note(
                    tick,
                    &p.payer,
                    format!(
                        "Import duties and taxes of {} paid {how}; customs cleared",
                        money(p.amount_cents)
                    ),
                );
            }
            "inspection" => {
                let Some(live) = self.orders.get_mut(&p.order) else {
                    return;
                };
                let Some(i) = live.trade.inspection.as_mut() else {
                    return;
                };
                let days = INSPECTIONS
                    .iter()
                    .find(|(_, name, ..)| *name == i.kind)
                    .map_or(3, |(.., days)| *days);
                i.status = "Scheduled".into();
                i.scheduled_for = tick + days * DAY_US;
                i.inspector = INSPECTOR.into();
                i.payment.clone_from(&p.id);
                let line = format!(
                    "Inspection fee of {} paid {how}; {INSPECTOR} reports by {}",
                    money(p.amount_cents),
                    date(i.scheduled_for)
                );
                live.note(tick, &p.payer, line);
                later(effects, days * DAY_US, format!("trade:inspect:{}", p.order));
            }
            "freight" => {
                let Some(f) = self.freight.get_mut(&p.freight) else {
                    return;
                };
                if f.status != UNPAID {
                    return;
                }
                f.status = TO_SHIP.into();
                f.paid = tick.max(1);
                f.events.push(OrderEvent {
                    tick,
                    by: p.payer.clone(),
                    what: format!("Paid {} {how}", money(p.amount_cents)),
                });
                if f.order.is_empty() {
                    later(effects, DAY_US, format!("trade:freight:{}:1", f.id));
                } else {
                    let (order, forwarder, id) =
                        (f.order.clone(), f.forwarder.clone(), f.id.clone());
                    if let Some(o) = self.orders.get_mut(&order) {
                        o.note(
                            tick,
                            &p.payer,
                            format!(
                                "Freight booked with {forwarder} (freight order {id}); the \
                                 supplier hands the goods over to it"
                            ),
                        );
                    }
                }
            }
            _ => {}
        }
    }
    /// A timer of this part. Returns what to schedule next.
    pub(crate) fn trade_timer(&mut self, token: &str, tick: u64) -> Vec<ServiceEffect> {
        let mut effects = Vec::new();
        let parts: Vec<&str> = token.split(':').collect();
        let mark = |text: &str| text.parse::<u64>().unwrap_or(u64::MAX);
        match parts.as_slice() {
            ["trade", "track", order, stage] => self.track(order, mark(stage), tick, &mut effects),
            ["trade", "confirm", order] => self.auto_confirm(order, tick, &mut effects),
            ["trade", "inspect", order] => self.report_inspection(order, tick),
            ["trade", "freight", id, stage] => {
                self.freight_moves(id, mark(stage), tick, &mut effects);
            }
            ["trade", "balance", order] => {
                let overdue = self
                    .orders
                    .get(*order)
                    .is_some_and(|o| o.status == TO_RECEIVE && self.balance_open(o));
                if let Some(o) = self.orders.get_mut(*order).filter(|_| overdue) {
                    o.note(tick, "platform", "The balance payment is overdue");
                }
            }
            ["trade", "respond", order, by] => {
                let Some(o) = self.orders.get(*order).cloned() else {
                    return effects;
                };
                let Some(d) = o.dispute.as_ref().filter(|d| {
                    o.status == IN_DISPUTE && d.status == "Negotiating" && d.respond_by == mark(by)
                }) else {
                    return effects;
                };
                if !d.answered() && o.grand_cents() <= QUICK_REFUND_LIMIT && self.paid_online(order)
                {
                    let (amount, all) = self.asked(&o, d);
                    if let Some(live) = self.orders.get_mut(*order) {
                        live.note(
                            tick,
                            "platform",
                            "No answer from the supplier in 3 business days: refunded \
                             automatically",
                        );
                    }
                    self.resolve(order, amount, all, "Quick refund", tick, &mut effects);
                } else {
                    self.escalate(order, "platform", tick, &mut effects);
                }
            }
            ["trade", "decide", order, at] => {
                let Some(o) = self.orders.get(*order).cloned() else {
                    return effects;
                };
                let Some(d) = o.dispute.as_ref().filter(|d| {
                    o.status == IN_DISPUTE && d.status == "Escalated" && d.decide_at == mark(at)
                }) else {
                    return effects;
                };
                let held = self.refundable(order);
                let (refund, text) = match &d.decision {
                    Some(written) => (written.refund_cents.min(held), written.text.clone()),
                    None => self.ruling(&o, d, tick),
                };
                let back = d.return_goods && refund > 0;
                if let Some(live) = self.orders.get_mut(*order) {
                    if let Some(d) = live.dispute.as_mut() {
                        d.decision = Some(Decision {
                            refund_cents: refund,
                            text: text.clone(),
                            tick,
                        });
                    }
                    live.note(tick, "platform", format!("The platform decided: {text}"));
                }
                self.conclude(
                    order,
                    refund,
                    refund > 0 && refund >= held,
                    back,
                    "Decided by the platform",
                    tick,
                    &mut effects,
                );
            }
            ["trade", "return", order, by] => {
                let lapsed = self.orders.get(*order).is_some_and(|o| {
                    o.dispute.as_ref().is_some_and(|d| {
                        d.status == "Awaiting return"
                            && d.return_by == mark(by)
                            && d.return_tracking.is_empty()
                    })
                });
                if lapsed {
                    self.close_case(order, "Closed: the goods were not sent back", 0, tick);
                    if let Some(o) = self.orders.get_mut(*order) {
                        o.note(
                            tick,
                            "platform",
                            "The goods were not sent back in 15 days: the dispute is closed \
                             without a refund",
                        );
                    }
                }
            }
            _ => {}
        }
        effects
    }
}

impl Dispute {
    /// Whether the store has answered the request: an offer, or evidence of its own.
    pub(crate) fn answered(&self) -> bool {
        self.proposals.iter().any(|p| p.side == "supplier")
            || self.evidence.iter().any(|e| e.side == "supplier")
    }
}

/// Every dispute of the orders an actor is a side of, open ones first, as the refunds
/// page and `/api/refunds` list them.
pub(crate) fn cases<'a>(s: &'a ShopState, actor: &str) -> Vec<(&'a Order, usize, &'a Dispute)> {
    let mut out = Vec::new();
    for o in s.orders.values() {
        if o.buyer != actor && !s.runs(actor, &o.supplier) {
            continue;
        }
        for (n, d) in o.trade.cases.iter().enumerate() {
            out.push((o, n + 1, d));
        }
        if let Some(d) = &o.dispute {
            out.push((o, o.trade.cases.len() + 1, d));
        }
    }
    out.sort_by(|a, b| b.2.tick.cmp(&a.2.tick).then_with(|| b.0.id.cmp(&a.0.id)));
    out
}
/// The estimates a buyer compares before booking a forwarder.
pub(crate) fn quotes(weight_kg: u64) -> Vec<Value> {
    FREIGHT
        .iter()
        .map(|(name, _, days, forwarder)| {
            json!({"service": name, "forwarder": forwarder, "days": days,
                   "price_cents": freight_price(name, weight_kg)})
        })
        .collect()
}
const LOGISTICS: &str = "/buyer/luyou/blg/buyer_market_list.htm";

pub(crate) fn get(
    s: &ShopState,
    c: &ServiceContext,
    r: &HttpRequest,
    parts: &[&str],
) -> Option<Result<HttpResponse>> {
    let actor = c.actor.as_str();
    Some(match parts {
        ["api", "orders", id] => match s.order_for(actor, id) {
            Some(o) => {
                let payable = (o.buyer == actor)
                    .then(|| s.installment(o))
                    .flatten()
                    .map(|(purpose, cents)| json!({"purpose": purpose, "amount_cents": cents}));
                HttpResponse::json(
                    200,
                    &json!({"order": o, "step": s.step(o), "payable": payable,
                            "refundable_cents": s.refundable(&o.id)}),
                )
            }
            None => web::error(404, "unknown order"),
        },
        ["api", "orders", id, "files", key] => {
            let file = s.order_for(actor, id).and_then(|o| {
                // `p<n>` a production update's, `e<case>-<n>` a dispute's evidence, `c` the
                // document sent to customs.
                let (kind, rest) = key.split_at(key.len().min(1));
                match kind {
                    "p" => o
                        .trade
                        .production
                        .get(rest.parse::<usize>().ok()?)?
                        .attachment
                        .as_ref(),
                    "e" => {
                        let (case, n) = rest.split_once('-')?;
                        let case = case.parse::<usize>().ok()?.checked_sub(1)?;
                        let d = match o.trade.cases.get(case) {
                            Some(d) => d,
                            None if case == o.trade.cases.len() => o.dispute.as_ref()?,
                            None => return None,
                        };
                        d.evidence.get(n.parse::<usize>().ok()?)?.file.as_ref()
                    }
                    "c" => o.trade.shipment.as_ref()?.customs.document.as_ref(),
                    _ => None,
                }
            });
            match file {
                Some(a) => file_response(a),
                None => web::error(404, "unknown file"),
            }
        }
        ["api", "refunds"] => {
            let list: Vec<Value> = cases(s, actor)
                .into_iter()
                .map(|(o, n, d)| json!({"order": o.id, "case": n, "dispute": d}))
                .collect();
            HttpResponse::json(200, &list)
        }
        ["api", "freight", "quotes"] => {
            let weight = web::query(r, "weight_kg")
                .or_else(|| web::query(r, "weight"))
                .and_then(|w| w.trim().parse::<u64>().ok())
                .unwrap_or(0);
            if weight == 0 {
                web::error(400, "a weight in kilograms is required")
            } else {
                HttpResponse::json(200, &quotes(weight))
            }
        }
        ["api", "freight", id] => match s.freight.get(*id).filter(|f| f.buyer == actor) {
            Some(f) => HttpResponse::json(200, f),
            None => web::error(404, "unknown freight order"),
        },
        ["api", "inspections"] => {
            let kinds: Vec<Value> = INSPECTIONS
                .iter()
                .map(|(key, name, fee, days)| {
                    json!({"kind": key, "name": name, "fee_cents": fee, "days": days})
                })
                .collect();
            HttpResponse::json(200, &kinds)
        }
        _ => return None,
    })
}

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
    let logistics = || (LOGISTICS.to_owned(), Params::new());
    Some(match parts {
        ["api", "orders", id, "review"] => s
            .review_order(
                actor,
                id,
                number("stars"),
                number("service_stars"),
                number("shipping_stars"),
                &text("title"),
                &text("body"),
                tick,
            )
            .map(|rv| {
                (
                    json!(rv),
                    (
                        "/review/reviewList.htm".to_owned(),
                        Params::from([("show".to_owned(), "reviewed".to_owned())]),
                    ),
                )
            }),
        ["api", "orders", id, step @ ("production" | "inspect" | "inspect-cancel" | "ship" | "receive" | "postpone"
        | "cancel" | "compensation" | "customs-document" | "dispute" | "withdraw"
        | "refund" | "propose" | "reject" | "accept" | "escalate" | "evidence"
        | "return")] => attachment_of(r, b)
            .and_then(|file| s.fulfil(actor, id, step, b, file, tick, effects))
            .map(order_page),
        ["api", "freight"] => s
            .request_freight(
                actor,
                &text("service"),
                &text("origin"),
                &text("destination"),
                &text("product"),
                number("weight_kg"),
                text("order").trim(),
                tick,
            )
            .map(|f| {
                later(effects, HOUR_US, format!("freight-quote:{}", f.id));
                (json!(f), logistics())
            }),
        ["api", "freight", id, step] => s.advance_freight(actor, id, step, tick).map(|f| {
            // Paying is the checkout's: the site never marks a freight order paid itself.
            let next = if *step == "pay" {
                (
                    "/payment/checkout".to_owned(),
                    Params::from([("freight".to_owned(), f.id.clone())]),
                )
            } else {
                logistics()
            };
            (json!(f), next)
        }),
        _ => return None,
    })
}
