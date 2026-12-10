//! The pages of sourcing: posting a request for quotation, the requests and one request
//! with its quotes compared, a store's quotation form, the form a store drafts an order
//! on, the dropshipping centre, and what sourcing adds to a listing's page, to the cart
//! and to an order's page.
//!
//! Element ids. Posting a request: `rfq` (`rfq-title`, `rfq-category`, `rfq-qty`,
//! `rfq-unit`, `rfq-target`, `rfq-destination`, `rfq-incoterm`, `rfq-text`, `rfq-expires`,
//! `rfq-file`, `rfq-go`). The lists: `rfq-new`, `quota`, `order-new`, `inq-<id>` (`-t`,
//! `-s`, `-from`, `-qty`, `-slots`). One request: `lead`, `status`, `meta`, `desc`,
//! `rfq-category`, `rfq-target`, `rfq-destination`, `rfq-incoterm`, `rfq-expires`,
//! `rfq-slots`, `rfq-file-<n>`, `inq-product`, `sort-price`, `sort-lead`, `sort-rating`,
//! the table `quotes` with a row `quote-<supplier>` (`q-<supplier>-name`, `-rating`,
//! `-years`, `-verified`, `-best`, `-price`, `-total`, `-moq`, `-lead`, `-term`,
//! `-shipping`, `-pay`, `-sample`, `-valid`, `-note`, `-no`), `take-<supplier>`,
//! `sample-<supplier>`, `chat-<supplier>`, `close`; for a store `quota`, `quote-closed`, `draft-order` and
//! `quote` (`quote-price`, `quote-moq`, `quote-lead`, `quote-incoterm`, `quote-shipping`,
//! `quote-deposit`, `quote-valid`, `quote-sample`, `quote-text`, `quote-go`). Drafting an
//! order (`/seller/orders/new`): `draft` (`draft-buyer`, `draft-product`, `draft-title`,
//! `draft-qty`, `draft-price`, `draft-incoterm`, `draft-method`, `draft-days`,
//! `draft-shipping`, `draft-deposit`, `draft-balance-due`, `draft-balance-days`,
//! `draft-requirements`, `draft-destination`, `draft-go`), `draft-for`, `draft-change`.
//! A listing: `sku-<id>`, `order-sku`, `cart-sku`, `inq-sku`, `sample-price`, `sample`
//! (`sample-sku`, `sample-qty`, `sample-go`). An order's page: `reorder`, `reorder-no`,
//! `full-order`, `full-no`, `reorder-of`, `revise-draft`; the same on `/order/<id>/again`
//! with `again-from`, `again-<n>-n|then|now`, `again-total`, `again-order`. Dropshipping: `setup`,
//! `setup-<n>`, `setup-close`, `mystore-now`, `mystore` (`mystore-name`,
//! `mystore-platform`, `mystore-multiplier`, `mystore-go`), `im-<id>` (`-t`, `-cost`,
//! `-retail`, `-order`), `push-<id>`, `push-hint`, `im-empty`, `dso-<id>` (`-id`, `-s`,
//! `-t`, `-to`, `-p`, `-again`), `dso-empty`, `ds-<id>` (`-t`, `-import`, `-save`, `-similar`,
//! `-chat`); a customer's order (`/buyer/dropshipping/order`): `dropship`
//! (`dropship-sku`, `dropship-qty`, `dropship-customer`, `dropship-address`,
//! `dropship-go`), `dropship-cost`, `dropship-retail`.
use super::{
    Compared, DROPSHIP_SHIPPING_CENTS, PLATFORMS, QUOTE_DAYS, QUOTE_SLOTS, RFQ_DAYS, SAMPLE, SORTS,
};
use crate::view::count;
use crate::wholesale::{date, stamp, Inquiry, COMPLETED, TO_CONFIRM};
use crate::wholesale_trade::{AFTER_DELIVERY, BEFORE_SHIPMENT, INCOTERMS};
use crate::wholesale_view::{min_order, range, spaced, thousands, WView};
use crate::{money, Order, Product};
use cw_protocol::{HttpResponse, Result};
use cw_service_common as web;
use cw_service_common::civil::{civil, DAY_US};
use cw_service_common::html::{
    button, div, el, empty, form, fragment, hidden, href, label, span, text_input, Html,
};

const DROPSHIPPING: &str = "/buyer/dropshipping/products";

/// `<select>` with one option an entry: the value sent and the words shown.
fn select(id: &str, name: &str, options: &[(String, String)], chosen: &str) -> Html {
    el("select")
        .id(id)
        .attr("name", name)
        .each(options.iter(), |(value, text)| {
            el("option")
                .attr("value", value.as_str())
                .when(value == chosen, |o| o.flag("selected"))
                .text(text.as_str())
        })
}
/// A labelled text field.
fn field(id: &str, name: &str, words: &str, value: &str) -> Html {
    fragment([label(id, words), text_input(id, name, value)])
}
fn numeric(id: &str, name: &str, words: &str, value: &str) -> Html {
    fragment([
        label(id, words),
        text_input(id, name, value).attr("inputmode", "numeric"),
    ])
}
/// `12.50`: an amount as a form's field holds it.
fn plain(cents: u64) -> String {
    money(cents).trim_start_matches('$').to_owned()
}
/// `2026-10-17`: a day as a form's field holds it.
fn day(tick: u64) -> String {
    civil(tick).input().chars().take(10).collect()
}
fn number(n: u64) -> String {
    if n == 0 {
        String::new()
    } else {
        n.to_string()
    }
}
fn incoterms() -> Vec<(String, String)> {
    INCOTERMS
        .iter()
        .map(|(term, words, ..)| {
            let short = words.split(':').next().unwrap_or(term);
            ((*term).to_owned(), format!("{term} ({short})"))
        })
        .collect()
}
/// `30% first, 70% balance`, or that it is paid in one payment.
fn split(deposit_percent: u64) -> String {
    if (1..100).contains(&deposit_percent) {
        format!(
            "{deposit_percent}% first, {}% balance",
            100 - deposit_percent
        )
    } else {
        "Paid in full".to_owned()
    }
}
/// One cell of the comparison: what it is (shown where the table is stacked) and its value.
fn cell(what: &str, id: String, value: String) -> Html {
    el("td")
        .child(span("k").text(what))
        .text(" ")
        .child(span("v").id(id).text(value))
}

