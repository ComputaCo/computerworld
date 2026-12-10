//! No dead controls. Every page of every skin is swept: every link is followed, every form
//! and `formaction` is probed against the service's own router, and every page is audited on
//! its own for the subtler lies — a decorative `<button>`, a field outside a form, a fake
//! `role`, an inert element drawn with a pointer cursor or lighting up under one.
//!
//! The sweep only sees this site. A link that leaves it is checked in the second test: it
//! has to name a host some site in this world actually answers on.
use cw_sdk::{Service, ServiceContext};
use cw_service_common::audit::Sweep;
use cw_service_common::testkit::{self, ready_forms, site};
use cw_service_shop::ShopService;
use serde_json::Value;
use std::collections::BTreeSet;

const ACTORS: [&str; 2] = ["alice", "carol"];
const SITES: [&str; 8] = [
    "amazon",
    "ebay",
    "etsy",
    "airbnb",
    "booking",
    "uber",
    "doordash",
    "ticketmaster",
];
/// Where a sweep starts. Everything else is reached by following links.
const SEEDS: &[&str] = &["/", "/s", "/cart", "/orders", "/my-tickets", "/favorites"];
/// Links that may land on the page they sit on, because the real product's do too.
const ALLOW_SELF: &[&str] = &["wordmark"];

const SERVICE: ShopService = ShopService;
const INSTANCE: &str = "shop";

fn ctx(actor: &str) -> ServiceContext {
    testkit::ctx(actor, INSTANCE)
}
fn caller<'a>(
    state: &'a mut Value,
    actor: &'a str,
    host: &'a str,
) -> impl FnMut(&str, &str) -> (u16, String) + 'a {
    testkit::caller(&SERVICE, INSTANCE, state, actor, host)
}
fn request(
    state: &mut Value,
    actor: &str,
    host: &str,
    method: &str,
    path: &str,
    body: &str,
) -> (u16, String) {
    testkit::request(&SERVICE, INSTANCE, state, actor, host, method, path, body)
}
fn load(name: &str) -> (String, Value) {
    testkit::load(&SERVICE, INSTANCE, name)
}

#[test]
fn no_page_of_any_seeded_site_draws_a_control_that_cannot_act() {
    for name in SITES {
        let (host, seed) = load(name);
        for actor in ACTORS {
            let mut state = seed.clone();
            let mut call = caller(&mut state, actor, &host);
            let faults = Sweep::new(SEEDS, &mut call).allow_self(ALLOW_SELF).run();
            assert!(
                faults.is_empty(),
                "{name} as {actor}:\n  {}",
                faults.join("\n  ")
            );
        }
    }
}

/// The pages that carry a link off the site (an event's map link) and the ones that carry
/// the controls: every product, the cart, the orders and the favourites.
fn off_site_pages(seed: &Value) -> Vec<String> {
    let mut out: Vec<String> = SEEDS.iter().map(|s| (*s).to_owned()).collect();
    for (id, _) in seed["products"].as_object().into_iter().flatten() {
        out.push(format!("/event/{id}"));
        out.push(format!("/dp/{id}"));
    }
    out
}

#[test]
fn a_link_that_leaves_the_site_names_a_host_this_world_answers_on() {
    testkit::assert_off_site_links_answer(&SERVICE, INSTANCE, &SITES, off_site_pages);
}

/// A control with nothing to fill in — like, follow, vote, join, save, remove, checkout —
/// must not merely avoid a 404: pressing it has to work. Every form whose fields are all
/// hidden or already filled is submitted with exactly what the page put in it, on a scratch
/// copy of the state, and the answer has to be a page rather than a refusal.
#[test]
fn every_control_that_needs_no_typing_works_when_it_is_pressed() {
    testkit::assert_ready_controls_work(&SERVICE, INSTANCE, &SITES, &ACTORS, off_site_pages, 20);
}

