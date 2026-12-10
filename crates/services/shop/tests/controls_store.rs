//! No dead controls on a store's pages. The fixture reaches every page and state of the
//! store's back office (a listing with variants and a full form, analytics with seeded
//! days, an inbox with something waiting, quotations in every state, open requests, a
//! store page with a showcase and groups, a membership bought and not, notices with and
//! without an appeal, a balance to withdraw, a feed with every kind of change, a watched
//! store, and a closed store), and the two audits `controls.rs` runs are run over it:
//! every link and form answers, and every control that needs no typing works when pressed.
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext};
use cw_service_common::audit::Sweep;
use cw_service_shop::ShopService;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const ACTORS: [&str; 2] = ["alice", "carol"];
const ALLOW_SELF: &[&str] = &["wordmark"];
const DAY: u64 = 86_400_000_000;
/// The sweep's clock: day 20, so the seeded days and notices are in their windows.
const NOW: u64 = 20 * DAY;

fn ctx(actor: &str) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: "alice-mac".into(),
        tick: NOW,
        seed: 1,
        instance: "shop".into(),
    }
}
/// One request, with a body when it is a `POST`.
fn request(
    state: &mut Value,
    actor: &str,
    host: &str,
    method: &str,
    path: &str,
    body: &str,
) -> (u16, String) {
    let mut r = HttpRequest::get(format!("http://{host}{path}"));
    if method == "POST" {
        r.method = "POST".into();
        r.headers.insert(
            "content-type".into(),
            "application/x-www-form-urlencoded".into(),
        );
        r.body = body.as_bytes().to_vec();
    }
    let reply = ShopService
        .handle(state, &ctx(actor), &r)
        .unwrap_or_else(|e| panic!("{method} {path}: {e}"));
    (
        reply.status,
        String::from_utf8(reply.body).unwrap_or_default(),
    )
}
/// A sweep's requests. A `POST` probe runs against a scratch copy, so pressing every button
/// does not change what the next page says.
fn caller<'a>(
    state: &'a mut Value,
    actor: &'a str,
    host: &'a str,
) -> impl FnMut(&str, &str) -> (u16, String) + 'a {
    move |method: &str, path: &str| {
        if method == "POST" {
            request(&mut state.clone(), actor, host, method, path, "")
        } else {
            request(state, actor, host, method, path, "")
        }
    }
}
/// The forms on a page that need nothing typed into them: every field is hidden, or a text
/// field the page already filled. `(id, method, action, encoded fields)`.
fn ready_forms(body: &str) -> Vec<(String, String, String, String)> {
    let doc = cw_web::html::parse(body);
    let mut out = Vec::new();
    for node in doc.descendants(cw_web::dom::Document::ROOT) {
        if !doc.is(node, "form") {
            continue;
        }
        let mut fields: Vec<(String, String)> = Vec::new();
        let mut waiting = false;
        for field in doc.descendants(node) {
            let tag = doc.tag(field).unwrap_or_default();
            if !matches!(tag, "input" | "textarea" | "select") {
                continue;
            }
            let value = match tag {
                "textarea" => doc.text_content(field),
                _ => doc.attr(field, "value").unwrap_or_default().to_owned(),
            };
            if doc.attr(field, "type") != Some("hidden") && value.trim().is_empty() {
                waiting = true;
            }
            if let Some(name) = doc.attr(field, "name") {
                fields.push((name.to_owned(), value));
            }
        }
        if waiting {
            continue;
        }
        let action = doc.attr(node, "action").unwrap_or_default();
        if action.is_empty() || !action.starts_with('/') {
            continue;
        }
        out.push((
            doc.attr(node, "id").unwrap_or_default().to_owned(),
            doc.attr(node, "method")
                .unwrap_or("get")
                .to_ascii_uppercase(),
            action.to_owned(),
            url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(fields.iter().map(|(k, v)| (k.as_str(), v.as_str())))
                .finish(),
        ));
    }
    out
}

/// What a store looks like in one of its three states.
#[derive(Clone, Copy, PartialEq)]
enum Store {
    /// A Gold Supplier with everything going on.
    Busy,
    /// The same store with no membership, so both tiers are on offer.
    Plain,
    /// Closed at 48 penalty points.
    Closed,
}

