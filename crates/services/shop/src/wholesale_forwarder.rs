//! The freight forwarders of the site's logistics, as people. A forwarder the logistics
//! pages name ([`FREIGHT`]) may have a store of the same name on the site: then a buyer
//! can write to it in the messenger, and whoever runs the store works its freight orders
//! at a desk of their own.
//!
//! The quote a freight order gets after an hour is the forwarder's rate card, as before.
//! The desk is what a person at the forwarder does on top of it:
//!
//! - `GET /api/forwarder/freight`: the freight orders booked with the store.
//! - `POST /api/forwarder/freight/<id>/quote` (`price`): quote a request, or quote it
//!   again, as long as the buyer has not started to pay it.
//! - `POST /api/forwarder/freight/<id>/collect` (`tracking`): collect an order's goods
//!   from the supplier once the supplier reported them ready to ship. It is the same
//!   handover the supplier makes with the order's `ship` step: the order is shipped by
//!   the forwarder under that waybill, and the buyer follows it on the order.
//!
//! A forwarder's person may be a persona (`role: forwarder`, `wholesale_people.rs`): the
//! site then tells them of each request, payment and step, and a model decides what they
//! quote, when they collect and what they write.
use crate::wholesale::{
    Freight, OrderEvent, AWAITING_QUOTE, FREIGHT, FREIGHT_MINIMUM_CENTS, TO_RECEIVE, TO_SHIP,
    UNPAID,
};
use crate::wholesale_chat::Extras;
use crate::{money, ShopState};
use cw_sdk::ServiceEffect;
use cw_service_common as web;
use serde_json::{json, Value};

/// The last stage a store reports before the goods leave.
pub(crate) const READY: &str = "Ready to ship";

/// What the forwarder's rate card asks for a weight on a service.
pub(crate) fn rate_card(service: &str, weight_kg: u64) -> u64 {
    FREIGHT
        .iter()
        .find(|(name, ..)| *name == service)
        .map_or(0, |(_, per_kg, ..)| {
            (per_kg * weight_kg).max(FREIGHT_MINIMUM_CENTS)
        })
}