/// alibaba.com with a world's people on it, so the sweep reaches the pages that only exist
/// once somebody has talked, asked, ordered, paid, disputed and reviewed: `carol` runs a
/// store, `alice` buys from it. `trim` keeps five of the 38 categories: the manufacturer
/// search combines category, capability, ranking and page in one address, and the sweep
/// follows every combination.
fn wholesale(trim: bool) -> (String, Value) {
    let file = site("alibaba");
    let host = file["domains"][0].as_str().unwrap().to_ascii_lowercase();
    let mut seed = file["initial_state"].clone();
    if trim {
        let keep = [
            "machinery",
            "components",
            "construction-machinery",
            "services",
        ];
        let kept = |v: &Value| keep.contains(&v["category"].as_str().unwrap_or(""));
        let products: serde_json::Map<String, Value> = seed["products"]
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, p)| kept(p))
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
    }
    let item = serde_json::json!([{"product": "linear-actuator", "title": "Linear Actuator", "qty": 5, "price_cents": 2580}]);
    cw_internet::merge(
        &mut seed,
        &serde_json::json!({
            "suppliers": {"corvane": {"members": ["carol"]}},
            "accounts": {"alice": {"name": "Alice Example", "company": "Example Robotics", "postcode": "98101",
                                   "terms_limit_cents": 900000, "terms_days": 30}},
            "favorites": {"alice": ["tft-lcd-35"]},
            "followed": {"alice": ["quillmark"]},
            "viewed": {"alice": ["servo-motor-400w"]},
            "carts": {"alice": {"tft-lcd-35": 2}},
            "coupons": {"ship20": {"collected": ["alice"], "min_cents": 1000}},
            "ai": {"alice": [{"q": "50 linear actuators", "tick": 5, "state": "done", "answer": "One listing matches.",
                              "listings": ["linear-actuator"], "suppliers": ["corvane"],
                              "steps": [{"tool": "search_listings", "query": "linear actuator", "found": 1}],
                              "web": [{"title": "Actuator basics", "url": "http://wikipedia.org/wiki/Actuator", "snippet": "What an actuator is."}]}]},
            "freight": {
                "lg-1": {"id": "lg-1", "buyer": "alice", "service": "Express", "forwarder": "Kestrel Express", "origin": "Shenzhen",
                         "destination": "Seattle", "product": "Actuators", "weight_kg": 20, "quote_cents": 18000, "status": "Unpaid", "tick": 4},
                "lg-2": {"id": "lg-2", "buyer": "alice", "service": "Sea freight", "forwarder": "Longreach Ocean Lines", "origin": "Ningbo",
                         "destination": "Seattle", "product": "Gearboxes", "weight_kg": 400, "quote_cents": 48000, "status": "To be received", "tick": 5, "paid": 6}
            },
            "products": {"linear-actuator": {"reviews": [{"id": "rv1", "author": "alice", "stars": 4, "title": "Good", "body": "As described.", "tick": 9, "order": "30005"}],
                                              "history": [{"tick": 2, "by": "carol", "what": "Changed stock 2000 to 2100"}],
                                              // Every field of the listing's form is filled, so it is pressed as drawn.
                                              "keywords": ["actuator", "12V"], "sample_cents": 3000, "sample_max": 1}},
            "conversations": {"c1": {"id": "c1", "buyer": "alice", "supplier": "corvane", "messages": {
                "m0001": {"id": "m0001", "from": "alice", "side": "buyer", "text": "Do you stock the 60mm frame?", "tick": 3},
                "m0002": {"id": "m0002", "side": "supplier", "text": "Wir haben 600 Stück.", "translation": "We have 600 pieces.", "tick": 4},
                "m0003": {"id": "m0003", "from": "carol", "side": "supplier", "text": "Shipping this week.", "tick": 5}
            }}},
            "inquiries": {
                "rfq-1": {"id": "rfq-1", "buyer": "alice", "supplier": "corvane", "product": "planetary-gearbox",
                          "title": "Planetary Gearbox", "qty": 40, "unit": "piece", "status": "Quoted", "tick": 6,
                          "quotes": {"corvane": {"price_cents": 5600, "text": "20 days", "by": "carol", "tick": 7}}},
                "rfq-2": {"id": "rfq-2", "buyer": "alice", "title": "Hub motors", "qty": 200, "unit": "piece",
                          "status": "New", "tick": 8}
            },
            "orders": {
                "30001": {"id": "30001", "buyer": "alice", "supplier": "corvane", "status": "Unpaid", "tick": 9, "total_cents": 12900, "items": item},
                "30002": {"id": "30002", "buyer": "alice", "supplier": "corvane", "status": "To be shipped", "tick": 10, "total_cents": 12900,
                          "paid": 10, "paid_with": "terms", "due": 2592000000000u64, "items": item},
                "30003": {"id": "30003", "buyer": "alice", "supplier": "corvane", "status": "To be received", "tick": 11, "total_cents": 12900,
                          "paid": 11, "paid_with": "card", "tracking": "ZX-1", "items": item},
                "30004": {"id": "30004", "buyer": "alice", "supplier": "corvane", "status": "In dispute", "tick": 12, "total_cents": 12900,
                          "paid": 12, "paid_with": "card", "tracking": "ZX-2", "items": item,
                          "dispute": {"reason": "Two were dented.", "tick": 13, "by": "alice"}},
                "30005": {"id": "30005", "buyer": "alice", "supplier": "corvane", "status": "Completed", "tick": 6, "total_cents": 12900,
                          "paid": 6, "paid_with": "card", "tracking": "ZX-0", "reviewed": true, "items": item},
                "30006": {"id": "30006", "buyer": "alice", "supplier": "corvane", "status": "Completed", "tick": 7, "total_cents": 12900,
                          "paid": 7, "paid_with": "card", "tracking": "ZX-3", "items": item},
                "30007": {"id": "30007", "buyer": "alice", "supplier": "corvane", "status": "Closed", "tick": 8, "total_cents": 12900,
                          "paid": 8, "refunded": 9, "paid_with": "card", "items": item}
            },
        "payments": {"pay-91": {"id": "pay-91", "freight": "lg-1", "purpose": "freight", "payer": "alice", "amount_cents": 12900,
                                     "method": "klarna", "status": "awaiting", "created": 12, "code": "PAY-91"},
                          "pay-92": {"id": "pay-92", "freight": "lg-1", "purpose": "freight", "payer": "alice", "amount_cents": 12900,
                                     "fee_cents": 1500, "method": "trustly", "status": "awaiting", "created": 12, "code": "PAY-92",
                                     "euro_cents": 13248, "euro_received_cents": 5000},
                          "pay-93": {"id": "pay-93", "order": "30003", "purpose": "full", "payer": "alice", "amount_cents": 12900,
                                     "fee_cents": 386, "method": "ach", "status": "returned", "created": 10, "paid": 11, "code": "PAY-93",
                                     "last4": "2210", "reference": "321080400000093",
                                     "decline": "The bank returned the debit: R10 Customer advises originator is not known or not authorized"},
                          "pay-90": {"id": "pay-90", "order": "30003", "purpose": "full", "payer": "alice", "amount_cents": 12900,
                                     "fee_cents": 386, "method": "card", "status": "paid", "created": 11, "paid": 11, "code": "PAY-90",
                                     "received_cents": 13286, "reference": "nw0000000090", "last4": "1124", "auth_code": "A1B2C3",
                                     "chargeback": "needs_response"}},
            "chargebacks": {"cbk-9": {"id": "cbk-9", "payment": "pay-90", "order": "30003", "buyer": "alice", "supplier": "corvane",
                                      "reason_code": "13.1", "amount_cents": 13286, "opened": 12, "evidence_due": 864000000000u64,
                                      "status": "needs_response"}},
            "next_order": 30008
        }),
    );
    let state = ShopService
        .initialize(seed, &ctx("alice"))
        .unwrap_or_else(|e| panic!("alibaba: {e}"));
    (host, state)
}
/// Where the wholesale sweep starts, and for the store's member the store.
const WHOLESALE_SEEDS: &[&str] = &[
    "/",
    "/factory/index.html",
    "/trade/search",
    "/ai",
    "/image-search",
    "/region",
    "/cart",
    "/message/messenger.htm",
    "/message/messenger.htm?show=actions",
    "/order/list.htm",
    "/rfq/list.htm",
    "/rfq/post.htm",
    "/favorites",
    "/account",
    "/account/settings",
    "/review/reviewList.htm",
    "/coupon/buyer_coupon_list.htm",
    "/buyer/wallet/transactionLocalization.html",
    "/payment/terms",
    "/refund/list.htm",
    "/tax",
    "/buyer/luyou/blg/buyer_market_list.htm",
    "/buyer/dropshipping/products",
    "/luyou/oa/supplement.htm",
    "/inspection",
    "/seller/start",
];
const STORE_SEEDS: &[&str] = &[
    "/seller",
    "/seller/products",
    "/seller/products/new",
    "/seller/inquiries",
    "/seller/reviews",
    "/seller/history",
];