impl WView<'_> {
    /// A button that does one thing, with words long enough to need a second line.
    fn act_long(&self, id: &str, action: &str, fields: &[(&str, &str)], text: &str) -> Html {
        self.act(id, action, fields, text).class("long")
    }

    // ---- posting a request ------------------------------------------------------------
    pub(crate) fn rfq_form(&self) -> Result<HttpResponse> {
        // The first choice is no category: a buyer who chooses none posts a request that
        // the stores selling the thing find by its title. Without it the form posted its
        // first category, whatever the request was for.
        let categories: Vec<(String, String)> =
            std::iter::once((String::new(), "Any category".to_owned()))
                .chain(
                    self.s
                        .categories
                        .iter()
                        .map(|c| (c.id.clone(), c.title.clone())),
                )
                .collect();
        self.desk(
            "Request for Quotation",
            "rfq",
            vec![
                el("h1")
                    .id("lead")
                    .class("lead")
                    .text("Request for Quotation"),
                el("p")
                    .class("sub-lead")
                    .text("One request, multiple quotes"),
                el("p").class("fine").text(format!(
                    "Every supplier can answer. A request takes up to {QUOTE_SLOTS} quotes and \
                     closes on the date you choose."
                )),
                form("rfq", "/api/inquiries", "post")
                    .class("stack")
                    .attr("enctype", "multipart/form-data")
                    .child(field("rfq-title", "title", "What are you looking for?", ""))
                    .child(label("rfq-category", "Category"))
                    .child(select("rfq-category", "category", &categories, ""))
                    .child(numeric("rfq-qty", "qty", "Quantity", ""))
                    .child(field("rfq-unit", "unit", "Unit", "piece"))
                    .child(field("rfq-target", "target", "Target unit price (USD)", ""))
                    .child(field("rfq-destination", "destination", "Deliver to", ""))
                    .child(label("rfq-incoterm", "Trade term"))
                    .child(select("rfq-incoterm", "incoterm", &incoterms(), "FOB"))
                    .child(field("rfq-text", "text", "Details", ""))
                    .child(field(
                        "rfq-expires",
                        "expires",
                        "Take quotes until (YYYY-MM-DD)",
                        &day(self.tick + RFQ_DAYS * DAY_US),
                    ))
                    .child(label("rfq-file", "Attach files (drawings, specifications)"))
                    .child(
                        el("input")
                            .id("rfq-file")
                            .attr("type", "file")
                            .attr("name", "file")
                            .flag("multiple"),
                    )
                    .child(button("rfq-go", "Post request").class("primary")),
            ],
        )
    }

    // ---- the requests -----------------------------------------------------------------
    /// What a request's row and page say its state is. A store that has not quoted reads
    /// a request others have quoted as still open to it.
    fn state_for(&self, i: &Inquiry) -> &'static str {
        let state = i.state(self.tick);
        let quoted = self.store.is_some_and(|x| i.quotes.contains_key(&x.id));
        if i.buyer != self.actor && !quoted && state == "Quoted" {
            if i.is_rfq() {
                "Open"
            } else {
                "New"
            }
        } else {
            state
        }
    }
    fn inquiry_row(&self, i: &Inquiry) -> Html {
        let id = format!("inq-{}", i.id);
        self.a(&id, &format!("/rfq/{}", i.id))
            .class("order")
            .child(
                span("order-head")
                    .child(span("num").id(format!("{id}-t")).text(i.title.as_str()))
                    .text(" ")
                    .child(span("status").id(format!("{id}-s")).text(self.state_for(i))),
            )
            .text(" ")
            .child(
                span("order-foot")
                    .child(span("with").id(format!("{id}-from")).text(format!(
                        "{} · {}",
                        if i.buyer == self.actor {
                            if i.supplier.is_empty() {
                                "Open to all suppliers".to_owned()
                            } else {
                                format!("To {}", self.supplier_name(&i.supplier))
                            }
                        } else {
                            format!("From {}", self.s.person(&i.buyer))
                        },
                        date(i.tick)
                    )))
                    .text(" ")
                    .when(i.is_rfq(), |n| {
                        n.child(
                            span("qty")
                                .id(format!("{id}-slots"))
                                .text(format!("{} of {QUOTE_SLOTS} quotes", i.quotes.len())),
                        )
                        .text(" ")
                    })
                    .child(span("qty").id(format!("{id}-qty")).text(format!(
                        "{} {}",
                        thousands(i.qty),
                        i.unit_word(i.qty)
                    ))),
            )
    }
    fn quota_line(&self) -> Html {
        match self.store {
            Some(store) => el("p").id("quota").class("fine").text(format!(
                "Quotes on requests for quotation this month: {} of {} used",
                store.quotes_used(self.tick),
                store.quote_quota()
            )),
            None => empty(),
        }
    }
    pub(crate) fn inquiries(&self, as_store: bool) -> Result<HttpResponse> {
        if as_store && self.store.is_none() {
            return web::error(404, "this account runs no store");
        }
        let list = self.s.inquiries_of(self.actor, as_store);
        let mut body = vec![el("h1").id("lead").class("lead").text(if as_store {
            "Inquiries and requests from buyers"
        } else {
            "Your requests for quotation"
        })];
        if as_store {
            body.push(self.quota_line());
            body.push(
                self.lnk("order-new", "/seller/orders/new", "Draft an order")
                    .class("btn"),
            );
        } else {
            body.push(
                self.lnk("rfq-new", "/rfq/post.htm", "Post a request")
                    .class("btn solid"),
            );
        }
        if list.is_empty() {
            body.push(el("p").id("empty").class("empty").text(if as_store {
                "No inquiries yet"
            } else {
                "You have sent no inquiries or requests yet"
            }));
        }
        body.extend(list.into_iter().map(|i| self.inquiry_row(i)));
        self.desk(
            "Requests for quotation",
            if as_store { "seller" } else { "rfq" },
            body,
        )
    }
    /// The quotes of a request side by side. `mine`: the buyer's own view, with the
    /// lowest total marked and what can be ordered.
    fn quote_table(&self, i: &Inquiry, rows: &[Compared], mine: bool) -> Html {
        let s = self.s;
        let heads = [
            "Supplier",
            "Unit price",
            "Total",
            "Min. order",
            "Lead time",
            "Trade term",
            "Shipping",
            "Payment",
            "Sample",
            "Valid",
            "Note",
        ];
        let row = |r: &Compared| {
            let (id, q) = (r.supplier, r.quote);
            let x = s.suppliers.get(id);
            let name = self.supplier_name(id);
            let who = spaced(
                el("td"),
                [
                    self.lnk(
                        &format!("q-{id}-name"),
                        &format!("/supplier/{id}"),
                        name.as_str(),
                    )
                    .class("name"),
                    x.map_or_else(empty, |x| {
                        span("fine")
                            .id(format!("q-{id}-rating"))
                            .text(Self::supplier_rating(x))
                    }),
                    x.filter(|x| x.years > 0).map_or_else(empty, |x| {
                        span("fine")
                            .id(format!("q-{id}-years"))
                            .text(format!("{} yrs", x.years))
                    }),
                    x.filter(|x| x.verified).map_or_else(empty, |_| {
                        span("badge")
                            .id(format!("q-{id}-verified"))
                            .text("Verified")
                    }),
                    if mine && r.lowest {
                        span("badge best")
                            .id(format!("q-{id}-best"))
                            .text("Lowest total")
                    } else {
                        empty()
                    },
                ],
            );
            let take = s.quote_line(self.actor, &i.id, id, "", i.qty.max(q.moq), self.tick);
            let sample = s.quote_line(self.actor, &i.id, id, SAMPLE, 0, self.tick);
            let actions = el("td")
                .class("acts")
                .child(match &take {
                    Ok(((_, item), _)) => self.act_long(
                        &format!("take-{id}"),
                        &format!("/api/inquiries/{}/order", i.id),
                        &[("supplier", id), ("qty", &item.qty.to_string())],
                        &format!("Order from {name}"),
                    ),
                    Err(why) => span("fine")
                        .id(format!("q-{id}-no"))
                        .text(format!("Cannot be ordered: {why}")),
                })
                .when(q.sample_cents > 0 && sample.is_ok(), |n| {
                    n.child(self.act_long(
                        &format!("sample-{id}"),
                        &format!("/api/inquiries/{}/order", i.id),
                        &[("supplier", id), ("kind", SAMPLE)],
                        &format!("Order a sample from {name}"),
                    ))
                })
                // A quotation is answered where it was made, as alibaba.com's "Chat now" on each one: a
                // buyer who had not written to the store before found no conversation with it in the
                // messenger, and its search finds only conversations that exist.
                .child(
                    self.lnk(
                        &format!("chat-{id}"),
                        &Self::chat_url(id),
                        format!("Chat with {name}"),
                    )
                    .class("textlink"),
                );
            el("tr")
                .id(format!("quote-{id}"))
                .when(mine && r.lowest, |n| n.class("best"))
                .child(who)
                .child(cell(
                    heads[1],
                    format!("q-{id}-price"),
                    format!("{} per {}", money(q.price_cents), i.unit_word(1)),
                ))
                .child(cell(
                    heads[2],
                    format!("q-{id}-total"),
                    money(r.total_cents),
                ))
                .child(cell(
                    heads[3],
                    format!("q-{id}-moq"),
                    if q.moq == 0 {
                        "No minimum".to_owned()
                    } else {
                        format!("{} {}", thousands(q.moq), i.unit_word(q.moq))
                    },
                ))
                .child(cell(
                    heads[4],
                    format!("q-{id}-lead"),
                    if q.lead_days == 0 {
                        "Not stated".to_owned()
                    } else {
                        count(q.lead_days as usize, "day")
                    },
                ))
                .child(cell(
                    heads[5],
                    format!("q-{id}-term"),
                    if q.incoterm.is_empty() {
                        "Not stated".to_owned()
                    } else {
                        q.incoterm.clone()
                    },
                ))
                .child(cell(
                    heads[6],
                    format!("q-{id}-shipping"),
                    if q.shipping_cents == 0 {
                        "None charged".to_owned()
                    } else {
                        money(q.shipping_cents)
                    },
                ))
                .child(cell(
                    heads[7],
                    format!("q-{id}-pay"),
                    split(q.deposit_percent),
                ))
                .child(cell(
                    heads[8],
                    format!("q-{id}-sample"),
                    if q.sample_cents == 0 {
                        "No sample".to_owned()
                    } else {
                        money(q.sample_cents)
                    },
                ))
                .child(cell(
                    heads[9],
                    format!("q-{id}-valid"),
                    if q.valid_until == 0 {
                        "No end date".to_owned()
                    } else if r.expired {
                        format!("Expired {}", date(q.valid_until))
                    } else {
                        format!("Until {}", date(q.valid_until))
                    },
                ))
                .child(cell(
                    heads[10],
                    format!("q-{id}-note"),
                    if q.text.is_empty() {
                        format!("Sent {}", date(q.tick))
                    } else {
                        format!("{} · {}", q.text, date(q.tick))
                    },
                ))
                .when(mine, |n| n.child(actions))
        };
        el("table")
            .id("quotes")
            .class("compare")
            .child(
                el("thead").child(
                    el("tr")
                        .each(heads.iter(), |h| el("th").text(*h))
                        .when(mine, |n| n.child(el("th").text("Order"))),
                ),
            )
            .child(el("tbody").each(rows.iter(), row))
    }
    /// The form a store quotes on, filled from its own quote when it has one.
    fn quote_form(&self, i: &Inquiry) -> Html {
        let own = self.store.and_then(|x| i.quotes.get(&x.id));
        let (price, moq, lead, shipping, deposit, sample, text) = match own {
            Some(q) => (
                plain(q.price_cents),
                number(q.moq),
                number(q.lead_days),
                plain(q.shipping_cents),
                number(q.deposit_percent),
                if q.sample_cents == 0 {
                    String::new()
                } else {
                    plain(q.sample_cents)
                },
                q.text.clone(),
            ),
            None => Default::default(),
        };
        let term = own
            .map(|q| q.incoterm.as_str())
            .filter(|t| !t.is_empty())
            .or(Some(i.incoterm.as_str()).filter(|t| !t.is_empty()))
            .unwrap_or("FOB");
        let valid = match own.map(|q| q.valid_until).filter(|at| *at > self.tick) {
            Some(at) => day(at),
            None => day(self.tick + QUOTE_DAYS * DAY_US),
        };
        form("quote", format!("/api/inquiries/{}/quote", i.id), "post")
            .class("stack")
            .child(field(
                "quote-price",
                "price",
                &format!("Unit price (USD per {})", i.unit_word(1)),
                &price,
            ))
            .child(numeric("quote-moq", "moq", "Minimum order", &moq))
            .child(numeric(
                "quote-lead",
                "lead_days",
                "Lead time (days)",
                &lead,
            ))
            .child(label("quote-incoterm", "Trade term"))
            .child(select("quote-incoterm", "incoterm", &incoterms(), term))
            .child(field(
                "quote-shipping",
                "shipping",
                "Shipping charge (USD)",
                &shipping,
            ))
            .child(numeric(
                "quote-deposit",
                "deposit_percent",
                "Initial payment (% of the order; empty for payment in full)",
                &deposit,
            ))
            .child(field(
                "quote-valid",
                "valid_until",
                "Valid until (YYYY-MM-DD)",
                &valid,
            ))
            .child(field(
                "quote-sample",
                "sample",
                "Price of one sample (USD; empty for none)",
                &sample,
            ))
            .child(field("quote-text", "text", "Note to the buyer", &text))
            .child(
                button(
                    "quote-go",
                    if own.is_some() {
                        "Revise quote"
                    } else {
                        "Send quote"
                    },
                )
                .class("primary"),
            )
    }
    pub(crate) fn inquiry(&self, id: &str) -> Result<HttpResponse> {
        let s = self.s;
        let Some(i) = s.inquiry_for(self.actor, id) else {
            return web::error(404, "unknown inquiry");
        };
        let mine = i.buyer == self.actor;
        let state = self.state_for(i);
        let fact = |id: &str, text: String| el("p").id(id).class("fine").text(text);
        let mut body = vec![
            el("h1").id("lead").class("lead").text(i.title.as_str()),
            el("p").id("status").class("status").text(state),
            el("p").id("meta").class("fine").text(format!(
                "{} · {} {} · from {} · {}",
                i.id,
                thousands(i.qty),
                i.unit_word(i.qty),
                s.person(&i.buyer),
                stamp(i.tick)
            )),
        ];
        if !i.text.is_empty() {
            body.push(el("p").id("desc").class("desc").text(i.text.as_str()));
        }
        if !i.category.is_empty() && i.is_rfq() {
            body.push(fact(
                "rfq-category",
                format!("Category: {}", self.category_title(&i.category)),
            ));
        }
        if i.target_cents > 0 {
            body.push(fact(
                "rfq-target",
                format!(
                    "Target unit price: {} per {}",
                    money(i.target_cents),
                    i.unit_word(1)
                ),
            ));
        }
        if !i.destination.is_empty() {
            body.push(fact(
                "rfq-destination",
                format!("Deliver to: {}", i.destination),
            ));
        }
        if !i.incoterm.is_empty() {
            body.push(fact("rfq-incoterm", format!("Trade term: {}", i.incoterm)));
        }
        if i.is_rfq() {
            if i.closed > 0 {
                body.push(fact("rfq-expires", format!("Closed {}", date(i.closed))));
            } else if i.expires > 0 {
                body.push(fact(
                    "rfq-expires",
                    format!("Takes quotes until {}", date(i.expires)),
                ));
            }
            body.push(fact(
                "rfq-slots",
                format!(
                    "{} of {QUOTE_SLOTS} quote slots left",
                    if i.taking_quotes() && !i.expired(self.tick) {
                        i.slots_left()
                    } else {
                        0
                    }
                ),
            ));
        }
        for (n, file) in i.attachments.iter().enumerate() {
            body.push(
                self.lnk(
                    &format!("rfq-file-{n}"),
                    &format!("/rfq/{}/file/{n}", i.id),
                    format!("{} ({} KB)", file.name, file.size.div_ceil(1024)),
                )
                .class("fine file"),
            );
        }
        if self.s.listing_for(self.actor, &i.product).is_some() {
            body.push(self.lnk(
                "inq-product",
                &Self::product_url(&i.product),
                "View the listing",
            ));
        }
        body.push(el("h2").class("sec").text(count(i.quotes.len(), "quote")));
        // A buyer sees every quote, compared; a store sees its own.
        let sort = match self.q("sort") {
            "" => "price",
            other => other,
        };
        let rows: Vec<Compared> = s
            .compare(i, sort, self.tick)
            .into_iter()
            .filter(|r| mine || self.store.is_some_and(|x| x.id == r.supplier))
            .collect();
        if mine && rows.len() > 1 {
            body.push(spaced(
                el("p").id("sorts").class("sorts"),
                std::iter::once(span("fine").text("Sort by")).chain(SORTS.iter().map(
                    |(key, words)| {
                        let url = href(&format!("/rfq/{}", i.id), &[("sort", key)]);
                        self.lnk(&format!("sort-{key}"), &url, *words)
                            .class("btn")
                            .when(*key == sort, |n| n.class("on"))
                    },
                )),
            ));
        }
        if !rows.is_empty() {
            body.push(self.quote_table(i, &rows, mine));
        }
        if mine && matches!(i.state(self.tick), "Open" | "New" | "Quoted") {
            body.push(self.act(
                "close",
                &format!("/api/inquiries/{}/close", i.id),
                &[],
                if i.is_rfq() {
                    "Close this request to new quotes"
                } else {
                    "Close this inquiry"
                },
            ));
        }
        if let Some(store) = self.store.filter(|_| !mine) {
            if i.is_rfq() {
                body.push(self.quota_line());
            }
            match s.quote_refusal(store, i, self.tick) {
                Some(why) => body.push(
                    el("p")
                        .id("quote-closed")
                        .class("empty")
                        .text(format!("No quote can be sent: {why}.")),
                ),
                None => {
                    body.push(
                        el("h2")
                            .class("sec")
                            .text(if i.quotes.contains_key(&store.id) {
                                "Revise your quotation"
                            } else {
                                "Send a quotation"
                            }),
                    );
                    body.push(self.quote_form(i));
                }
            }
            if i.status != "Ordered" {
                body.push(
                    self.lnk(
                        "draft-order",
                        &href("/seller/orders/new", &[("inquiry", i.id.as_str())]),
                        "Draft an order for this buyer",
                    )
                    .class("btn"),
                );
            }
        }
        self.desk(&i.title, "rfq", body)
    }

    // ---- a store drafts an order ------------------------------------------------------
    /// The people who have written to the store, asked it for a quote or ordered from it.
    fn buyers_of(&self, store: &str) -> Vec<(String, String)> {
        let s = self.s;
        let mut ids: Vec<&str> = s
            .conversations
            .values()
            .filter(|c| c.supplier == store)
            .map(|c| c.buyer.as_str())
            .chain(
                s.inquiries_of(self.actor, true)
                    .into_iter()
                    .map(|i| i.buyer.as_str()),
            )
            .chain(
                s.orders
                    .values()
                    .filter(|o| o.supplier == store)
                    .map(|o| o.buyer.as_str()),
            )
            .filter(|b| !s.runs(b, store))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .map(|b| {
                let company = s.accounts.get(b).map_or("", |a| a.company.as_str());
                let name = s.person(b);
                (
                    b.to_owned(),
                    if company.is_empty() {
                        name
                    } else {
                        format!("{name}, {company}")
                    },
                )
            })
            .collect()
    }
    /// `/seller/orders/new`: the order a store drafts for a buyer, filled from the request
    /// it answers (`?inquiry=`) and the store's quote on it; with `?order=`, the store's
    /// own draft to revise.
    pub(crate) fn draft_form(&self) -> Result<HttpResponse> {
        let s = self.s;
        let Some(store) = self.store else {
            return web::error(404, "this account runs no store");
        };
        let terms_fields = |f: Html,
                            term: &str,
                            method: &str,
                            days: &str,
                            shipping: &str,
                            deposit: &str,
                            due: &str,
                            due_days: &str,
                            requirements: &str,
                            destination: &str| {
            let methods: Vec<(String, String)> = ["Express", "Air freight", "Sea freight"]
                .iter()
                .map(|m| ((*m).to_owned(), (*m).to_owned()))
                .collect();
            let dues = [
                (BEFORE_SHIPMENT.to_owned(), "Before shipment".to_owned()),
                (AFTER_DELIVERY.to_owned(), "After delivery".to_owned()),
            ];
            let mut terms = vec![(String::new(), "None".to_owned())];
            terms.extend(incoterms());
            f.child(label("draft-incoterm", "Trade term"))
                .child(select("draft-incoterm", "incoterm", &terms, term))
                .child(label("draft-method", "Shipping method"))
                .child(select(
                    "draft-method",
                    "ship_method",
                    &methods,
                    if method.is_empty() { "Express" } else { method },
                ))
                .child(numeric(
                    "draft-days",
                    "ship_days",
                    "Ships within (days of the first payment)",
                    days,
                ))
                .child(field(
                    "draft-shipping",
                    "shipping",
                    "Shipping charge (USD)",
                    shipping,
                ))
                .child(numeric(
                    "draft-deposit",
                    "deposit_percent",
                    "Initial payment (% of the order)",
                    deposit,
                ))
                .child(label("draft-balance-due", "Balance due"))
                .child(select(
                    "draft-balance-due",
                    "balance_due",
                    &dues,
                    if due.is_empty() { BEFORE_SHIPMENT } else { due },
                ))
                .child(numeric(
                    "draft-balance-days",
                    "balance_days",
                    "Days to pay the balance after delivery",
                    due_days,
                ))
                .child(field(
                    "draft-requirements",
                    "requirements",
                    "Requirements and memo",
                    requirements,
                ))
                .child(field(
                    "draft-destination",
                    "destination",
                    "Deliver to",
                    destination,
                ))
        };
        // A draft of the store's own, to revise.
        if !self.q("order").is_empty() {
            let Some(o) = s
                .order_for(self.actor, self.q("order"))
                .filter(|o| o.supplier == store.id && o.status == TO_CONFIRM)
            else {
                return web::error(404, "unknown draft");
            };
            let item = o.items.first().cloned().unwrap_or_default();
            let t = &o.trade;
            let mut body = vec![
                el("h1")
                    .id("lead")
                    .class("lead")
                    .text(format!("Revise the draft of order {}", o.id)),
                el("p").id("draft-for").class("fine").text(format!(
                    "For {} · {}",
                    s.person(&o.buyer),
                    item.title
                )),
            ];
            if !t.change_request.is_empty() {
                body.push(
                    el("p")
                        .id("draft-change")
                        .class("desc")
                        .text(format!("The buyer asked: {}", t.change_request)),
                );
            }
            let f = form("draft", format!("/api/seller/orders/{}", o.id), "post")
                .class("stack")
                .child(numeric(
                    "draft-qty",
                    "qty",
                    "Quantity",
                    &item.qty.to_string(),
                ))
                .child(field(
                    "draft-price",
                    "price",
                    "Unit price (USD)",
                    &plain(item.price_cents),
                ));
            body.push(
                terms_fields(
                    f,
                    &t.incoterm,
                    &t.ship_method,
                    &number(t.ship_days),
                    &plain(t.shipping_cents),
                    &t.deposit_percent.to_string(),
                    &t.balance_due,
                    &t.balance_days.max(7).to_string(),
                    &t.requirements,
                    &t.destination,
                )
                .child(button("draft-go", "Send the revised draft").class("primary")),
            );
            return self.desk("Revise a draft", "seller", body);
        }
        let inquiry = match self.q("inquiry") {
            "" => None,
            id => match s
                .inquiry_for(self.actor, id)
                .filter(|i| i.buyer != self.actor)
            {
                Some(i) => Some(i),
                None => return web::error(404, "unknown inquiry"),
            },
        };
        let quote = inquiry.and_then(|i| i.quotes.get(&store.id));
        let mut body = vec![el("h1").id("lead").class("lead").text("Draft an order")];
        body.push(el("p").class("fine").text(
            "The buyer confirms the draft, asks for a change or declines it. Nothing is owed \
             and no stock is held until the buyer confirms.",
        ));
        let buyers = self.buyers_of(&store.id);
        if inquiry.is_none() && buyers.is_empty() {
            body.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("No buyer has written to your store yet."),
            );
            return self.desk("Draft an order", "seller", body);
        }
        let mut listings = vec![(String::new(), "Not a listing: described below".to_owned())];
        listings.extend(
            self.listings_of(&store.id)
                .into_iter()
                .map(|p| (p.id.clone(), p.title.clone())),
        );
        let product = inquiry
            .map(|i| i.product.as_str())
            .filter(|p| s.products.get(*p).is_some_and(|p| p.supplier == store.id))
            .unwrap_or(self.q("product"));
        let mut f = form("draft", "/api/seller/orders", "post").class("stack");
        match inquiry {
            Some(i) => {
                body.push(el("p").id("draft-for").class("fine").text(format!(
                    "For {} · answering {}: {}",
                    s.person(&i.buyer),
                    i.id,
                    i.title
                )));
                f = f
                    .child(hidden("inquiry", &i.id))
                    .child(hidden("buyer", &i.buyer));
            }
            None => {
                f = f.child(label("draft-buyer", "Buyer")).child(select(
                    "draft-buyer",
                    "buyer",
                    &buyers,
                    self.q("buyer"),
                ));
            }
        }
        f = f
            .child(label("draft-product", "Listing"))
            .child(select("draft-product", "product", &listings, product))
            .child(field(
                "draft-title",
                "title",
                "Goods, when they are not a listing",
                inquiry.map_or("", |i| i.title.as_str()),
            ))
            .child(numeric(
                "draft-qty",
                "qty",
                "Quantity",
                &inquiry.map_or(String::new(), |i| i.qty.to_string()),
            ))
            .child(field(
                "draft-price",
                "price",
                "Unit price (USD)",
                &quote.map_or(String::new(), |q| plain(q.price_cents)),
            ));
        let term = quote
            .map(|q| q.incoterm.as_str())
            .filter(|t| !t.is_empty())
            .or(inquiry.map(|i| i.incoterm.as_str()))
            .unwrap_or("");
        body.push(
            terms_fields(
                f,
                term,
                "",
                &quote.map_or(String::new(), |q| number(q.lead_days)),
                &quote.map_or(String::new(), |q| plain(q.shipping_cents)),
                &quote
                    .map(|q| q.deposit_percent)
                    .filter(|d| *d > 0)
                    .unwrap_or(100)
                    .to_string(),
                "",
                "7",
                inquiry.map_or("", |i| i.text.as_str()),
                inquiry.map_or("", |i| i.destination.as_str()),
            )
            .child(button("draft-go", "Create order").class("primary")),
        );
        self.desk("Draft an order", "seller", body)
    }

    // ---- a listing's page and the cart ------------------------------------------------
    /// The variants of a listing: each with its price at the minimum order and its stock.
    pub(crate) fn sku_list(&self, p: &Product) -> Html {
        if p.skus.is_empty() {
            return empty();
        }
        fragment([
            el("h2").text("Variants"),
            el("ul").class("skus").each(p.skus.iter(), |v| {
                el("li").child(span("").id(format!("sku-{}", v.id)).text(format!(
                    "{} · {} · {}",
                    v.name,
                    money(p.unit_price(p.min_order()) + v.extra_cents),
                    if v.stock > 0 {
                        format!("{} in stock", thousands(v.stock))
                    } else {
                        "Out of stock".to_owned()
                    }
                )))
            }),
        ])
    }
    /// The variant a form of a listing's page is for; nothing for a listing without any.
    pub(crate) fn sku_select(&self, id: &str, words: &str, p: &Product) -> Html {
        if p.skus.is_empty() {
            return empty();
        }
        let options: Vec<(String, String)> = p
            .skus
            .iter()
            .map(|v| (v.id.clone(), v.name.clone()))
            .collect();
        let first = p
            .skus
            .iter()
            .find(|v| v.stock >= p.min_order())
            .or(p.skus.iter().find(|v| v.stock > 0))
            .map_or("", |v| v.id.as_str());
        fragment([label(id, words), select(id, "sku", &options, first)])
    }
    /// What a listing whose store offers samples adds to its buy box.
    pub(crate) fn sample_form(&self, p: &Product) -> Html {
        if p.sample_cents == 0 || p.stock == 0 {
            return empty();
        }
        let most = p.sample_max.max(1);
        fragment([
            el("p").id("sample-price").class("fine").text(format!(
                "Sample: {} per {}, at most {} an order. A sample is paid in full and is not \
                 refunded.",
                money(p.sample_cents),
                p.unit_word(1),
                most
            )),
            form("sample", "/api/orders", "post")
                .child(hidden("product", &p.id))
                .child(hidden("kind", SAMPLE))
                .child(self.sku_select("sample-sku", "Variant of the sample", p))
                .child(numeric("sample-qty", "qty", "Sample quantity", "1"))
                .child(button("sample-go", "Order a sample").class("ghost wide")),
        ])
    }

    // ---- an order's page --------------------------------------------------------------
    /// The controls sourcing puts on an order's page: "Buy again" on a completed order,
    /// "Order the full quantity" on a completed sample order, the order this one repeats,
    /// and for the store its draft to revise. Where a repeat would be refused, the reason
    /// stands in the button's place.
    pub(crate) fn source_actions(&self, o: &Order) -> Vec<Html> {
        let s = self.s;
        let mut out = Vec::new();
        if !o.reorder_of.is_empty() {
            out.push(
                self.lnk(
                    "reorder-of",
                    &format!("/order/{}", o.reorder_of),
                    format!("Repeats order {}", o.reorder_of),
                )
                .class("fine"),
            );
        }
        if o.buyer == self.actor && o.status == COMPLETED {
            if o.kind == SAMPLE {
                out.push(match s.full_order(self.actor, o, self.tick) {
                    Ok((action, fields)) => {
                        let fields: Vec<(&str, &str)> = fields
                            .iter()
                            .map(|(k, v)| (k.as_str(), v.as_str()))
                            .collect();
                        self.act("full-order", &action, &fields, "Order the full quantity")
                    }
                    Err(why) => el("p").id("full-no").class("fine").text(format!(
                        "The full quantity cannot be ordered from here: {why}."
                    )),
                });
            } else {
                out.push(match s.reorder_lines(self.actor, o) {
                    Ok(_) => self.act(
                        "reorder",
                        &format!("/api/orders/{}/reorder", o.id),
                        &[],
                        "Buy again",
                    ),
                    Err(why) => el("p")
                        .id("reorder-no")
                        .class("fine")
                        .text(format!("This order cannot be bought again: {why}.")),
                });
            }
        }
        if o.status == TO_CONFIRM && s.runs(self.actor, &o.supplier) {
            out.push(
                self.lnk(
                    "revise-draft",
                    &href("/seller/orders/new", &[("order", o.id.as_str())]),
                    "Revise this draft",
                )
                .class("btn"),
            );
        }
        out
    }

    /// `/order/<id>/again`: a completed order beside what its lines cost today, with the
    /// button that orders them again.
    pub(crate) fn again(&self, id: &str) -> Result<HttpResponse> {
        let s = self.s;
        let Some(o) = s
            .order_for(self.actor, id)
            .filter(|o| o.buyer == self.actor && o.status == COMPLETED)
        else {
            return web::error(404, "unknown order");
        };
        let today = s.reorder_lines(self.actor, o).ok();
        let mut body = vec![
            el("h1")
                .id("lead")
                .class("lead")
                .text(format!("Buy again: order {}", o.id)),
            el("p").id("again-from").class("fine").text(format!(
                "{} · placed {} with {}",
                o.kind_label().unwrap_or("Order"),
                date(o.tick),
                self.supplier_name(&o.supplier)
            )),
        ];
        for (n, item) in o.items.iter().enumerate() {
            let now = today.as_ref().and_then(|lines| lines.get(n));
            body.push(
                div("item")
                    .child(
                        // The listing, while buyers can still open it.
                        if s.listing_for(self.actor, &item.product).is_some() {
                            self.lnk(
                                &format!("again-{n}-n"),
                                &Self::product_url(&item.product),
                                item.title.as_str(),
                            )
                            .class("name")
                        } else {
                            span("what")
                                .id(format!("again-{n}-n"))
                                .text(item.title.as_str())
                        },
                    )
                    .child(span("qty").id(format!("again-{n}-then")).text(format!(
                        "{} × {} then",
                        thousands(item.qty),
                        money(item.price_cents)
                    )))
                    .child(span("price").id(format!("again-{n}-now")).text(match now {
                        Some(line) => format!("{} today", money(line.price_cents)),
                        None => "Not available today".to_owned(),
                    })),
            );
        }
        if let Some(lines) = &today {
            let goods: u64 = lines.iter().map(|l| l.qty * l.price_cents).sum();
            body.push(el("p").class("total").id("again-total").text(format!(
                "Total today: {}",
                money(goods + o.trade.shipping_cents)
            )));
        }
        body.extend(self.source_actions(o));
        body.push(
            self.lnk(
                "again-order",
                &format!("/order/{}", o.id),
                format!("Back to order {}", o.id),
            )
            .class("fine"),
        );
        self.desk("Buy again", "orders", body)
    }

    // ---- dropshipping -----------------------------------------------------------------
    pub(crate) fn dropshipping(&self) -> Result<HttpResponse> {
        let s = self.s;
        let a = s.accounts.get(self.actor).cloned().unwrap_or_default();
        let imported = s.imports.get(self.actor).cloned().unwrap_or_default();
        // What can be sold on one at a time from a local warehouse.
        let products: Vec<&Product> = s
            .listed("", "")
            .into_iter()
            .filter(|p| p.local && !self.store.is_some_and(|x| x.id == p.supplier))
            .collect();
        let mut body = vec![el("h1")
            .id("lead")
            .class("lead")
            .text("Showing all dropshipping products")];
        // The set-up: two questions, then it stays closed.
        let set_up = |id: &str, key: &str, text: &str| {
            form(id, "/api/account", "post")
                .class("go")
                .child(hidden(key, text))
                .child(hidden("next", "dropshipping"))
                .child(button(&format!("{id}-go"), text).class("ghost"))
        };
        if a.store_orders.is_empty() {
            body.push(
                el("section")
                    .id("setup")
                    .class("band stackable")
                    .child(el("h2").text("Step 1: Tell us about your store"))
                    .child(el("p").text("How many orders does your store take a month?"))
                    .child(set_up("setup-0", "store_orders", "1–30"))
                    .child(set_up("setup-1", "store_orders", "31–300"))
                    .child(set_up("setup-2", "store_orders", "More than 300")),
            );
        } else if a.store_listing.is_empty() {
            body.push(
                el("section")
                    .id("setup")
                    .class("band stackable")
                    .child(el("h2").text("Step 2: How do you list products?"))
                    .child(set_up(
                        "setup-0",
                        "store_listing",
                        "Directly in store admin",
                    ))
                    .child(set_up("setup-1", "store_listing", "Through an app"))
                    .child(set_up("setup-2", "store_listing", "From a file")),
            );
        } else if self.q("step") != "closed" {
            body.push(
                el("section")
                    .id("setup")
                    .class("band stackable")
                    .child(el("h2").text("Your store is set up"))
                    .child(el("p").text(format!(
                        "{} orders a month, listed {}.",
                        a.store_orders,
                        a.store_listing.to_ascii_lowercase()
                    )))
                    .child(self.go("setup-close", DROPSHIPPING, &[("step", "closed")], "Close")),
            );
        }
        // My store: where the imported products are sold on, and at what price.
        let platforms: Vec<(String, String)> = PLATFORMS
            .iter()
            .map(|p| ((*p).to_owned(), (*p).to_owned()))
            .collect();
        let ready = !a.store_name.is_empty() && a.store_multiplier > 0;
        let times = |hundredths: u64| {
            let text = plain(hundredths);
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        };
        body.push(
            el("section")
                .id("mystore-block")
                .class("block")
                .child(el("h2").text("My store"))
                .child(el("p").id("mystore-now").class("fine").text(if ready {
                    format!(
                        "{} · {} · retail price: cost × {} + {} shipping",
                        a.store_name,
                        a.store_platform,
                        times(a.store_multiplier),
                        money(DROPSHIP_SHIPPING_CENTS)
                    )
                } else {
                    "Name your store, say where it runs and choose a price multiplier. A \
                     product's retail price is its cost times the multiplier, plus the shipping."
                        .to_owned()
                }))
                .child(
                    form("mystore", "/api/dropshipping/store", "post")
                        .class("stack")
                        .child(field("mystore-name", "name", "Store name", &a.store_name))
                        .child(label("mystore-platform", "Platform"))
                        .child(select(
                            "mystore-platform",
                            "platform",
                            &platforms,
                            &a.store_platform,
                        ))
                        .child(field(
                            "mystore-multiplier",
                            "multiplier",
                            "Price multiplier",
                            &if a.store_multiplier > 0 {
                                times(a.store_multiplier)
                            } else {
                                "2.5".to_owned()
                            },
                        ))
                        .child(button("mystore-go", "Save my store").class("primary")),
                ),
        );
        // The import list: what the store sells on, and what is pushed to it.
        let mut list = el("section")
            .id("imports")
            .class("block")
            .child(el("h2").text(format!("Import list ({})", imported.len())));
        if imported.is_empty() {
            list = list.child(
                el("p")
                    .id("im-empty")
                    .class("empty")
                    .text("Your import list is empty. Import a product below."),
            );
        } else if !ready {
            list = list.child(
                el("p")
                    .id("push-hint")
                    .class("fine")
                    .text("Save your store above to push products to it."),
            );
        }
        for p in imported.iter().filter_map(|id| s.products.get(id)) {
            let id = format!("im-{}", p.id);
            let pushed = a.store_products.get(&p.id);
            let retail = s.retail_cents(self.actor, p);
            list = list.child(
                div("quote")
                    .id(id.as_str())
                    .child(
                        self.lnk(
                            &format!("{id}-t"),
                            &Self::product_url(&p.id),
                            p.title.as_str(),
                        )
                        .class("name"),
                    )
                    .child(span("price").id(format!("{id}-cost")).text(format!(
                        "Cost {} + {} shipping",
                        money(p.unit_price(1)),
                        money(DROPSHIP_SHIPPING_CENTS)
                    )))
                    .child(span("fine").id(format!("{id}-retail")).text(match pushed {
                        Some(l) => format!(
                            "Listed in {} at {} since {}",
                            a.store_name,
                            money(l.retail_cents),
                            date(l.tick)
                        ),
                        None if retail > 0 => {
                            format!("Not in your store · retail {}", money(retail))
                        }
                        None => "Not in your store".to_owned(),
                    }))
                    .when(pushed.is_some() || (ready && p.listed()), |n| {
                        n.child(self.act_long(
                            &format!("push-{}", p.id),
                            "/api/dropshipping/push",
                            &[("product", p.id.as_str())],
                            &if pushed.is_some() {
                                format!("Take out of my store: {}", p.title)
                            } else {
                                format!("Push to my store: {}", p.title)
                            },
                        ))
                    })
                    .when(p.listed(), |n| {
                        n.child(
                            self.lnk(
                                &format!("{id}-order"),
                                &href("/buyer/dropshipping/order", &[("product", p.id.as_str())]),
                                format!("Order for a customer: {}", p.title),
                            )
                            .class("more"),
                        )
                    }),
            );
        }
        body.push(list);
        // The orders sent to the store's customers.
        let orders = s.dropship_orders(self.actor);
        let mut sent = el("section")
            .id("dropship-orders")
            .class("block")
            .child(el("h2").text(format!("Dropshipping orders ({})", orders.len())));
        if orders.is_empty() {
            sent = sent.child(
                el("p")
                    .id("dso-empty")
                    .class("empty")
                    .text("No order has been sent to a customer yet."),
            );
        }
        for o in orders {
            let id = format!("dso-{}", o.id);
            sent = sent.child(
                self.a(&id, &format!("/order/{}", o.id))
                    .class("order")
                    .child(
                        span("order-head")
                            .child(
                                span("num")
                                    .id(format!("{id}-id"))
                                    .text(format!("Order {}", o.id)),
                            )
                            .text(" ")
                            .child(span("status").id(format!("{id}-s")).text(o.status.as_str())),
                    )
                    .text(" ")
                    .child(
                        span("titles").id(format!("{id}-t")).text(
                            o.items
                                .iter()
                                .map(|i| format!("{} × {}", thousands(i.qty), i.title))
                                .collect::<Vec<_>>()
                                .join("; "),
                        ),
                    )
                    .text(" ")
                    .child(
                        span("order-foot")
                            .child(span("with").id(format!("{id}-to")).text(format!(
                                "To {} · {}",
                                o.ship_to,
                                date(o.tick)
                            )))
                            .text(" ")
                            .child(
                                span("price")
                                    .id(format!("{id}-p"))
                                    .text(money(o.due_cents())),
                            ),
                    ),
            );
            if o.status == COMPLETED {
                sent = sent.child(
                    self.lnk(
                        &format!("{id}-again"),
                        &format!("/order/{}/again", o.id),
                        format!("Buy again: order {}", o.id),
                    )
                    .class("more"),
                );
            }
        }
        body.push(sent);
        body.push(
            el("h2")
                .class("sec")
                .text("Products that ship from a local warehouse"),
        );
        if products.is_empty() {
            body.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("No product ships from a local warehouse yet."),
            );
        }
        for p in products {
            let id = format!("ds-{}", p.id);
            let cost = p.unit_price(1);
            let on = imported.iter().any(|x| x == &p.id);
            body.push(
                div("quote")
                    .id(id.as_str())
                    .child(
                        self.lnk(
                            &format!("{id}-t"),
                            &Self::product_url(&p.id),
                            p.title.as_str(),
                        )
                        .class("name"),
                    )
                    .child(span("price").text(range(p)))
                    .child(span("fine").text(if p.retail_cents > cost && cost > 0 {
                        format!(
                            "Margin {}% · Retail {} · {}",
                            (p.retail_cents - cost) * 100 / cost,
                            money(p.retail_cents),
                            min_order(p)
                        )
                    } else {
                        min_order(p)
                    }))
                    .child(self.act(
                        &format!("{id}-import"),
                        &format!("/api/products/{}/import", p.id),
                        &[],
                        if on { "Remove import" } else { "Import" },
                    ))
                    .child(self.act(
                        &format!("{id}-save"),
                        &format!("/api/products/{}/favorite", p.id),
                        &[],
                        "Add to My Collection",
                    ))
                    .child(
                        self.lnk(
                            &format!("{id}-similar"),
                            &href(
                                "/trade/search",
                                &[("c", p.category.as_str()), ("f", "local")],
                            ),
                            "Find similar items",
                        )
                        .class("btn"),
                    )
                    .child(
                        self.lnk(
                            &format!("{id}-chat"),
                            &Self::chat_url(&p.supplier),
                            "Chat now",
                        )
                        .class("btn"),
                    ),
            );
        }
        self.desk("Dropshipping", "dropshipping", body)
    }
    /// `/buyer/dropshipping/order?product=<id>`: one imported product, sent to a customer.
    pub(crate) fn dropship_form(&self) -> Result<HttpResponse> {
        let s = self.s;
        let imported = s
            .imports
            .get(self.actor)
            .is_some_and(|l| l.iter().any(|p| p == self.q("product")));
        let Some(p) = s
            .listing_for(self.actor, self.q("product"))
            .filter(|p| imported && p.listed())
        else {
            return web::error(404, "this product is not in your import list");
        };
        let a = s.accounts.get(self.actor).cloned().unwrap_or_default();
        let retail = a
            .store_products
            .get(&p.id)
            .map_or_else(|| s.retail_cents(self.actor, p), |l| l.retail_cents);
        let body = vec![
            el("h1")
                .id("lead")
                .class("lead")
                .text("Order for a customer"),
            self.lnk(
                "dropship-product",
                &Self::product_url(&p.id),
                p.title.as_str(),
            )
            .class("name"),
            el("p").id("dropship-cost").class("fine").text(format!(
                "Cost {} per {} + {} shipping an order. No minimum order. {} in stock.",
                money(p.unit_price(1)),
                p.unit_word(1),
                money(DROPSHIP_SHIPPING_CENTS),
                thousands(p.stock)
            )),
            if retail > 0 {
                el("p")
                    .id("dropship-retail")
                    .class("fine")
                    .text(format!("Your store's price: {}", money(retail)))
            } else {
                empty()
            },
            form("dropship", "/api/orders", "post")
                .class("stack")
                .child(hidden("product", &p.id))
                .child(hidden("kind", super::DROPSHIP))
                .child(self.sku_select("dropship-sku", "Variant", p))
                .child(numeric("dropship-qty", "qty", "Quantity", "1"))
                .child(field(
                    "dropship-customer",
                    "customer",
                    "Customer's name",
                    "",
                ))
                .child(field(
                    "dropship-address",
                    "address",
                    "Customer's address",
                    "",
                ))
                .child(button("dropship-go", "Place the order").class("primary")),
            self.lnk("dropship-back", DROPSHIPPING, "Back to dropshipping")
                .class("fine"),
        ];
        self.desk("Order for a customer", "dropshipping", body)
    }
}