impl ShopState {
    /// The store of a forwarder the logistics pages name, if it keeps one on the site.
    pub(crate) fn forwarder_store(&self, forwarder: &str) -> Option<String> {
        if !FREIGHT.iter().any(|(.., name)| *name == forwarder) {
            return None;
        }
        self.suppliers
            .values()
            .find(|x| x.name == forwarder)
            .map(|x| x.id.clone())
    }
    /// Whether a store is a forwarder's.
    pub(crate) fn is_forwarder(&self, supplier: &str) -> bool {
        self.suppliers
            .get(supplier)
            .is_some_and(|x| FREIGHT.iter().any(|(.., name)| *name == x.name))
    }
    /// Whether the supplier reported an order's goods ready to ship.
    pub(crate) fn goods_ready(&self, order: &str) -> bool {
        self.orders
            .get(order)
            .and_then(|o| o.trade.production.last())
            .is_some_and(|u| u.stage == READY)
    }
    /// The freight orders booked with a store, newest first.
    fn freight_with(&self, store: &str) -> Vec<&Freight> {
        let mut v: Vec<&Freight> = self
            .freight
            .values()
            .filter(|f| self.forwarder_store(&f.forwarder).as_deref() == Some(store))
            .collect();
        v.sort_by(|a, b| b.tick.cmp(&a.tick).then_with(|| b.id.cmp(&a.id)));
        v
    }
    /// The freight order `id`, if the actor runs the store of its forwarder.
    fn freight_at_desk(&self, actor: &str, id: &str) -> std::result::Result<Freight, String> {
        self.freight
            .get(id)
            .filter(|f| {
                self.forwarder_store(&f.forwarder)
                    .is_some_and(|store| self.runs(actor, &store))
            })
            .cloned()
            .ok_or_else(|| "unknown freight order".to_owned())
    }
    /// The forwarder's person quotes a request, or quotes it again before it is paid.
    fn forwarder_quotes(
        &mut self,
        actor: &str,
        id: &str,
        price_cents: u64,
        tick: u64,
    ) -> std::result::Result<Freight, String> {
        let f = self.freight_at_desk(actor, id)?;
        if !(f.status == AWAITING_QUOTE || f.status == UNPAID) {
            return Err(format!(
                "the freight order is {}",
                f.status.to_ascii_lowercase()
            ));
        }
        if price_cents == 0 {
            return Err("a price is required".into());
        }
        let paying = self.payments.values().any(|p| {
            p.freight == id && matches!(p.status.as_str(), "awaiting" | "processing" | "paid")
        });
        if paying {
            return Err("the buyer is paying this freight order at the price it has".into());
        }
        let Some(live) = self.freight.get_mut(id) else {
            return Err("unknown freight order".into());
        };
        if live.status == UNPAID && live.quote_cents == price_cents {
            // The quote stands: saying it again is no step of the order.
            return Ok(live.clone());
        }
        let what = if live.quote_cents == 0 {
            format!("Quoted {}", money(price_cents))
        } else {
            format!(
                "Quote changed from {} to {}",
                money(live.quote_cents),
                money(price_cents)
            )
        };
        live.quote_cents = price_cents;
        live.status = UNPAID.into();
        live.events.push(OrderEvent {
            tick,
            by: actor.to_owned(),
            what,
        });
        Ok(live.clone())
    }
    /// The forwarder's person collects an order's goods from the supplier.
    fn forwarder_collects(
        &mut self,
        actor: &str,
        id: &str,
        tracking: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Freight, String> {
        let f = self.freight_at_desk(actor, id)?;
        if f.order.is_empty() {
            return Err("this freight order moves no order's goods".into());
        }
        if !(f.status == TO_SHIP && f.paid > 0) {
            return Err(if f.status == TO_RECEIVE {
                "the goods are collected already".to_owned()
            } else {
                format!(
                    "the freight order is {}: the buyer has not booked and paid it",
                    f.status.to_ascii_lowercase()
                )
            });
        }
        if tracking.trim().is_empty() {
            return Err("a waybill number is required".into());
        }
        let o = self.orders.get(&f.order).cloned().ok_or("unknown order")?;
        if !self.goods_ready(&o.id) {
            return Err(format!(
                "the supplier has not reported the goods of order {} ready to ship",
                o.id
            ));
        }
        self.ship(actor, &o, tracking.trim(), "", "", tick, effects)?;
        let Some(live) = self.freight.get_mut(id) else {
            return Err("unknown freight order".into());
        };
        if let Some(e) = live.events.last_mut() {
            e.what = format!("Collected from the supplier, waybill {}", tracking.trim());
        }
        Ok(live.clone())
    }
    /// A freight order booked with a forwarder that keeps a store opens the conversation
    /// with it, in the buyer's name, as a request for quotation does with a supplier.
    pub(crate) fn freight_opens_chat(&mut self, id: &str, tick: u64) {
        let Some(f) = self.freight.get(id).cloned() else {
            return;
        };
        let Some(store) = self.forwarder_store(&f.forwarder) else {
            return;
        };
        let text = format!(
            "Freight request {}: {}, {} kg of {}, from {} to {}{}.",
            f.id,
            f.service,
            f.weight_kg,
            if f.product.is_empty() {
                "goods"
            } else {
                f.product.as_str()
            },
            f.origin,
            f.destination,
            if f.order.is_empty() {
                String::new()
            } else {
                format!(", for order {}", f.order)
            }
        );
        let conversation = self
            .conversations
            .values()
            .find(|c| c.buyer == f.buyer && c.supplier == store)
            .map(|c| c.id.clone())
            .unwrap_or_default();
        // A buyer the site does not let write (a closed account) books without a line.
        let _ = self.post_message(
            &f.buyer,
            &conversation,
            &store,
            "",
            &text,
            Extras::default(),
            tick,
        );
    }
}

/// The desk's routes. `None` when the path is not one of them.
pub(crate) fn route(
    s: &mut ShopState,
    actor: &str,
    method: &str,
    parts: &[&str],
    b: &Value,
    tick: u64,
    effects: &mut Vec<ServiceEffect>,
) -> Option<std::result::Result<Value, String>> {
    Some(match (method, parts) {
        ("GET", ["api", "forwarder", "freight"]) => match s.store_of(actor) {
            Some(store) if s.is_forwarder(&store.id) => Ok(json!(s.freight_with(&store.id))),
            _ => Err("this account runs no forwarder's store".into()),
        },
        ("POST", ["api", "forwarder", "freight", id, "quote"]) => {
            let price = web::text(b, "price");
            let cents = crate::wholesale::cents(&price).unwrap_or(0);
            s.forwarder_quotes(actor, id, cents, tick).map(|f| json!(f))
        }
        ("POST", ["api", "forwarder", "freight", id, "collect"]) => s
            .forwarder_collects(actor, id, &web::text(b, "tracking"), tick, effects)
            .map(|f| json!(f)),
        _ => return None,
    })
}