#[test]
fn no_page_of_the_wholesale_site_draws_a_control_that_cannot_act() {
    let (host, seed) = wholesale(true);
    for actor in ACTORS {
        let mut state = seed.clone();
        let mut call = caller(&mut state, actor, &host);
        let mut seeds = WHOLESALE_SEEDS.to_vec();
        if actor == "carol" {
            seeds.extend(STORE_SEEDS);
        }
        let faults = Sweep::new(&seeds, &mut call)
            .allow_self(ALLOW_SELF)
            .limit(6000)
            .run();
        assert!(
            faults.is_empty(),
            "alibaba as {actor}:\n  {}",
            faults.join("\n  ")
        );
    }
}

/// The whole seed, one step from each starting page: every category and every featured
/// search the home page links, with all 38 categories and 24 suppliers in place.
#[test]
fn the_first_pages_of_the_whole_wholesale_seed_have_no_dead_control() {
    let (host, seed) = wholesale(false);
    let mut state = seed.clone();
    let mut call = caller(&mut state, "alice", &host);
    let faults = Sweep::new(WHOLESALE_SEEDS, &mut call)
        .allow_self(ALLOW_SELF)
        .limit(260)
        .run();
    assert!(faults.is_empty(), "alibaba:\n  {}", faults.join("\n  "));
}

