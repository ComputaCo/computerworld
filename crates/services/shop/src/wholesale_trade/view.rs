//! The pages of an order's life, for the buyer and for the store.
//!
//! One order (`/order/<id>`): `lead`, `status`, `step`, `meta`, `it-0` (`-n`, `-q`, `-p`),
//! `discount`, `shipping`, `total`, `protect`; the terms `term-incoterm`, `term-method`,
//! `term-shipby`, `term-pay`, `term-req`, `term-dest`, `term-deliverby`, `term-change`; a
//! draft's `confirm`, `change` (`change-text`), `decline`, and the store's `revise`
//! (`revise-qty`, `-price`, `-incoterm`, `-method`, `-days`, `-shipping`, `-deposit`,
//! `-balance`, `-balance-days`, `-requirements`, `-destination`); paying: `pay`,
//! `pay-terms`, `pay-coupon-<id>`, `repay`, `pay-balance`; production: `prod-<n>`
//! (`-file`), `ready-line`, `production` (`production-stage`, `-note`, `-file`), `ready`;
//! inspection: `insp-status`, `insp-report`, `insp-pay`, `insp-cancel`, `insp-late`,
//! `inspect` and `inspect-<kind>`, `dispute-inspection`; shipping: `ship` (`ship-tracking`,
//! `ship-carrier`, `ship-method`), `handover`, `ship-wait`, `book-freight`, `freight-line`;
//! tracking: `trk-line`, `trk-<n>`, `trk-delivered`, `customs-status`, `customs-amount`,
//! `customs-hold`, `customs-doc` (`customs-doc-note`, `-file`), `customs-document`,
//! `pay-duties`; receipt: `receive`, `postpone`, `auto-confirm`, `received`; guarantees:
//! `cancel`, `cancel-why`, `compensation`, `compensation-why`, `claim`; a dispute:
//! `dispute` (`dispute-kind`, `-reason`, `-refund`, `-return`, `-note`, `-file`),
//! `dispute-after`, `dispute-reason-shown`, `case-status`, `case-ask`, `evi-<n>` (`-file`),
//! `prop-<id>`, `decision`, `accept-<id>`, `withdraw`, `escalate`, `return`
//! (`return-tracking`), `refund`, `propose` (`propose-refund`, `-return`, `-text`), `reject`
//! (`reject-note`, `-file`), `evidence` (`evidence-note`, `-file`), `case-<n>`; the review:
//! `review` (`review-stars`, `-service`, `-shipping`, `-title`, `-body`), `reviewed`,
//! `review-reply`, `review-closed`; `payout`; `pm-<payment>`; `order-chat`,
//! `order-inquiry`; `ev-<n>`.
//!
//! Refunds (`/refund/list.htm`): `rf-open`, `rf-refunded`, `rf-<order>` (an open case, or
//! an order refunded with no case), `rf-<order>-<n>` (a closed case), `refund-orders`.
//! Reviews: `rules`, `rv-pending`, `rv-reviewed`, `todo-<order>`, `done-<order>`.
//! Logistics: `lg-all` and `lg-<status>`, `lg-<id>` (`-s`, `-q`, `-ev-<n>`, `-order`),
//! `lgpay-<id>`, `lgcancel-<id>`, `lgrecv-<id>`, `quote` (`quote-origin`,
//! `quote-destination`, `quote-product`, `quote-weight`), `quoted`, `fq-<service>`
//! (`-service`, `-days`, `-price`), `book-<service>`, `quote-note`. Inspection
//! (`/inspection`): `kind-<key>`, `insp-<order>` (`-order`, `-s`), `inspect-<order>`.
use super::after::{cases, service, supplier_ships};
use super::*;
use crate::wholesale::{stamp, Dispute, Freight, AWAITING_QUOTE, FREIGHT, IN_DISPUTE, STATUSES};
use crate::wholesale_desk::status_slug;
use crate::wholesale_view::thousands;
use cw_service_common::html::{button, div, el, form, hidden, href, label, span, text_input, Html};

const LOGISTICS: &str = "/buyer/luyou/blg/buyer_market_list.htm";
const REVIEWS: &str = "/review/reviewList.htm";

