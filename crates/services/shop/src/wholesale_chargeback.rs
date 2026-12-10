//! A cardholder's chargeback, on both sides. The buyer disputes a card charge at their own
//! bank; the bank files a chargeback with the card network; the network tells the site, its
//! acquirer. From then the payment's order is frozen (it is not paid out), the store has
//! until the network's deadline to answer with evidence, the site passes the evidence on
//! (and, a day before the deadline, answers itself with what the order shows when the
//! store has not), and the network rules. A chargeback the store wins changes nothing; one
//! it loses takes the amount back from the store, as a refund the buyer already has.
//!
//! As on the real site, the outcome follows the card issuer's network, the store carries
//! the burden of proof, and a chargeback ends the site's own dispute on the order. The
//! page, the frozen payout, the automatic answer and the evidence a reason asks for (the
//! network's own list) are this simulation's design.
//!
//! Pages: `/chargebacks` (`lead`, `cb-<id>` with `-s`, `-amount`, `-order`; `empty`) and
//! `/chargeback/<id>` (`lead`, `cb-status`, `cb-reason`, `cb-amount`, `cb-due`,
//! `cb-order`, `cb-payment`, `cb-what`, `cbe-<key>`, and for the store while an answer is
//! due `evidence` with `ev-<key>` and `evidence-go`). On an order's page: `cbl-<id>`.
use crate::wholesale::{stamp, Params, Posted, COMPLETED};
use crate::wholesale_pay::RefundLeg;
use crate::wholesale_view::WView;
use crate::{money, ShopState};
use cw_finance_rails::Dispute;
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::{ServiceContext, ServiceEffect};
use cw_service_common as web;
use cw_service_common::civil::DAY_US;
use cw_service_common::html::{button, div, el, form, label, span, text_input, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) const NEEDS_RESPONSE: &str = "needs_response";
pub(crate) const SUBMITTED: &str = "submitted";
pub(crate) const UNDER_REVIEW: &str = "under_review";

/// One chargeback, by the network's id (`cbk-1`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Chargeback {
    pub id: String,
    pub payment: String,
    pub order: String,
    pub buyer: String,
    pub supplier: String,
    /// The network's reason code (`13.1`), and the amount disputed.
    pub reason_code: String,
    pub amount_cents: u64,
    pub opened: u64,
    /// The tick by which evidence must reach the network.
    pub evidence_due: u64,
    /// `needs_response`, `submitted` (on its way to the network), `under_review`, then
    /// `won` or `lost` for the store.
    pub status: String,
    pub evidence: BTreeMap<String, String>,
    /// When the evidence was sent and by whom (`platform` for the automatic answer).
    pub submitted: u64,
    pub by: String,
    pub decided: u64,
    /// What the network said when it refused the evidence.
    pub refused: String,
}
impl Chargeback {
    pub fn open(&self) -> bool {
        !matches!(self.status.as_str(), "won" | "lost")
    }
    pub(crate) fn status_words(&self) -> &'static str {
        match self.status.as_str() {
            NEEDS_RESPONSE => "Waiting for the supplier's evidence",
            SUBMITTED => "Evidence sent to the card network",
            UNDER_REVIEW => "Under review by the card network",
            "won" => "Closed: the charge stands",
            "lost" => "Closed: the amount went back to the cardholder",
            _ => "Open",
        }
    }
    pub(crate) fn reason_words(&self) -> String {
        match cw_finance_rails::dispute_reason(&self.reason_code) {
            Some((name, _)) => format!("{name} ({})", self.reason_code),
            None => format!("Reason {}", self.reason_code),
        }
    }
    /// The evidence the network asks for with this reason.
    pub(crate) fn asked(&self) -> &'static [&'static str] {
        cw_finance_rails::dispute_reason(&self.reason_code).map_or(&[], |(_, keys)| keys)
    }
}
/// What a piece of evidence is called on the page.
fn key_words(key: &str) -> &'static str {
    match key {
        "receipt" => "Receipt or order confirmation",
        "customer_communication" => "Messages with the buyer",
        "duplicate_explanation" => "Why the two charges are separate",
        "shipping_tracking" => "Carrier and tracking number",
        "delivery_confirmation" => "Proof of delivery",
        "product_description" => "Description of the goods as sold",
        _ => "Evidence",
    }
}
fn post_json(url: String, body: &Value) -> HttpRequest {
    let mut r = HttpRequest::get(url);
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(body).unwrap_or_default();
    r
}