/// alibaba.com with `carol` running Corvane's store and `alice` buying from it, and two
/// categories of the 38, so a sweep that leaves the store's pages stays small.
fn fixture(kind: Store) -> (String, Value) {
    let path = cw_service_common::reference::reference_site_path("alibaba");
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).expect(&path)).unwrap();
    let host = file["domains"][0].as_str().unwrap().to_ascii_lowercase();
    let mut seed = file["initial_state"].clone();
    let keep = ["machinery", "construction-machinery"];
    let products: serde_json::Map<String, Value> = seed["products"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, p)| keep.contains(&p["category"].as_str().unwrap_or("")))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let suppliers: serde_json::Map<String, Value> = seed["suppliers"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(id, _)| products.values().any(|p| p["supplier"] == id.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let categories: Vec<Value> = seed["categories"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| keep.contains(&c["id"].as_str().unwrap_or("")))
        .cloned()
        .collect();
    seed["products"] = Value::Object(products);
    seed["suppliers"] = Value::Object(suppliers);
    seed["categories"] = Value::Array(categories);
    let item = json!([{"product": "linear-actuator", "title": "Linear Actuator", "qty": 5, "price_cents": 2580}]);
    let line = |id: &str, from: &str, side: &str, tick: u64| json!({"id": id, "from": from, "side": side, "text": "Do you stock the 60mm frame?", "tick": tick});
    let quote = |by: &str, price: u64, until: u64| json!({"price_cents": price, "text": "FOB", "by": by, "tick": 12 * DAY, "valid_until": until});
    let event = |n: u64, supplier: &str, product: &str, kind: &str, from: &str, to: &str| {
        json!({"n": n, "tick": n * DAY, "supplier": supplier, "product": product,
               "title": format!("Listing {product}"), "kind": kind, "from": from, "to": to})
    };
    let points = if kind == Store::Closed { 16 } else { 3 };
    cw_internet::merge(
        &mut seed,
        &json!({
            "rails": {"host": "alibaba.com", "merchant": "ALIBABA.COM", "supplier_fee_bps": 250,
                "bank": {"host": "meridianbank.com", "account": "acct-funds", "routing": "021000021",
                         "number": "4400112233", "holder": "Alibaba.com client funds", "bank": "Meridian Bank"}},
            "accounts": {"alice": {"name": "Alice Example", "company": "Example Robotics", "postcode": "98101"},
                         "carol": {"name": "Carol Example"}},
            "suppliers": {
                "corvane": {
                    "members": ["carol"],
                    "verified": false,
                    "membership": if kind == Store::Plain {
                        json!({"quotes": {"2026-10": 2}})
                    } else {
                        json!({"tier": "gold", "since": DAY, "renews": 366 * DAY, "quotes": {"2026-10": 2}})
                    },
                    "payout": {"routing": "026009593", "number": "7711223344", "name": "Corvane Motion"},
                    "balance_cents": 133_965,
                    "withdrawals": [{"amount_cents": 5000, "tick": 3 * DAY, "by": "carol", "status": "Sent",
                                     "reference": "091000019000077"},
                                    {"amount_cents": 700, "tick": 4 * DAY, "by": "carol", "status": "Returned"}],
                    "watching": ["hartbeam"],
                    "page": {"banner": "Motion parts, shipped in 10 days",
                             "intro": "We wind, machine and test every unit in Suzhou.",
                             "showcase": ["planetary-gearbox", "servo-motor-400w"],
                             "groups": {"Rotary": ["servo-motor-400w", "planetary-gearbox"], "Linear": ["linear-actuator"]}}
                }
            },
            "products": {
                // Every field of the edit form is filled, so the form is pressed as drawn.
                "linear-actuator": {
                    "keywords": ["actuator", "12V", "linear"], "sample_cents": 3000, "sample_max": 2,
                    "skus": [{"id": "v1", "name": "300 mm stroke", "extra_cents": 0, "stock": 1500},
                             {"id": "v2", "name": "500 mm stroke", "extra_cents": 450, "stock": 600}],
                    "history": [{"tick": 2 * DAY, "by": "carol", "what": "Changed stock 2000 to 2100"}],
                    "reviews": [{"id": "rv1", "author": "alice", "stars": 4, "title": "Good", "body": "As described.",
                                 "tick": 9 * DAY, "order": "30002"}]
                },
                "planetary-gearbox": {"status": "delisted"},
                // Another store in the same category, to stand beside in the analytics.
                "rival-actuator": {"id": "rival-actuator", "supplier": "hartbeam", "category": "machinery",
                    "title": "Linear Actuator 24V, 200mm", "price_cents": 2400, "moq": 5, "stock": 900,
                    "price_tiers": [{"min_qty": 5, "price_cents": 2400}]}
            },
            "stats": {
                "linear-actuator": {"2026-10-01": {"impressions": 120, "views": 14, "inquiries": 2, "orders": 1,
                                                   "units": 5, "revenue_cents": 12_900}},
                "rival-actuator": {"2026-10-02": {"impressions": 300, "views": 30, "orders": 1,
                                                  "units": 20, "revenue_cents": 48_000}}
            },
            "conversations": {
                "c1": {"id": "c1", "buyer": "alice", "supplier": "corvane", "product": "linear-actuator", "messages": {
                    "m0001": line("m0001", "alice", "buyer", 10 * DAY),
                    "m0002": line("m0002", "carol", "supplier", 10 * DAY + DAY / 12)}},
                "c2": {"id": "c2", "buyer": "bob", "supplier": "corvane", "messages": {
                    "m0001": line("m0001", "bob", "buyer", 18 * DAY)}}
            },
            "inquiries": {
                "rfq-1": {"id": "rfq-1", "buyer": "alice", "supplier": "corvane", "product": "servo-motor-400w",
                          "title": "400W AC Servo Motor", "qty": 40, "unit": "piece", "status": "New", "tick": 19 * DAY},
                "rfq-2": {"id": "rfq-2", "buyer": "alice", "title": "Hub motors", "qty": 200, "unit": "piece",
                          "status": "Quoted", "tick": 19 * DAY, "category": "machinery", "destination": "Seattle, US",
                          "quotes": {"corvane": quote("carol", 3850, 0)}},
                "rfq-3": {"id": "rfq-3", "buyer": "alice", "title": "Excavator buckets", "qty": 12, "unit": "piece",
                          "status": "New", "tick": 20 * DAY - DAY / 4, "category": "construction-machinery"},
                "rfq-4": {"id": "rfq-4", "buyer": "alice", "title": "Lapsed quote", "qty": 10, "unit": "piece",
                          "status": "Quoted", "tick": 11 * DAY, "closed": 15 * DAY,
                          "quotes": {"corvane": quote("carol", 900, 14 * DAY)}},
                "rfq-5": {"id": "rfq-5", "buyer": "alice", "title": "Taken quote", "qty": 5, "unit": "piece",
                          "status": "Ordered", "tick": 11 * DAY, "quotes": {"corvane": quote("carol", 2580, 0)}},
                "rfq-6": {"id": "rfq-6", "buyer": "alice", "title": "Lost quote", "qty": 5, "unit": "piece",
                          "status": "Ordered", "tick": 11 * DAY,
                          "quotes": {"corvane": quote("carol", 2580, 0), "hartbeam": quote("", 2400, 0)}}
            },
            "documents": {"QT-1": {"id": "QT-1", "kind": "quotation", "supplier": "corvane", "buyer": "alice",
                "by": "carol", "tick": 13 * DAY, "conversation": "c1",
                "lines": [{"title": "Linear actuator", "qty": 50, "unit": "piece", "price_cents": 2290}]}},
            "orders": {
                "30001": {"id": "30001", "buyer": "alice", "supplier": "corvane", "status": "Unpaid", "tick": 12 * DAY,
                          "total_cents": 12_900, "items": item, "inquiry": "rfq-5"},
                "30002": {"id": "30002", "buyer": "alice", "supplier": "corvane", "status": "Completed", "tick": 6 * DAY,
                          "total_cents": 137_400, "paid": 6 * DAY, "paid_with": "card", "tracking": "ZX-0", "reviewed": true,
                          "items": item,
                          "trade": {"payout": {"status": "Held", "amount_cents": 133_965, "fee_cents": 3435, "tick": 9 * DAY}}},
                "30003": {"id": "30003", "buyer": "alice", "supplier": "corvane", "status": "Completed", "tick": 7 * DAY,
                          "total_cents": 20_000, "paid": 7 * DAY, "paid_with": "card", "tracking": "ZX-3", "items": item,
                          "trade": {"payout": {"status": "Sent", "amount_cents": 19_500, "fee_cents": 500,
                                               "tick": 10 * DAY, "reference": "091000019000042"}}},
                "30004": {"id": "30004", "buyer": "alice", "supplier": "hartbeam", "status": "Unpaid", "tick": 12 * DAY,
                          "total_cents": 12_000, "inquiry": "rfq-6"}
            },
            "next_order": 30005,
            "security": {"notices": {
                "n1": {"id": "n1", "actor": "carol", "kind": "warning", "reason": "A listing named another maker's brand.",
                       "tick": 19 * DAY, "points": points},
                "n2": {"id": "n2", "actor": "carol", "kind": "warning", "reason": "A dispute decision was not followed.",
                       "tick": 10 * DAY, "points": points, "acknowledged": 11 * DAY,
                       "appeal": "We refunded the buyer on the day.", "appeal_tick": 11 * DAY, "appeal_state": "Rejected"},
                "n3": {"id": "n3", "actor": "carol", "kind": "warning", "reason": "Evidence in a dispute was not genuine.",
                       "tick": 12 * DAY, "points": points, "appeal": "It was the carrier's own scan.",
                       "appeal_tick": 13 * DAY, "appeal_state": if kind == Store::Closed { "Submitted" } else { "Upheld" }}
            }},
            "monitor": {"next": 9, "events": [
                event(1, "corvane", "linear-actuator", "price", "$19.80-25.80", "$18.80-24.80"),
                event(2, "corvane", "linear-actuator", "stock", "2000", "2100"),
                event(3, "corvane", "linear-actuator", "moq", "5", "10"),
                event(4, "corvane", "servo-motor-400w", "title", "Servo Motor", "400W AC Servo Motor"),
                event(5, "corvane", "planetary-gearbox", "delisted", "On sale", "Delisted"),
                event(6, "corvane", "planetary-gearbox", "relisted", "Delisted", "On sale"),
                event(7, "hartbeam", "mini-excavator-1t", "price", "$4200.00", "$3990.00"),
                event(8, "hartbeam", "skid-loader", "new", "", "$9000.00, minimum order 1, stock 4"),
                event(9, "hartbeam", "skid-loader", "removed", "$9000.00, minimum order 1, stock 4", "")
            ]}
        }),
    );
    let state = ShopService
        .initialize(seed, &ctx("alice"))
        .unwrap_or_else(|e| panic!("alibaba: {e}"));
    (host, state)
}
/// Every page of the store, and the pages of a listing, a day-by-day table, a category of
/// requests, one store's and one kind's feed, a listing's changes and a removed listing's.
const STORE_PAGES: &[&str] = &[
    "/seller",
    "/seller/products",
    "/seller/products/new",
    "/seller/products/linear-actuator",
    "/seller/products/planetary-gearbox",
    "/seller/analytics",
    "/seller/analytics?days=7",
    "/seller/analytics?days=90&product=linear-actuator",
    "/seller/inquiries",
    "/seller/quotations",
    "/seller/rfq",
    "/seller/rfq?c=machinery",
    "/seller/store",
    "/seller/membership",
    "/seller/notices",
    "/seller/funds",
    "/seller/monitor",
    "/seller/monitor?store=mine",
    "/seller/monitor?store=hartbeam&kind=price",
    "/seller/monitor?product=linear-actuator",
    "/seller/monitor?product=skid-loader",
    "/seller/reviews",
    "/seller/history",
    "/supplier/corvane",
    "/supplier/hartbeam",
    "/payment/checkout?membership=corvane",
];

#[test]
fn no_page_of_a_store_draws_a_control_that_cannot_act() {
    // The busy store is swept far past its own pages; the other two states differ from it
    // on the store's pages only, which are the first a sweep reads.
    for (kind, far) in [(Store::Busy, 500), (Store::Plain, 60), (Store::Closed, 120)] {
        let (host, seed) = fixture(kind);
        for actor in ACTORS {
            let mut state = seed.clone();
            let mut call = caller(&mut state, actor, &host);
            // The buyer starts where a buyer meets a store; the pages under `/seller` are
            // not hers, and the sweep would report their 404 as a fault.
            let seeds: &[&str] = if actor == "carol" {
                STORE_PAGES
            } else {
                &[
                    "/supplier/corvane",
                    "/supplier/hartbeam",
                    "/factory/index.html",
                ]
            };
            // A buyer's order and inquiry pages still link the listings of a closed store,
            // which are off sale: those pages are the order core's and the sourcing part's.
            let off_sale: &[&str] = if kind == Store::Closed {
                &[
                    "/product-detail/linear-actuator.html",
                    "/product-detail/servo-motor-400w.html",
                    "/product-detail/planetary-gearbox.html",
                ]
            } else {
                &[]
            };
            let faults = Sweep::new(seeds, &mut call)
                .allow_self(ALLOW_SELF)
                .skip(off_sale)
                .limit(far)
                .run();
            assert!(
                faults.is_empty(),
                "a store as {actor}:\n  {}",
                faults.join("\n  ")
            );
        }
    }
}

#[test]
fn every_store_control_that_needs_no_typing_works_when_it_is_pressed() {
    let mut pressed = BTreeSet::new();
    for kind in [Store::Busy, Store::Plain, Store::Closed] {
        let (host, seed) = fixture(kind);
        for actor in ACTORS {
            let mut state = seed.clone();
            for path in STORE_PAGES {
                let (status, body) = request(&mut state, actor, &host, "GET", path, "");
                if status != 200 || !body.starts_with("<!DOCTYPE html>") {
                    continue;
                }
                for (id, method, action, fields) in ready_forms(&body) {
                    let mut scratch = state.clone();
                    let target = if method == "GET" && !fields.is_empty() {
                        format!("{action}?{fields}")
                    } else {
                        action.clone()
                    };
                    let (status, answer) =
                        request(&mut scratch, actor, &host, &method, &target, &fields);
                    assert!(
                        status < 400,
                        "a store as {actor}, {path}: pressing #{id} ({method} {action}) answers \
                         {status}: {}",
                        answer.chars().take(200).collect::<String>()
                    );
                    pressed.insert(id);
                }
            }
        }
    }
    for id in [
        "edit",
        "delist",
        "relist",
        "var-v1",
        "var-v2",
        "unvar-v1",
        "page",
        "first-servo-motor-400w",
        "unshow-planetary-gearbox",
        "show-linear-actuator",
        "ungrp-0-linear-actuator",
        "delgrp-1",
        "buy-gold",
        "buy-gold-plus",
        "audit-request",
        "ack-n1",
        "bank",
        "withdraw",
        "unwatch-hartbeam",
        "watch",
        "follow",
    ] {
        assert!(pressed.contains(id), "#{id} was never pressed: {pressed:?}");
    }
}

/// The fixture is what it says: each state of the store is reached.
#[test]
fn the_fixture_reaches_every_state() {
    let (host, mut state) = fixture(Store::Busy);
    let page = |state: &mut Value, path: &str| request(state, "carol", &host, "GET", path, "").1;
    let has = |body: &str, id: &str| !cw_web::html::parse(body).by_id(id).is_empty();
    let quotations = page(&mut state, "/seller/quotations");
    for state_of in [
        "Open",
        "Taken as an order",
        "Lapsed",
        "Lost to another store",
    ] {
        assert!(quotations.contains(state_of), "{state_of}");
    }
    let inbox = page(&mut state, "/seller/inquiries");
    assert!(has(&inbox, "inq-rfq-1") && has(&inbox, "wait-c2"));
    let market = page(&mut state, "/seller/rfq");
    assert!(
        has(&market, "inq-rfq-2-mine") && has(&market, "inq-rfq-3") && has(&market, "rc-machinery")
    );
    let notices = page(&mut state, "/seller/notices");
    assert!(
        has(&notices, "appeal-n1")
            && has(&notices, "nt-n2-appeal")
            && has(&notices, "nt-n3-appeal")
    );
    let funds = page(&mut state, "/seller/funds");
    assert!(has(&funds, "withdraw") && has(&funds, "po-30002-amount") && has(&funds, "wd-1-state"));
    let monitor = page(&mut state, "/seller/monitor");
    for n in 1..=9 {
        assert!(has(&monitor, &format!("ev-{n}-kind")), "event {n}");
    }
    assert!(has(&monitor, "wl-mini-excavator-1t-price"));
    let analytics = page(
        &mut state,
        "/seller/analytics?days=90&product=linear-actuator",
    );
    assert!(has(&analytics, "day-2026-10-01-imp") && has(&analytics, "cmp-leader-rev"));
    let (_, mut closed) = fixture(Store::Closed);
    for path in [
        "/seller",
        "/seller/monitor",
        "/seller/notices",
        "/seller/funds",
    ] {
        assert!(has(&page(&mut closed, path), "closure"), "{path}");
    }
}