#[test]
fn every_wholesale_control_that_needs_no_typing_works_when_it_is_pressed() {
    let (host, seed) = wholesale(false);
    let mut pressed = BTreeSet::new();
    for actor in ACTORS {
        let mut state = seed.clone();
        let mut paths: Vec<String> = WHOLESALE_SEEDS.iter().map(|s| (*s).to_owned()).collect();
        paths.extend(STORE_SEEDS.iter().map(|s| (*s).to_owned()));
        for order in 30001..=30007 {
            paths.push(format!("/order/{order}"));
        }
        paths.extend(
            [
                "/rfq/rfq-1",
                "/chargebacks",
                "/chargeback/cbk-9",
                "/payment/pay-90",
                "/payment/pay-91",
                "/payment/pay-92",
                "/payment/pay-93",
                "/payment/checkout?order=30001",
                "/message/messenger.htm?c=c1",
                "/supplier/quillmark",
                "/seller/products/linear-actuator",
                "/factory/index.html?q=hartbeam",
            ]
            .map(str::to_owned),
        );
        for (id, _) in seed["products"].as_object().into_iter().flatten() {
            paths.push(format!("/product-detail/{id}.html"));
        }
        for path in paths {
            let (status, body) = request(&mut state, actor, &host, "GET", &path, "");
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
                    "alibaba as {actor}, {path}: pressing #{id} ({method} {action}) answers {status}: {}",
                    answer.chars().take(200).collect::<String>()
                );
                pressed.insert(id);
            }
        }
    }
    for id in [
        "order",
        "cart",
        "checkout",
        "fav",
        "follow",
        "pay",
        "pay-terms",
        "pay-coupon-ship20",
        "inspect",
        "receive",
        "withdraw",
        "refund",
        "repay",
        "take-corvane",
        "recall-m0001",
        "read-all",
        "inbox-group",
        "inbox-unread",
        "conv-c1",
        "collect-save10",
        "lgpay-lg-1",
        "lgrecv-lg-2",
        "setup-0",
        "ds-led-strip-5m-import",
        "edit",
        "delist",
        "cats-more",
        "region-go",
        "sup-hartbeam-next",
        "float-messenger",
        "perk-2",
    ] {
        assert!(pressed.contains(id), "#{id} was never pressed: {pressed:?}");
    }
}