impl ShopState {
    /// Whether an order's money is frozen by a chargeback nobody has ruled on.
    pub fn charged_back(&self, order: &str) -> bool {
        self.chargebacks
            .values()
            .any(|c| c.order == order && c.open())
    }
    /// What the order itself shows for a chargeback's reason.
    fn order_facts(&self, c: &Chargeback) -> BTreeMap<String, String> {
        let mut facts = BTreeMap::new();
        let Some(o) = self.orders.get(&c.order) else {
            return facts;
        };
        if let Some(sh) = &o.trade.shipment {
            facts.insert(
                "shipping_tracking".to_owned(),
                format!("{} {}", sh.carrier, sh.tracking),
            );
            if sh.delivered > 0 {
                facts.insert(
                    "delivery_confirmation".to_owned(),
                    format!("Delivered {}", stamp(sh.delivered)),
                );
            }
        }
        facts.insert(
            "product_description".to_owned(),
            o.items
                .iter()
                .map(|i| format!("{} x {}", i.qty, i.title))
                .collect::<Vec<_>>()
                .join("; "),
        );
        facts.insert(
            "receipt".to_owned(),
            format!(
                "Order {} of {}, {} {}",
                o.id,
                stamp(o.tick),
                o.confirmation,
                money(o.grand_cents())
            ),
        );
        facts
    }
    /// The network tells its acquirer of a chargeback.
    pub(crate) fn chargeback_opened(
        &mut self,
        d: &Dispute,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) {
        let Some(p) = self.payments.get_mut(&d.acquirer_ref) else {
            return;
        };
        p.chargeback = NEEDS_RESPONSE.into();
        let (payment, order, buyer) = (p.id.clone(), p.order.clone(), p.payer.clone());
        let supplier = self
            .orders
            .get(&order)
            .map(|o| o.supplier.clone())
            .unwrap_or_default();
        let c = Chargeback {
            id: d.id.clone(),
            payment,
            order: order.clone(),
            buyer,
            supplier,
            reason_code: d.reason_code.clone(),
            amount_cents: d.amount_cents.max(0) as u64,
            opened: tick,
            evidence_due: d.evidence_due,
            status: NEEDS_RESPONSE.into(),
            ..Chargeback::default()
        };
        // The buyer took the case to their bank: the site's own dispute on the order ends.
        self.close_case(
            &order,
            "Closed: the buyer disputed the charge at their bank",
            0,
            tick,
        );
        if let Some(o) = self.orders.get_mut(&order) {
            o.note(
                tick,
                "platform",
                format!(
                    "Chargeback {} opened by the cardholder's bank for {}: {}. The order's \
                     payout is frozen until the card network rules",
                    c.id,
                    money(c.amount_cents),
                    c.reason_words()
                ),
            );
        }
        // A day before the deadline the site answers with what the order shows.
        effects.push(ServiceEffect::Schedule {
            delay_us: c.evidence_due.saturating_sub(DAY_US).saturating_sub(tick),
            token: format!("pay:cbauto:{}", c.id),
            data: Value::Null,
        });
        self.chargebacks.insert(c.id.clone(), c);
    }
    /// Sends evidence to the network: the order's own facts, and over them what the store
    /// wrote. `by` is the store's member, or `platform` for the automatic answer.
    pub(crate) fn answer_chargeback(
        &mut self,
        id: &str,
        by: &str,
        written: &BTreeMap<String, String>,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Chargeback, String> {
        let c = self.chargebacks.get(id).ok_or("unknown chargeback")?;
        if by != "platform" && !self.runs(by, &c.supplier) {
            return Err("unknown chargeback".into());
        }
        if c.status != NEEDS_RESPONSE {
            return Err("this chargeback is no longer waiting for evidence".into());
        }
        if tick > c.evidence_due {
            return Err("the deadline for evidence has passed".into());
        }
        let mut evidence = self.order_facts(c);
        for (key, value) in written {
            if !value.trim().is_empty() {
                evidence.insert(key.clone(), value.trim().to_owned());
            }
        }
        effects.push(ServiceEffect::Http {
            request: post_json(
                format!(
                    "http://{}/disputes/{}/evidence",
                    self.rails.cardnet.host, id
                ),
                &json!({"evidence": evidence}),
            ),
            reply_token: format!("pay:cbev:{id}"),
        });
        let (order, payment) = (c.order.clone(), c.payment.clone());
        let c = self.chargebacks.get_mut(id).ok_or("unknown chargeback")?;
        c.evidence = evidence;
        c.status = SUBMITTED.into();
        c.submitted = tick.max(1);
        c.by = by.to_owned();
        c.refused.clear();
        let c = c.clone();
        if let Some(p) = self.payments.get_mut(&payment) {
            p.chargeback = SUBMITTED.into();
        }
        if let Some(o) = self.orders.get_mut(&order) {
            o.note(
                tick,
                by,
                format!("Evidence sent to the card network for chargeback {id}"),
            );
        }
        Ok(c)
    }
    /// The network's answer to the evidence, and the timer for the automatic answer.
    pub(crate) fn chargeback_effect(
        &mut self,
        what: &str,
        id: &str,
        answer: Option<(bool, Value)>,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) {
        match (what, answer) {
            ("cbauto", _) => {
                // Nothing to do when the store answered, or the network already ruled.
                let _ = self.answer_chargeback(id, "platform", &BTreeMap::new(), tick, effects);
            }
            ("cbev", Some((ok, body))) => {
                let Some(c) = self.chargebacks.get_mut(id) else {
                    return;
                };
                if c.status != SUBMITTED {
                    return;
                }
                if ok {
                    c.status = UNDER_REVIEW.into();
                } else {
                    c.status = NEEDS_RESPONSE.into();
                    c.refused = body
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("the card network did not take the evidence")
                        .to_owned();
                }
                let (payment, status) = (c.payment.clone(), c.status.clone());
                if let Some(p) = self.payments.get_mut(&payment) {
                    p.chargeback = status;
                }
            }
            _ => {}
        }
    }
    /// The network's ruling.
    pub(crate) fn chargeback_decided(
        &mut self,
        d: &Dispute,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) {
        let lost = d.outcome == "lost";
        let known = self.chargebacks.get_mut(&d.id).map(|c| {
            c.status.clone_from(&d.outcome);
            c.decided = tick.max(1);
            c.order.clone()
        });
        let Some(p) = self.payments.get_mut(&d.acquirer_ref) else {
            return;
        };
        p.chargeback.clone_from(&d.outcome);
        let order = known.unwrap_or_else(|| p.order.clone());
        let mut back = 0;
        if lost {
            back =
                (d.amount_cents.max(0) as u64).min(p.amount_cents.saturating_sub(p.refunded_cents));
            p.refunded_cents += back;
            p.refunds.push(RefundLeg {
                amount_cents: back,
                tick,
                status: "done".into(),
                reference: d.id.clone(),
                why: "Chargeback".into(),
                ..RefundLeg::default()
            });
        }
        let paid_out = self
            .orders
            .get(&order)
            .is_some_and(|o| !o.trade.payout.status.is_empty());
        if lost && back > 0 && paid_out {
            // The store was paid before the cardholder's bank took the money back.
            self.claw_back(&order, back, tick);
        }
        let Some(o) = self.orders.get_mut(&order) else {
            return;
        };
        let line = if lost {
            format!(
                "Chargeback {} lost: {} went back to the cardholder and comes out of what \
                 the supplier is paid",
                d.id,
                money(back)
            )
        } else {
            format!("Chargeback {} won: the charge stands", d.id)
        };
        o.note(tick, "platform", line);
        // An order that was done and waiting only for the ruling is paid out now.
        if o.status == COMPLETED && !paid_out && !self.charged_back(&order) {
            self.pay_out(&order, tick, effects);
        }
    }
    /// The chargebacks an actor is a side of: as the cardholder, or as the store.
    pub(crate) fn chargebacks_of(&self, actor: &str) -> Vec<&Chargeback> {
        let mut v: Vec<&Chargeback> = self
            .chargebacks
            .values()
            .filter(|c| c.buyer == actor || self.runs(actor, &c.supplier))
            .collect();
        v.sort_by(|a, b| b.opened.cmp(&a.opened).then_with(|| a.id.cmp(&b.id)));
        v
    }
}

/// A `POST` of this module.
pub(crate) fn post(
    s: &mut ShopState,
    c: &ServiceContext,
    parts: &[&str],
    b: &Value,
    effects: &mut Vec<ServiceEffect>,
) -> Option<Posted> {
    let ["api", "chargebacks", id, "evidence"] = parts else {
        return None;
    };
    let written: BTreeMap<String, String> = [
        "receipt",
        "customer_communication",
        "duplicate_explanation",
        "shipping_tracking",
        "delivery_confirmation",
        "product_description",
    ]
    .iter()
    .map(|k| ((*k).to_owned(), web::text(b, k)))
    .collect();
    Some(
        s.answer_chargeback(id, &c.actor, &written, c.tick, effects)
            .map(|cb| {
                let next = (format!("/chargeback/{}", cb.id), Params::new());
                (json!(cb), next)
            }),
    )
}
/// A `GET` that answers with data.
pub(crate) fn get(
    s: &ShopState,
    c: &ServiceContext,
    parts: &[&str],
) -> Option<Result<HttpResponse>> {
    Some(match parts {
        ["api", "chargebacks"] => HttpResponse::json(200, &s.chargebacks_of(&c.actor)),
        ["api", "chargebacks", id] => {
            match s.chargebacks_of(&c.actor).into_iter().find(|x| x.id == *id) {
                Some(cb) => HttpResponse::json(200, cb),
                None => web::error(404, "unknown chargeback"),
            }
        }
        _ => return None,
    })
}
/// A page of this module.
pub(crate) fn page(view: &WView, parts: &[&str]) -> Option<Result<HttpResponse>> {
    Some(match parts {
        ["chargebacks"] => view.chargebacks(),
        ["chargeback", id] => view.chargeback(id),
        _ => return None,
    })
}

impl WView<'_> {
    fn chargebacks(&self) -> Result<HttpResponse> {
        let s = self.s;
        let mine = s.chargebacks_of(self.actor);
        let mut body = vec![
            el("h1").id("lead").class("lead").text("Chargebacks"),
            el("p").id("cb-about").class("fine").text(
                "A chargeback is a card payment its cardholder disputed at their own bank. \
                 The card network decides it; until then the order's payout is frozen.",
            ),
        ];
        if mine.is_empty() {
            body.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("No card payment of yours was charged back."),
            );
        }
        for c in mine {
            let id = format!("cb-{}", c.id);
            body.push(
                self.a(&id, &format!("/chargeback/{}", c.id))
                    .class("order")
                    .child(span("num").text(format!("Chargeback {}", c.id)))
                    .text(" ")
                    .child(span("status").id(format!("{id}-s")).text(c.status_words()))
                    .text(" ")
                    .child(span("with").id(format!("{id}-order")).text(format!(
                        "Order {} · {}",
                        c.order,
                        stamp(c.opened)
                    )))
                    .text(" ")
                    .child(
                        span("price")
                            .id(format!("{id}-amount"))
                            .text(money(c.amount_cents)),
                    ),
            );
        }
        self.desk("Chargebacks", "chargebacks", body)
    }
    fn chargeback(&self, id: &str) -> Result<HttpResponse> {
        let s = self.s;
        let Some(c) = s
            .chargebacks_of(self.actor)
            .into_iter()
            .find(|c| c.id == id)
        else {
            return web::error(404, "unknown chargeback");
        };
        let store = s.runs(self.actor, &c.supplier);
        let row = |id: &str, name: &str, value: String| {
            div("tr")
                .child(span("c").text(name))
                .child(span("c wide").id(id).text(value))
        };
        let mut body = vec![
            el("h1")
                .id("lead")
                .class("lead")
                .text(format!("Chargeback {}", c.id)),
            el("p")
                .id("cb-status")
                .class("status")
                .text(c.status_words()),
            div("table")
                .child(row("cb-reason", "Reason", c.reason_words()))
                .child(row("cb-amount", "Amount disputed", money(c.amount_cents)))
                .child(row("cb-opened", "Opened", stamp(c.opened)))
                .child(row("cb-due", "Evidence due", stamp(c.evidence_due))),
            self.lnk(
                "cb-order",
                &format!("/order/{}", c.order),
                format!("Order {}", c.order),
            )
            .class("btn"),
        ];
        if c.buyer == self.actor {
            body.push(self.lnk(
                "cb-payment",
                &format!("/payment/{}", c.payment),
                "The payment that was disputed",
            ));
        }
        body.push(
            el("p")
                .id("cb-what")
                .class("fine")
                .text(match (store, c.status.as_str()) {
                    (true, NEEDS_RESPONSE) => {
                        "The buyer's bank disputed this card payment. Answer with evidence before \
                 the deadline: the card network decides on what it is given, and a \
                 chargeback nobody answers is lost. A day before the deadline the site \
                 sends what the order shows if you have sent nothing."
                    }
                    (false, NEEDS_RESPONSE) => {
                        "You disputed this card payment at your bank. The supplier may answer with \
                 evidence, and the card network decides. The site's own dispute on this \
                 order is closed while the bank's runs."
                    }
                    (_, SUBMITTED | UNDER_REVIEW) => {
                        "The evidence is with the card network, which rules within a few business \
                 days."
                    }
                    (true, "won") => "The card network ruled for the store. The charge stands.",
                    (false, "won") => {
                        "The card network ruled for the supplier. The charge stands, and your bank \
                 takes back any credit it gave you meanwhile."
                    }
                    (true, _) => {
                        "The card network ruled for the cardholder. The amount went back to them \
                 and comes out of what the store is paid."
                    }
                    (false, _) => {
                        "The card network ruled for you. Your bank keeps the credit on your card."
                    }
                }),
        );
        if !c.refused.is_empty() {
            body.push(el("p").id("cb-refused").class("status").text(format!(
                "The card network did not take the evidence: {}",
                c.refused
            )));
        }
        if !c.evidence.is_empty() {
            body.push(el("h2").text(format!(
                "Evidence sent {} by {}",
                stamp(c.submitted),
                if c.by == "platform" {
                    "the site".to_owned()
                } else {
                    s.person(&c.by)
                }
            )));
            body.push(
                el("ul")
                    .class("payments")
                    .each(c.evidence.iter(), |(k, v)| {
                        el("li").child(
                            span("")
                                .id(format!("cbe-{k}"))
                                .text(format!("{}: {v}", key_words(k))),
                        )
                    }),
            );
        }
        if store && c.status == NEEDS_RESPONSE && self.tick <= c.evidence_due {
            let facts = s.order_facts(c);
            let mut answer = form(
                "evidence",
                format!("/api/chargebacks/{}/evidence", c.id),
                "post",
            )
            .class("stack");
            // What the reason asks for first, then whatever else the store wants to add.
            let mut keys: Vec<&str> = c.asked().to_vec();
            for extra in ["customer_communication", "receipt"] {
                if !keys.contains(&extra) {
                    keys.push(extra);
                }
            }
            for key in keys {
                let field = format!("ev-{key}");
                answer = answer
                    .child(label(
                        &field,
                        format!(
                            "{}{}",
                            key_words(key),
                            if c.asked().contains(&key) {
                                " (asked for)"
                            } else {
                                ""
                            }
                        ),
                    ))
                    .child(text_input(
                        &field,
                        key,
                        facts.get(key).map_or("", String::as_str),
                    ));
            }
            body.push(el("h2").text("Answer the chargeback"));
            body.push(answer.child(button("evidence-go", "Send the evidence").class("primary")));
        }
        self.desk(&format!("Chargeback {}", c.id), "chargebacks", body)
    }
    /// The chargebacks on one order, as its page lists them.
    pub(crate) fn chargeback_lines(&self, order: &str) -> Vec<Html> {
        let mine: Vec<&Chargeback> = self
            .s
            .chargebacks_of(self.actor)
            .into_iter()
            .filter(|c| c.order == order)
            .collect();
        mine.into_iter()
            .map(|c| {
                // A sentence with a link in it: it wraps on a phone, which a button would not.
                el("p").class("fine").child(self.lnk(
                    &format!("cbl-{}", c.id),
                    &format!("/chargeback/{}", c.id),
                    format!(
                        "Chargeback {} for {}: {}",
                        c.id,
                        money(c.amount_cents),
                        c.status_words()
                    ),
                ))
            })
            .collect()
    }
}