/// Cents as a form field holds them: `12.50`.
fn plain(cents: u64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}
fn fine(id: &str, text: impl Into<String>) -> Html {
    el("p").id(id).class("fine").text(text)
}
/// A form that may carry a file.
fn upload(id: &str, action: String) -> Html {
    form(id, action, "post")
        .class("stack")
        .attr("enctype", "multipart/form-data")
}
fn file_field(id: &str, text: &str) -> [Html; 2] {
    [
        label(id, text),
        el("input").id(id).attr("type", "file").attr("name", "file"),
    ]
}
fn field(id: &str, name: &str, value: &str, text: &str) -> [Html; 2] {
    [label(id, text), text_input(id, name, value)]
}
fn size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}
/// `express`, `air`, `sea`: a service's name in an id.
fn service_slug(name: &str) -> String {
    name.split(' ')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

impl WView<'_> {
    fn step_url(o: &Order, step: &str) -> String {
        format!("/api/orders/{}/{step}", o.id)
    }
    fn file_link(&self, id: &str, o: &Order, key: &str, a: &Attachment) -> Html {
        self.lnk(
            id,
            &format!("/api/orders/{}/files/{key}", o.id),
            format!("Attached: {} ({})", a.name, size(a.size)),
        )
    }

    pub(crate) fn order(&self, id: &str) -> Result<HttpResponse> {
        let s = self.s;
        let Some(o) = s.order_for(self.actor, id) else {
            return web::error(404, "unknown order");
        };
        let buyer = o.buyer == self.actor;
        let mut body = self.order_head(o);
        body.extend(self.order_terms(o));
        body.extend(self.order_draft(o, buyer));
        body.extend(self.order_pay(o, buyer));
        body.extend(self.source_actions(o));
        body.extend(self.order_production(o, buyer));
        body.extend(self.order_inspected(o, buyer));
        body.extend(self.order_shipment(o, buyer));
        body.extend(self.order_guarantees(o, buyer));
        body.extend(self.order_dispute(o, buyer));
        body.extend(self.order_review(o, buyer));
        let pay = &o.trade.payout;
        if !buyer && !pay.status.is_empty() {
            body.push(el("h2").text("Payout"));
            body.push(el("p").id("payout").text(format!(
                "{} {} on {} · service fee {}{}",
                money(pay.amount_cents),
                if pay.status == "Sent" {
                    "sent to your bank account"
                } else {
                    "held until you name a bank account"
                },
                date(pay.tick),
                money(pay.fee_cents),
                if pay.clawback_cents > 0 {
                    format!(
                        " · {} owed back after a refund, {} of it taken back",
                        money(pay.clawback_cents),
                        money(pay.recovered_cents)
                    )
                } else {
                    String::new()
                }
            )));
        }
        body.extend(self.payments_of(&o.id));
        body.extend(self.chargeback_lines(&o.id));
        if buyer {
            body.push(
                self.lnk(
                    "order-chat",
                    &Self::chat_url(&o.supplier),
                    "Chat with supplier",
                )
                .class("btn"),
            );
        }
        if !o.inquiry.is_empty() {
            body.push(self.lnk(
                "order-inquiry",
                &format!("/rfq/{}", o.inquiry),
                "The request this order was quoted in",
            ));
        }
        body.push(el("h2").text("History"));
        body.push(Self::events(&o.events, |by| s.person(by)));
        self.desk(&format!("Order {}", o.id), "order", body)
    }

    fn order_head(&self, o: &Order) -> Vec<Html> {
        let s = self.s;
        vec![
            el("h1")
                .id("lead")
                .class("lead")
                .text(format!("Order {}", o.id)),
            el("p").id("status").class("status").text(o.status.as_str()),
            el("p").id("step").class("fine").text(s.step(o)),
            el("p").id("meta").class("fine").text(format!(
                "Placed {} · {} · Supplier: {} · Buyer: {}{}{}",
                stamp(o.tick),
                o.confirmation,
                self.supplier_name(&o.supplier),
                s.person(&o.buyer),
                if o.tracking.is_empty() {
                    String::new()
                } else {
                    format!(" · Tracking: {}", o.tracking)
                },
                if o.due > 0 && !o.repaid && o.status != CLOSED {
                    format!(" · Payment terms due {}", date(o.due))
                } else {
                    String::new()
                }
            )),
            div("receipt")
                .each(o.items.iter().enumerate(), |(n, i)| {
                    div("item")
                        .id(format!("it-{n}"))
                        // A line links its listing while this reader can open it.
                        .child(if s.listing_for(self.actor, &i.product).is_none() {
                            span("name").id(format!("it-{n}-n")).text(i.title.as_str())
                        } else {
                            self.lnk(
                                &format!("it-{n}-n"),
                                &Self::product_url(&i.product),
                                i.title.as_str(),
                            )
                            .class("name")
                        })
                        .child(span("qty").id(format!("it-{n}-q")).text(format!(
                            "{} × {}",
                            thousands(i.qty),
                            money(i.price_cents)
                        )))
                        .child(
                            span("price")
                                .id(format!("it-{n}-p"))
                                .text(money(i.price_cents * i.qty)),
                        )
                })
                .when(o.trade.shipping_cents > 0, |n| {
                    n.child(
                        div("item").child(
                            span("")
                                .id("shipping")
                                .text(format!("Shipping: {}", money(o.trade.shipping_cents))),
                        ),
                    )
                })
                .when(o.discount_cents > 0, |n| {
                    n.child(
                        div("item")
                            .id("discount")
                            .text(format!("Coupon: -{}", money(o.discount_cents))),
                    )
                })
                .child(
                    div("total")
                        .id("total")
                        .text(format!("Order total: {}", money(o.due_cents()))),
                ),
            el("p")
                .id("protect")
                .class("fine")
                .text(match o.status.as_str() {
                    TO_CONFIRM => "Nothing is owed until the buyer confirms the order.",
                    UNPAID => "Pay through the site to place the order under order protection.",
                    TO_SHIP => "Payment is held by the site until the buyer confirms receipt.",
                    TO_RECEIVE => "The supplier has shipped. Payment is released on receipt.",
                    IN_DISPUTE => {
                        "The order is in dispute. The two sides settle it, or the platform decides."
                    }
                    COMPLETED => "The buyer has the goods and the supplier was paid.",
                    _ if o.refunded > 0 => "The order was refunded and is closed.",
                    _ => "The order is closed.",
                }),
        ]
    }

    fn order_terms(&self, o: &Order) -> Vec<Html> {
        let t = &o.trade;
        let mut lines = Vec::new();
        if let Some((term, meaning, ..)) = INCOTERMS.iter().find(|(term, ..)| *term == t.incoterm) {
            lines.push(fine("term-incoterm", format!("{term} · {meaning}")));
        }
        if !t.ship_method.is_empty() {
            lines.push(fine(
                "term-method",
                format!(
                    "Shipping method: {} ({} days in transit)",
                    t.ship_method,
                    service(&t.ship_method).2
                ),
            ));
        }
        if t.ship_by > 0 {
            lines.push(fine("term-shipby", format!("Ship by {}", date(t.ship_by))));
        } else if t.ship_days > 0 {
            lines.push(fine(
                "term-shipby",
                format!("Ships within {} days of payment", t.ship_days),
            ));
        }
        if o.in_two_parts() {
            lines.push(fine(
                "term-pay",
                format!(
                    "Initial payment {}% ({}) · balance {} due {}",
                    t.deposit_percent,
                    money(o.initial_cents()),
                    money(o.balance_cents()),
                    if t.balance_due == AFTER_DELIVERY {
                        format!("within {} days of delivery", t.balance_days.max(1))
                    } else {
                        "before shipment".to_owned()
                    }
                ),
            ));
        } else if !lines.is_empty() {
            lines.push(fine(
                "term-pay",
                format!("Paid in one payment of {}", money(o.grand_cents())),
            ));
        }
        if !t.requirements.is_empty() {
            lines.push(fine(
                "term-req",
                format!("Requirements: {}", t.requirements),
            ));
        }
        if !t.destination.is_empty() {
            lines.push(fine("term-dest", format!("Destination: {}", t.destination)));
        }
        if t.deliver_by > 0 {
            lines.push(fine(
                "term-deliverby",
                format!("Delivery guaranteed by {}", date(t.deliver_by)),
            ));
        }
        if !t.change_request.is_empty() {
            lines.push(fine(
                "term-change",
                format!("Changes the buyer asked for: {}", t.change_request),
            ));
        }
        if !lines.is_empty() {
            lines.insert(0, el("h2").text("Terms"));
        }
        lines
    }

    fn order_draft(&self, o: &Order, buyer: bool) -> Vec<Html> {
        if o.status != TO_CONFIRM {
            return vec![];
        }
        let post = |name: &str, step: &str, text: &str| {
            self.act(name, &Self::step_url(o, step), &[], text)
        };
        // The side that did not write the draft answers it.
        let by_store = self.s.runs(&o.trade.drafted_by, &o.supplier);
        if buyer {
            if !by_store {
                return vec![fine(
                    "draft-wait",
                    "You submitted this order. The supplier confirms it or changes it first.",
                )];
            }
            return vec![
                post("confirm", "confirm", "Confirm the order"),
                form("change", Self::step_url(o, "change"), "post")
                    .class("stack")
                    .child(label("change-text", "Ask the supplier to change the draft"))
                    .child(text_input("change-text", "text", ""))
                    .child(button("change-go", "Request changes").class("ghost")),
                post("decline", "decline", "Decline the draft"),
            ];
        }
        let mut answer = Vec::new();
        if !by_store {
            answer.push(post("confirm", "confirm", "Confirm the order"));
            answer.push(post("decline", "decline", "Decline the order"));
        }
        let t = &o.trade;
        let item = o.items.first();
        answer.extend([
            el("h2").text("Change the draft"),
            form("revise", format!("/api/seller/orders/{}", o.id), "post")
                .class("stack")
                .children(field(
                    "revise-qty",
                    "qty",
                    &item.map_or(0, |i| i.qty).to_string(),
                    "Quantity",
                ))
                .children(field(
                    "revise-price",
                    "price",
                    &plain(item.map_or(0, |i| i.price_cents)),
                    "Unit price (USD)",
                ))
                .children(field(
                    "revise-incoterm",
                    "incoterm",
                    &t.incoterm,
                    "Trade term (EXW, FOB, CIF or DDP)",
                ))
                .children(field(
                    "revise-method",
                    "ship_method",
                    &t.ship_method,
                    "Shipping method (Express, Air freight or Sea freight)",
                ))
                .children(field(
                    "revise-days",
                    "ship_days",
                    &t.ship_days.to_string(),
                    "Days to ship after the first payment",
                ))
                .children(field(
                    "revise-shipping",
                    "shipping",
                    &plain(t.shipping_cents),
                    "Shipping charge (USD)",
                ))
                .children(field(
                    "revise-deposit",
                    "deposit_percent",
                    &t.deposit_percent.to_string(),
                    "Initial payment (percent)",
                ))
                .children(field(
                    "revise-balance",
                    "balance_due",
                    &t.balance_due,
                    "Balance due (before-shipment or after-delivery)",
                ))
                .children(field(
                    "revise-balance-days",
                    "balance_days",
                    &t.balance_days.to_string(),
                    "Days to pay the balance after delivery",
                ))
                .children(field(
                    "revise-requirements",
                    "requirements",
                    &t.requirements,
                    "Requirements",
                ))
                .children(field(
                    "revise-destination",
                    "destination",
                    &t.destination,
                    "Destination",
                ))
                .child(button("revise-go", "Update the draft").class("primary")),
        ]);
        answer
    }

    /// The lead's payment controls: the checkout, Pay Later, a coupon, a repayment and
    /// the balance.
    fn order_pay(&self, o: &Order, buyer: bool) -> Vec<Html> {
        let s = self.s;
        let mut body = Vec::new();
        if !buyer {
            return body;
        }
        if o.status == UNPAID {
            let account = s.accounts.get(self.actor).cloned().unwrap_or_default();
            body.push(self.go(
                "pay",
                "/payment/checkout",
                &[("order", o.id.as_str())],
                "Pay now",
            ));
            let open = s.payments.values().any(|p| p.order == o.id && p.open());
            if account.terms_limit_cents > 0 && !o.in_two_parts() && !open {
                body.push(
                    form("pay-terms", "/api/payments", "post")
                        .class("go")
                        .child(hidden("order", &o.id))
                        .child(hidden("method", "terms"))
                        .child(button("pay-terms-go", "Pay later on payment terms").class("ghost")),
                );
            }
            for (c, state) in s.wallet(self.actor, self.tick) {
                if state == "available"
                    && o.total_cents >= c.min_cents
                    && o.coupon.is_empty()
                    && !open
                {
                    body.push(
                        form(
                            &format!("pay-coupon-{}", c.id),
                            format!("/api/orders/{}/coupon", o.id),
                            "post",
                        )
                        .class("go")
                        .child(hidden("coupon", &c.id))
                        .child(
                            button(
                                &format!("pay-coupon-{}-go", c.id),
                                format!("Pay with coupon: {}", c.title),
                            )
                            .class("ghost"),
                        ),
                    );
                }
            }
        }
        if o.paid_with == "terms" && !o.repaid && o.status != CLOSED {
            body.push(self.go(
                "repay",
                "/payment/checkout",
                &[("order", o.id.as_str()), ("for", "repay")],
                "Repay now",
            ));
        }
        if o.status != UNPAID && s.installment(o).is_some() {
            body.push(self.go(
                "pay-balance",
                "/payment/checkout",
                &[("order", o.id.as_str())],
                "Pay the balance",
            ));
        }
        body
    }

    fn order_production(&self, o: &Order, buyer: bool) -> Vec<Html> {
        let s = self.s;
        let t = &o.trade;
        let posting = !buyer && o.status == TO_SHIP;
        if t.production.is_empty() && !posting {
            return vec![];
        }
        let mut body = vec![el("h2").text("Production")];
        if t.production.is_empty() {
            body.push(fine("prod-none", "No production update yet."));
        } else {
            body.push(
                el("ol")
                    .class("events")
                    .each(t.production.iter().enumerate(), |(n, u)| {
                        el("li")
                            .child(span("").id(format!("prod-{n}")).text(format!(
                                "{} · {}{} · {}",
                                stamp(u.tick),
                                u.stage,
                                if u.note.is_empty() {
                                    String::new()
                                } else {
                                    format!(": {}", u.note)
                                },
                                s.person(&u.by)
                            )))
                            .when(u.attachment.is_some(), |li| {
                                let a = u.attachment.as_ref().expect("checked");
                                li.text(" ").child(self.file_link(
                                    &format!("prod-{n}-file"),
                                    o,
                                    &format!("p{n}"),
                                    a,
                                ))
                            })
                    }),
            );
        }
        if t.ready > 0 {
            body.push(fine(
                "ready-line",
                format!("Ready to ship since {}", date(t.ready)),
            ));
        }
        if posting {
            let last = t
                .production
                .last()
                .and_then(|u| PRODUCTION_STAGES.iter().position(|st| *st == u.stage));
            let next = last.map_or(0, |at| (at + 1).min(PRODUCTION_STAGES.len() - 1));
            body.push(
                upload("production", Self::step_url(o, "production"))
                    .children(field(
                        "production-stage",
                        "stage",
                        PRODUCTION_STAGES[next],
                        &format!("Stage ({})", PRODUCTION_STAGES.join(", ")),
                    ))
                    .children(field("production-note", "note", "", "Note for the buyer"))
                    .children(file_field("production-file", "Photo or document"))
                    .child(button("production-go", "Post the update").class("primary")),
            );
            if t.ready == 0 {
                body.push(self.act(
                    "ready",
                    &Self::step_url(o, "production"),
                    &[("stage", "Ready to ship")],
                    "Mark as ready to ship",
                ));
            }
        }
        body
    }

    fn order_inspected(&self, o: &Order, buyer: bool) -> Vec<Html> {
        let s = self.s;
        let t = &o.trade;
        let live = t
            .inspection
            .as_ref()
            .is_some_and(|i| i.status == "Requested" || i.status == "Scheduled");
        let may_order = buyer && o.status == TO_SHIP && !live;
        if t.inspection.is_none() && !may_order {
            return vec![];
        }
        let mut body = vec![el("h2").text("Inspection")];
        if let Some(i) = &t.inspection {
            body.push(el("p").id("insp-status").text(format!(
                "{} · {} · fee {}{}",
                i.kind,
                i.status,
                money(i.fee_cents),
                match i.status.as_str() {
                    "Requested" => format!(" · ordered {}; to be paid", date(i.requested)),
                    "Scheduled" => {
                        format!(
                            " · report by {} from {}",
                            date(i.scheduled_for),
                            i.inspector
                        )
                    }
                    _ if i.reported > 0 => format!(" · reported {}", date(i.reported)),
                    _ => String::new(),
                }
            )));
            if !i.report.is_empty() {
                body.push(fine("insp-report", format!("Report: {}", i.report)));
            }
            if buyer && i.status == "Requested" {
                body.push(self.go(
                    "insp-pay",
                    "/payment/checkout",
                    &[("order", o.id.as_str()), ("for", "inspection")],
                    "Pay the inspection fee",
                ));
                let paying = s
                    .payments
                    .values()
                    .any(|p| p.order == o.id && p.purpose == "inspection" && p.open());
                if !paying {
                    body.push(self.act(
                        "insp-cancel",
                        &Self::step_url(o, "inspect-cancel"),
                        &[],
                        "Withdraw the inspection order",
                    ));
                }
            }
            if buyer && i.status == "Failed" && o.status != IN_DISPUTE && s.disputable(o, self.tick)
            {
                body.push(self.act(
                    "dispute-inspection",
                    &Self::step_url(o, "dispute"),
                    &[
                        ("kind", "Product quality"),
                        ("reason", "The inspection report failed."),
                        ("inspection", "yes"),
                    ],
                    "Open a dispute with the inspection report",
                ));
            }
        }
        if may_order {
            if t.ship_by > 0 && self.tick + 7 * DAY_US > t.ship_by {
                body.push(fine(
                    "insp-late",
                    "An inspection is ordered at least 7 days before the ship-by date.",
                ));
            } else {
                for (key, name, fee, _) in INSPECTIONS {
                    let id = if *key == "standard" {
                        "inspect".to_owned()
                    } else {
                        format!("inspect-{key}")
                    };
                    body.push(self.act(
                        &id,
                        &Self::step_url(o, "inspect"),
                        &[("kind", key)],
                        &format!("Order {name} ({})", money(*fee)),
                    ));
                }
            }
        }
        body
    }

    fn order_shipment(&self, o: &Order, buyer: bool) -> Vec<Html> {
        let s = self.s;
        let t = &o.trade;
        let mut body = Vec::new();
        let ships = supplier_ships(&t.incoterm);
        if o.status == TO_SHIP && !buyer {
            body.push(el("h2").text("Shipping"));
            if s.balance_before_shipment(o) {
                body.push(fine(
                    "ship-wait",
                    if t.ready == 0 {
                        "The buyer pays the balance before the order ships: mark the order as \
                         ready to ship to ask for it."
                    } else {
                        "Waiting for the buyer to pay the balance before the order ships."
                    },
                ));
            } else if t.inspection.as_ref().map(|i| i.status.as_str()) == Some("Scheduled") {
                body.push(fine("ship-wait", "Waiting for the inspection report."));
            } else if ships {
                let method = if t.ship_method.is_empty() {
                    "Express"
                } else {
                    t.ship_method.as_str()
                };
                body.push(
                    form("ship", Self::step_url(o, "ship"), "post")
                        .class("stack")
                        .children(field("ship-tracking", "tracking", "", "Tracking number"))
                        .children(field(
                            "ship-carrier",
                            "carrier",
                            service(method).3,
                            "Carrier",
                        ))
                        .children(field(
                            "ship-method",
                            "method",
                            method,
                            "Shipping method (Express, Air freight or Sea freight)",
                        ))
                        .child(button("ship-go", "Ship now").class("primary")),
                );
            } else if let Some(f) = s.forwarder_for(&o.id) {
                body.push(self.act(
                    "handover",
                    &Self::step_url(o, "ship"),
                    &[],
                    &format!("Hand the goods over to {}", f.forwarder),
                ));
            } else {
                body.push(fine(
                    "ship-wait",
                    format!(
                        "The buyer arranges the freight on {}: waiting for the buyer to book and \
                         pay a forwarder.",
                        t.incoterm
                    ),
                ));
            }
        }
        if o.status == TO_SHIP && buyer && !ships {
            body.push(el("h2").text("Freight"));
            match s.freight_booked(&o.id) {
                Some(f) => body.push(self.lnk(
                    "freight-line",
                    LOGISTICS,
                    format!("Freight order {} with {}: {}", f.id, f.forwarder, f.status),
                )),
                None => body.push(
                    self.lnk(
                        "book-freight",
                        &href(LOGISTICS, &[("order", o.id.as_str())]),
                        "Arrange the freight for this order",
                    )
                    .class("btn"),
                ),
            }
        }
        let Some(sh) = &t.shipment else {
            if o.status == TO_RECEIVE && buyer && t.received == 0 {
                body.push(self.act(
                    "receive",
                    &Self::step_url(o, "receive"),
                    &[],
                    "Confirm receipt",
                ));
            }
            return body;
        };
        body.push(el("h2").text("Shipment"));
        body.push(el("p").id("trk-line").text(format!(
            "{} · {} · tracking {} · shipped {} · expected {}",
            sh.carrier,
            sh.method,
            sh.tracking,
            date(sh.shipped),
            date(sh.eta)
        )));
        body.push(
            el("ol")
                .class("events")
                .each(sh.events.iter().enumerate(), |(n, e)| {
                    el("li").child(span("").id(format!("trk-{n}")).text(format!(
                        "{} · {} · {}",
                        stamp(e.tick),
                        e.place,
                        e.what
                    )))
                }),
        );
        if sh.delivered > 0 {
            body.push(fine(
                "trk-delivered",
                format!("Delivered {}", stamp(sh.delivered)),
            ));
        }
        let c = &sh.customs;
        if !c.status.is_empty() || c.document.is_some() {
            body.push(el("h2").text("Customs"));
            if !c.status.is_empty() {
                body.push(el("p").id("customs-status").text(format!(
                    "{}{}",
                    c.status,
                    if c.entry.is_empty() {
                        String::new()
                    } else {
                        format!(" · entry {}", c.entry)
                    }
                )));
            }
            if c.duty_cents + c.tax_cents > 0 {
                body.push(fine(
                    "customs-amount",
                    format!(
                        "Duty {} + taxes {} = {}, paid by the {}",
                        money(c.duty_cents),
                        money(c.tax_cents),
                        money(c.duty_cents + c.tax_cents),
                        if c.payer == "buyer" {
                            "buyer"
                        } else {
                            "supplier"
                        }
                    ),
                ));
            }
            if let Some(a) = &c.document {
                body.push(self.file_link("customs-document", o, "c", a));
            }
            if c.status == "Held" {
                body.push(fine(
                    "customs-hold",
                    format!("Held at customs: {}", c.hold_reason),
                ));
                if buyer {
                    body.push(
                        upload("customs-doc", Self::step_url(o, "customs-document"))
                            .children(field(
                                "customs-doc-note",
                                "note",
                                "",
                                "What you are sending customs",
                            ))
                            .children(file_field("customs-doc-file", "The document"))
                            .child(button("customs-doc-go", "Send the document").class("primary")),
                    );
                }
            }
            if c.status == "Duties due" && c.payer == "buyer" && buyer {
                body.push(self.go(
                    "pay-duties",
                    "/payment/checkout",
                    &[("order", o.id.as_str()), ("for", "duties")],
                    "Pay duties and taxes",
                ));
            }
        }
        if o.status == TO_RECEIVE && t.received == 0 {
            let blocked = matches!(c.status.as_str(), "Duties due" | "Held");
            if buyer && !blocked {
                body.push(self.act(
                    "receive",
                    &Self::step_url(o, "receive"),
                    &[],
                    "Confirm receipt",
                ));
            }
            if t.auto_confirm > 0 {
                body.push(fine(
                    "auto-confirm",
                    format!(
                        "Receipt is confirmed automatically on {}.",
                        date(t.auto_confirm)
                    ),
                ));
                let side = if buyer { "buyer" } else { "supplier" };
                if !t.extended.iter().any(|x| x == side) {
                    body.push(self.act(
                        "postpone",
                        &Self::step_url(o, "postpone"),
                        &[],
                        "Postpone the automatic confirmation by 15 days",
                    ));
                }
            }
        } else if t.received > 0 {
            body.push(fine(
                "received",
                format!("Receipt confirmed {}", date(t.received)),
            ));
        }
        body
    }

    fn order_guarantees(&self, o: &Order, buyer: bool) -> Vec<Html> {
        let s = self.s;
        let t = &o.trade;
        let mut body = Vec::new();
        if buyer {
            match s.cancellable(o, self.tick) {
                Some("late-shipment") => {
                    body.push(self.act(
                        "cancel",
                        &Self::step_url(o, "cancel"),
                        &[],
                        "Cancel the order for a full refund",
                    ));
                    body.push(fine(
                        "cancel-why",
                        format!(
                            "The order was not shipped by {}: you may cancel it and are refunded \
                             in full.",
                            date(t.ship_by)
                        ),
                    ));
                }
                Some(_) => {
                    body.push(self.act(
                        "cancel",
                        &Self::step_url(o, "cancel"),
                        &[],
                        "Cancel the order for a full refund",
                    ));
                    body.push(fine(
                        "cancel-why",
                        format!(
                            "You may cancel without a reason until {}, 2 hours after payment.",
                            stamp(o.paid + 2 * cw_service_common::civil::HOUR_US)
                        ),
                    ));
                }
                None => {}
            }
            if s.compensable(o, self.tick).is_ok() {
                body.push(self.act(
                    "compensation",
                    &Self::step_url(o, "compensation"),
                    &[],
                    "Apply for compensation",
                ));
                body.push(fine(
                    "compensation-why",
                    format!(
                        "Delivery was guaranteed by {}: 10% of the order value, up to $100.00, as \
                         a coupon valid 90 days.",
                        date(t.deliver_by)
                    ),
                ));
            }
        }
        if let Some(claim) = &t.claim {
            body.push(fine(
                "claim",
                if claim.kind == "late-delivery" {
                    format!(
                        "Compensation for late delivery ({} late): a coupon of {} · {}",
                        crate::view::count(claim.days_late as usize, "day"),
                        money(claim.amount_cents),
                        claim.status
                    )
                } else {
                    format!(
                        "Cancelled for late shipment ({} late): {} refunded",
                        crate::view::count(claim.days_late as usize, "day"),
                        money(claim.amount_cents)
                    )
                },
            ));
        }
        body
    }

    fn case_line(d: &Dispute, held: u64) -> String {
        let asked = if d.requested_cents == 0 || d.requested_cents >= held {
            "the whole order".to_owned()
        } else {
            money(d.requested_cents)
        };
        format!(
            "{}Refund asked: {asked}{}",
            if d.kind.is_empty() {
                String::new()
            } else {
                format!("{} · ", d.kind)
            },
            if d.return_goods {
                " · the goods go back"
            } else {
                ""
            }
        )
    }

    fn order_dispute(&self, o: &Order, buyer: bool) -> Vec<Html> {
        let s = self.s;
        let t = &o.trade;
        let tick = self.tick;
        let mut body = Vec::new();
        let post = |name: &str, step: &str, text: &str| {
            self.act(name, &Self::step_url(o, step), &[], text)
        };
        if let Some(d) = o.dispute.as_ref().filter(|_| o.status == IN_DISPUTE) {
            let case = t.cases.len() + 1;
            let negotiating = d.status.is_empty() || d.status == "Negotiating";
            let evidence_open =
                negotiating || d.status == "Escalated" && tick < d.escalated + 3 * DAY_US;
            body.push(el("h2").text("Dispute"));
            body.push(
                el("p")
                    .id("dispute-reason-shown")
                    .class("status")
                    .text(format!(
                        "Dispute opened {} by {}: {}",
                        date(d.tick),
                        s.person(&d.by),
                        d.reason
                    )),
            );
            body.push(el("p").id("case-status").text(match d.status.as_str() {
                "Escalated" => format!(
                    "Escalated to the platform · evidence until {} · decision by {}",
                    date(d.escalated + 3 * DAY_US),
                    date(d.decide_at)
                ),
                "Awaiting return" if d.return_tracking.is_empty() => format!(
                    "Awaiting return · the buyer sends the goods back by {} and is then refunded \
                     {}",
                    date(d.return_by),
                    money(d.refund_cents)
                ),
                "Awaiting return" => format!(
                    "Awaiting return · sent back, tracking {}",
                    d.return_tracking
                ),
                _ if d.respond_by == 0 => "Negotiating".to_owned(),
                _ if d.answered() => format!(
                    "Negotiating · goes to the platform on {} without an agreement",
                    date(d.respond_by)
                ),
                _ => format!(
                    "Negotiating · the supplier answers by {}",
                    date(d.respond_by)
                ),
            }));
            body.push(fine("case-ask", Self::case_line(d, s.refundable(&o.id))));
            if !d.evidence.is_empty() {
                body.push(el("ol").class("events").each(
                    d.evidence.iter().enumerate(),
                    |(n, e)| {
                        el("li")
                            .child(span("").id(format!("evi-{n}")).text(format!(
                                "{} · {}: {} · {}",
                                stamp(e.tick),
                                if e.side == "supplier" {
                                    "Supplier's evidence"
                                } else {
                                    "Buyer's evidence"
                                },
                                if e.note.is_empty() { "a file" } else { &e.note },
                                s.person(&e.by)
                            )))
                            .when(e.file.is_some(), |li| {
                                let a = e.file.as_ref().expect("checked");
                                li.text(" ").child(self.file_link(
                                    &format!("evi-{n}-file"),
                                    o,
                                    &format!("e{case}-{n}"),
                                    a,
                                ))
                            })
                    },
                ));
            }
            for p in &d.proposals {
                body.push(fine(
                    &format!("prop-{}", p.id),
                    if p.refund_cents == 0 {
                        format!(
                            "{} · The supplier rejected the request: {} · {}",
                            stamp(p.tick),
                            p.text,
                            p.state
                        )
                    } else {
                        format!(
                            "{} · The supplier offers {}{}{} · {}",
                            stamp(p.tick),
                            money(p.refund_cents),
                            if p.return_goods {
                                " for the goods sent back"
                            } else {
                                ""
                            },
                            if p.text.is_empty() {
                                String::new()
                            } else {
                                format!(": {}", p.text)
                            },
                            p.state
                        )
                    },
                ));
            }
            if let Some(ruled) = d.decision.as_ref().filter(|r| r.tick > 0) {
                body.push(el("p").id("decision").text(format!(
                    "The platform decided {}: {}",
                    date(ruled.tick),
                    ruled.text
                )));
            }
            let may_escalate = negotiating && tick >= d.tick + 3 * DAY_US;
            if buyer {
                if negotiating {
                    for p in d
                        .proposals
                        .iter()
                        .filter(|p| p.state == "Open" && p.refund_cents > 0)
                    {
                        body.push(self.act(
                            &format!("accept-{}", p.id),
                            &Self::step_url(o, "accept"),
                            &[("proposal", p.id.as_str())],
                            &format!("Accept the offer of {}", money(p.refund_cents)),
                        ));
                    }
                }
                if d.status == "Awaiting return" && d.return_tracking.is_empty() {
                    body.push(
                        form("return", Self::step_url(o, "return"), "post")
                            .class("stack")
                            .children(field(
                                "return-tracking",
                                "tracking",
                                "",
                                "Tracking number of the return",
                            ))
                            .child(button("return-go", "The goods are sent back").class("primary")),
                    );
                }
                if d.status != "Awaiting return" || d.return_tracking.is_empty() {
                    body.push(post("withdraw", "withdraw", "Withdraw the dispute"));
                }
                if may_escalate || negotiating && d.answered() {
                    body.push(post("escalate", "escalate", "Escalate to the platform"));
                }
            } else {
                if d.status != "Awaiting return" {
                    body.push(post("refund", "refund", "Accept the request and refund"));
                }
                if negotiating {
                    body.push(
                        form("propose", Self::step_url(o, "propose"), "post")
                            .class("stack")
                            .children(field(
                                "propose-refund",
                                "refund",
                                "",
                                "Refund you offer (USD)",
                            ))
                            .children(field(
                                "propose-return",
                                "return_goods",
                                "no",
                                "The buyer sends the goods back (yes or no)",
                            ))
                            .children(field("propose-text", "text", "", "Message to the buyer"))
                            .child(button("propose-go", "Offer this refund").class("ghost")),
                    );
                    body.push(
                        upload("reject", Self::step_url(o, "reject"))
                            .children(field(
                                "reject-note",
                                "note",
                                "",
                                "Why you reject the request",
                            ))
                            .children(file_field("reject-file", "Evidence for the rejection"))
                            .child(button("reject-go", "Reject with evidence").class("ghost")),
                    );
                }
                if may_escalate {
                    body.push(post("escalate", "escalate", "Escalate to the platform"));
                }
            }
            if evidence_open {
                body.push(
                    upload("evidence", Self::step_url(o, "evidence"))
                        .children(field(
                            "evidence-note",
                            "note",
                            "",
                            "Evidence: what it shows",
                        ))
                        .children(file_field("evidence-file", "Evidence file"))
                        .child(button("evidence-go", "Add evidence").class("ghost")),
                );
            }
        } else if buyer && s.disputable(o, tick) {
            let held = s.refundable(&o.id);
            body.push(el("h2").text("Open a dispute"));
            if !t.payout.status.is_empty() {
                body.push(fine(
                    "dispute-after",
                    "The supplier was already paid for this order: a refund is taken back from \
                     the supplier.",
                ));
            }
            body.push(
                upload("dispute", Self::step_url(o, "dispute"))
                    .children(field(
                        "dispute-kind",
                        "kind",
                        "Product quality",
                        &format!("Problem ({})", DISPUTE_KINDS.join(", ")),
                    ))
                    .children(field(
                        "dispute-reason",
                        "reason",
                        "",
                        "What is wrong with this order?",
                    ))
                    .children(field(
                        "dispute-refund",
                        "refund",
                        &if held > 0 { plain(held) } else { String::new() },
                        "Refund you ask for (USD)",
                    ))
                    .children(field(
                        "dispute-return",
                        "return_goods",
                        "no",
                        "Send the goods back (yes or no)",
                    ))
                    .children(field("dispute-note", "note", "", "Evidence: what it shows"))
                    .children(file_field("dispute-file", "Evidence file for the dispute"))
                    .child(button("dispute-go", "Open a dispute").class("ghost")),
            );
        }
        if !t.cases.is_empty() {
            body.push(el("h2").text("Closed disputes"));
            for (n, d) in t.cases.iter().enumerate() {
                body.push(fine(
                    &format!("case-{}", n + 1),
                    format!(
                        "{} · {}{} · {} · refunded {}",
                        date(d.tick),
                        if d.kind.is_empty() {
                            String::new()
                        } else {
                            format!("{}: ", d.kind)
                        },
                        d.reason,
                        d.outcome,
                        money(d.refund_cents)
                    ),
                ));
            }
        }
        body
    }

    fn order_review(&self, o: &Order, buyer: bool) -> Vec<Html> {
        let s = self.s;
        let mut body = Vec::new();
        if o.status != COMPLETED {
            return body;
        }
        if let Some(r) = s.review_of(o).filter(|_| o.reviewed) {
            let stars = |n: u64| {
                if n == 0 {
                    "not rated".to_owned()
                } else {
                    format!("{n}★")
                }
            };
            body.push(el("h2").text("Review"));
            body.push(el("p").id("reviewed").text(format!(
                "Product {} · supplier service {} · shipment {} · {}{}",
                stars(r.stars),
                stars(r.service_stars),
                stars(r.shipping_stars),
                r.title,
                if r.body.is_empty() {
                    String::new()
                } else {
                    format!(": {}", r.body)
                }
            )));
            if !r.reply.is_empty() {
                body.push(fine(
                    "review-reply",
                    format!("Supplier's reply: {}", r.reply),
                ));
            }
        } else if buyer && s.reviewable(o, self.tick) {
            body.push(el("h2").text("Review this order"));
            body.push(
                form("review", Self::step_url(o, "review"), "post")
                    .class("stack")
                    .children(field("review-stars", "stars", "5", "Product (1 to 5)"))
                    .children(field(
                        "review-service",
                        "service_stars",
                        "5",
                        "Supplier service (1 to 5)",
                    ))
                    .children(field(
                        "review-shipping",
                        "shipping_stars",
                        "5",
                        "Shipment (1 to 5)",
                    ))
                    .children(field("review-title", "title", "", "Headline"))
                    .children(field("review-body", "body", "", "Your review"))
                    .child(button("review-go", "Submit review").class("primary")),
            );
        } else if buyer && !o.reviewed {
            body.push(fine(
                "review-closed",
                "The 90 days to review this order have passed.",
            ));
        }
        body
    }

    // ---- refunds and after-sales -----------------------------------------------------
    pub(crate) fn refunds(&self) -> Result<HttpResponse> {
        let s = self.s;
        let refunded = self.q("show") == "refunded";
        let all = cases(s, self.actor);
        let tabs = vec![
            (
                "rf-open".to_owned(),
                "/refund/list.htm".to_owned(),
                "In dispute".to_owned(),
            ),
            (
                "rf-refunded".to_owned(),
                "/refund/list.htm?show=refunded".to_owned(),
                "Closed & refunded".to_owned(),
            ),
        ];
        let mut body = vec![
            el("h1")
                .id("lead")
                .class("lead")
                .text("Refunds & after-sales"),
            self.tabs(
                "tabs",
                &tabs,
                if refunded { "rf-refunded" } else { "rf-open" },
            ),
            el("p").class("fine").text(
                "To file a trade dispute, open a paid order and say what is wrong with it. A \
                 dispute can be opened until 30 days after receipt is confirmed.",
            ),
        ];
        let mut rows = Vec::new();
        for (o, n, d) in &all {
            let open = d.status != "Resolved";
            if open == refunded {
                continue;
            }
            let held = s.refundable(&o.id);
            let (id, line) = if open {
                (
                    format!("rf-{}", o.id),
                    format!(
                        "Order {} · {} · {} · {}",
                        o.id,
                        if d.status.is_empty() {
                            "In dispute"
                        } else {
                            d.status.as_str()
                        },
                        Self::case_line(d, held),
                        d.reason
                    ),
                )
            } else {
                (
                    format!("rf-{}-{n}", o.id),
                    format!(
                        "Order {} · {} · refunded {} · {}",
                        o.id,
                        d.outcome,
                        money(d.refund_cents),
                        d.reason
                    ),
                )
            };
            rows.push(
                self.lnk(&id, &format!("/order/{}", o.id), line)
                    .class("order"),
            );
        }
        if refunded {
            // Orders refunded with no dispute: a cancellation, or one a world closed.
            for o in s.orders.values().filter(|o| {
                (o.buyer == self.actor || s.runs(self.actor, &o.supplier))
                    && o.status == CLOSED
                    && o.refunded > 0
                    && o.trade.cases.is_empty()
            }) {
                let back = match s.refunded_for(&o.id) {
                    0 => o.due_cents(),
                    sent => sent,
                };
                rows.push(
                    self.lnk(
                        &format!("rf-{}", o.id),
                        &format!("/order/{}", o.id),
                        format!(
                            "Order {} · Closed · refunded {} on {}",
                            o.id,
                            money(back),
                            date(o.refunded)
                        ),
                    )
                    .class("order"),
                );
            }
        }
        if rows.is_empty() {
            body.push(el("p").id("empty").class("empty").text(if refunded {
                "No closed cases or refunded orders"
            } else {
                "No orders in dispute"
            }));
            body.push(self.lnk("refund-orders", "/order/list.htm?f=paid", "See your orders"));
        }
        body.extend(rows);
        self.desk("Refunds & after-sales", "refunds", body)
    }

    // ---- reviews ---------------------------------------------------------------------
    pub(crate) fn reviews(&self) -> Result<HttpResponse> {
        let s = self.s;
        let reviewed = self.q("show") == "reviewed";
        let todo = s.to_review(self.actor, self.tick);
        let done: Vec<&Order> = s
            .trade_orders(self.actor, false)
            .into_iter()
            .filter(|o| o.reviewed)
            .collect();
        let tabs = vec![
            (
                "rv-pending".to_owned(),
                REVIEWS.to_owned(),
                format!("Pending reviews ({})", todo.len()),
            ),
            (
                "rv-reviewed".to_owned(),
                format!("{REVIEWS}?show=reviewed"),
                format!("Reviewed ({})", done.len()),
            ),
        ];
        let mut body = vec![
            el("h1").id("lead").class("lead").text("My reviews"),
            self.lnk("rules", "/info/rating-rules", "Rating Rules"),
            self.tabs(
                "tabs",
                &tabs,
                if reviewed {
                    "rv-reviewed"
                } else {
                    "rv-pending"
                },
            ),
        ];
        let list = if reviewed { &done } else { &todo };
        if list.is_empty() {
            body.push(el("p").id("empty").class("empty").text(if reviewed {
                "No reviews yet"
            } else {
                "No pending reviews"
            }));
        }
        for o in list {
            let title = o.items.first().map_or("", |i| i.title.as_str());
            let state = match s.review_of(o).filter(|_| reviewed) {
                Some(r) => format!(
                    "product {}★{}{}",
                    r.stars,
                    if r.service_stars > 0 {
                        format!(", service {}★", r.service_stars)
                    } else {
                        String::new()
                    },
                    if r.shipping_stars > 0 {
                        format!(", shipment {}★", r.shipping_stars)
                    } else {
                        String::new()
                    }
                ),
                None if reviewed => "reviewed".to_owned(),
                None => "write a review".to_owned(),
            };
            body.push(
                self.lnk(
                    &format!("{}-{}", if reviewed { "done" } else { "todo" }, o.id),
                    &format!("/order/{}", o.id),
                    format!("Order {} · {title} · {state}", o.id),
                )
                .class("order"),
            );
        }
        body.push(el("p").class("fine").text(
            "A review belongs to a completed order, is written within 90 days of its completion \
             and rates the product, the supplier's service and the shipment. It shows on the \
             listing with your account's name. The supplier can answer it.",
        ));
        self.desk("My reviews", "reviews", body)
    }

    // ---- logistics -------------------------------------------------------------------
    fn freight_row(&self, f: &Freight) -> Html {
        let id = format!("lg-{}", f.id);
        let mut actions =
            span("c acts").child(span("status").id(format!("{id}-s")).text(f.status.as_str()));
        if f.status == UNPAID {
            actions = actions.child(self.go(
                &format!("lgpay-{}", f.id),
                "/payment/checkout",
                &[("freight", f.id.as_str())],
                &format!("Pay freight order {}", f.id),
            ));
        }
        if f.status == UNPAID || f.status == AWAITING_QUOTE {
            actions = actions.child(self.act(
                &format!("lgcancel-{}", f.id),
                &format!("/api/freight/{}/cancel", f.id),
                &[],
                &format!("Cancel freight order {}", f.id),
            ));
        }
        if f.status == TO_RECEIVE && f.order.is_empty() {
            actions = actions.child(self.act(
                &format!("lgrecv-{}", f.id),
                &format!("/api/freight/{}/receive", f.id),
                &[],
                &format!("Confirm receipt of {}", f.id),
            ));
        }
        if !f.order.is_empty() {
            actions = actions.text(" ").child(self.lnk(
                &format!("{id}-order"),
                &format!("/order/{}", f.order),
                format!("Order {}", f.order),
            ));
        }
        div("tr")
            .id(id.as_str())
            .child(span("c wide").text(format!("{} · {}", f.service, f.forwarder)))
            .text(" ")
            .child(span("c wide").text(format!("{} to {}", f.origin, f.destination)))
            .text(" ")
            .child(span("c wide").text(format!("{} · {} kg", f.product, f.weight_kg)))
            .text(" ")
            .child(span("c").id(format!("{id}-q")).text(if f.quote_cents == 0 {
                "Not quoted yet".to_owned()
            } else {
                money(f.quote_cents)
            }))
            .text(" ")
            .child(actions)
            .child(
                el("ol")
                    .class("events track")
                    .each(f.events.iter().enumerate(), |(n, e)| {
                        el("li").child(span("").id(format!("{id}-ev-{n}")).text(format!(
                            "{} · {}",
                            stamp(e.tick),
                            e.what
                        )))
                    }),
            )
    }
    pub(crate) fn logistics(&self) -> Result<HttpResponse> {
        let s = self.s;
        let status = self.q("status");
        let all = s.freight_of(self.actor);
        let slug_of = |st: &str| -> &'static str {
            if st == AWAITING_QUOTE {
                "quote"
            } else {
                status_slug(st)
            }
        };
        let n = |slug: &str| {
            all.iter()
                .filter(|f| slug.is_empty() || slug_of(&f.status) == slug)
                .count()
        };
        let url = |slug: &str| {
            if slug.is_empty() {
                LOGISTICS.to_owned()
            } else {
                href(LOGISTICS, &[("status", slug)])
            }
        };
        let mut tabs = vec![
            ("lg-all".to_owned(), url(""), format!("All ({})", n(""))),
            (
                "lg-quote".to_owned(),
                url("quote"),
                format!("{AWAITING_QUOTE} ({})", n("quote")),
            ),
        ];
        tabs.extend(STATUSES.iter().map(|(slug, text, _)| {
            (
                format!("lg-{slug}"),
                url(slug),
                format!("{text} ({})", n(slug)),
            )
        }));
        let on = format!("lg-{}", if status.is_empty() { "all" } else { status });
        let shown: Vec<_> = all
            .iter()
            .filter(|f| status.is_empty() || slug_of(&f.status) == status)
            .collect();
        let mut body = vec![
            el("h1")
                .id("lead")
                .class("lead")
                .text("Manage logistics orders"),
            self.tabs("tabs", &tabs, &on),
            div("table")
                .id("freight-table")
                .child(
                    div("tr head")
                        .child(span("c wide").text("Service type & forwarder"))
                        .child(span("c wide").text("Origin & destination"))
                        .child(span("c wide").text("Product information"))
                        .child(span("c").text("Amount"))
                        .child(span("c").text("Action")),
                )
                .each(shown.iter(), |f| self.freight_row(f)),
        ];
        if shown.is_empty() {
            body.push(el("p").id("empty").class("empty").text("No results found"));
        }

        // Quotes to compare, for goods of the buyer's own or for an order.
        let order = s
            .orders
            .get(self.q("order"))
            .filter(|o| o.buyer == self.actor);
        let or = |given: &str, from_order: Option<String>| -> String {
            if given.trim().is_empty() {
                from_order.unwrap_or_default()
            } else {
                given.trim().to_owned()
            }
        };
        let origin = or(self.q("origin"), order.map(|o| s.origin_of(o)));
        let destination = or(self.q("destination"), order.map(|o| s.destination_of(o)));
        let product = or(
            self.q("product"),
            order.and_then(|o| o.items.first().map(|i| i.title.clone())),
        );
        let weight = self.q("weight").trim().parse::<u64>().unwrap_or(0);
        body.push(el("h2").text(match order {
            Some(o) => format!("Compare freight quotes for order {}", o.id),
            None => "Compare freight quotes".to_owned(),
        }));
        body.push(el("p").class("fine").text(
            "Give the route and the weight to see every service's price, days in transit and \
             forwarder. Booking one asks the forwarder to confirm its quote, which arrives \
             within the hour; the freight is then paid at the checkout.",
        ));
        body.push(
            form("quote", LOGISTICS, "get")
                .class("stack")
                .when(order.is_some(), |f| {
                    f.child(hidden("order", self.q("order")))
                })
                .children(field("quote-origin", "origin", &origin, "Origin"))
                .children(field(
                    "quote-destination",
                    "destination",
                    &destination,
                    "Destination",
                ))
                .children(field(
                    "quote-product",
                    "product",
                    &product,
                    "Product information",
                ))
                .children(field(
                    "quote-weight",
                    "weight",
                    self.q("weight"),
                    "Weight (kg)",
                ))
                .child(button("quote-go", "Compare quotes").class("primary")),
        );
        if weight > 0 && !origin.is_empty() && !destination.is_empty() {
            // Why a forwarder cannot be booked for the order named, if it cannot.
            let refusal = order.and_then(|o| {
                if supplier_ships(&o.trade.incoterm) {
                    Some("The supplier arranges the freight on this order's trade term.")
                } else if o.status != TO_SHIP {
                    Some("A forwarder is booked while the order waits to be shipped.")
                } else if s.freight_booked(&o.id).is_some() {
                    Some("A forwarder is already booked for this order.")
                } else {
                    None
                }
            });
            body.push(el("h2").id("quoted").text(format!(
                "Quotes for {} kg from {origin} to {destination}",
                thousands(weight)
            )));
            let kg = weight.to_string();
            body.push(div("table").id("quote-table").each(FREIGHT.iter(), |row| {
                let (name, _, days, forwarder) = *row;
                let slug = service_slug(name);
                let id = format!("fq-{slug}");
                div("tr")
                    .id(id.as_str())
                    .child(
                        span("c wide")
                            .id(format!("{id}-service"))
                            .text(format!("{name} · {forwarder}")),
                    )
                    .text(" ")
                    .child(
                        span("c")
                            .id(format!("{id}-days"))
                            .text(format!("{days} days")),
                    )
                    .text(" ")
                    .child(
                        span("c")
                            .id(format!("{id}-price"))
                            .text(money(super::after::freight_price(name, weight))),
                    )
                    .when(refusal.is_none(), |r| {
                        r.child(span("c").child(self.act(
                            &format!("book-{slug}"),
                            "/api/freight",
                            &[
                                ("service", name),
                                ("origin", origin.as_str()),
                                ("destination", destination.as_str()),
                                ("product", product.as_str()),
                                ("weight_kg", kg.as_str()),
                                ("order", order.map_or("", |o| o.id.as_str())),
                            ],
                            &format!("Book {name}"),
                        )))
                    })
            }));
            if let Some(why) = refusal {
                body.push(fine("quote-note", why));
            }
        }
        self.desk("Logistics services", "logistics", body)
    }

    // ---- the inspection service ------------------------------------------------------
    pub(crate) fn inspection(&self) -> Result<HttpResponse> {
        let s = self.s;
        let mine: Vec<&Order> = s
            .trade_orders(self.actor, false)
            .into_iter()
            .filter(|o| o.status == TO_SHIP || o.trade.inspection.is_some())
            .collect();
        let mut body = vec![
            el("h1").id("lead").class("lead").text("Product inspection"),
            el("p").class("desc").text(
                "An inspector checks an order's goods at the supplier before they ship and \
                 reports whether they pass. Order an inspection on a paid order at least 7 days \
                 before its ship-by date; the fee is paid at the checkout and is not refunded.",
            ),
            el("ul")
                .class("payments")
                .each(INSPECTIONS.iter(), |(key, name, fee, days)| {
                    el("li").child(span("").id(format!("kind-{key}")).text(format!(
                        "{name} · {} · report {days} days after payment",
                        money(*fee)
                    )))
                }),
        ];
        if mine.is_empty() {
            body.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("No order of yours is waiting to be shipped."),
            );
        }
        for o in mine {
            let too_late = o.trade.ship_by > 0 && self.tick + 7 * DAY_US > o.trade.ship_by;
            let live = o.trade.inspection.as_ref().filter(|i| {
                o.status != TO_SHIP || i.status == "Requested" || i.status == "Scheduled"
            });
            body.push(
                div("quote")
                    .id(format!("insp-{}", o.id))
                    .child(self.lnk(
                        &format!("insp-{}-order", o.id),
                        &format!("/order/{}", o.id),
                        format!("Order {}", o.id),
                    ))
                    .text(" ")
                    .child(
                        span("fine")
                            .text(o.items.first().map_or("", |i| i.title.as_str()).to_owned()),
                    )
                    .text(" ")
                    .child(match live {
                        Some(i) => span("status")
                            .id(format!("insp-{}-s", o.id))
                            .text(format!("{} · {}", i.kind, i.status)),
                        None if too_late => span("status")
                            .id(format!("insp-{}-s", o.id))
                            .text("Too close to the ship-by date"),
                        None => self.act(
                            &format!("inspect-{}", o.id),
                            &Self::step_url(o, "inspect"),
                            &[("kind", "standard")],
                            &format!("Order a standard inspection of order {}", o.id),
                        ),
                    }),
            );
        }
        self.desk("Product inspection", "inspection", body)
    }
}
