//! No dead controls on the pages of an order's life after payment: the order page at
//! every step for both sides, the refunds, reviews, logistics and inspection pages.
//! Every link is followed, every form is probed, and every control that needs nothing
//! typed is pressed and has to work.
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext};
use cw_service_common::audit::Sweep;
use cw_service_shop::ShopService;
use serde_json::Value;
use std::collections::BTreeSet;

#[path = "fixtures/trade.rs"]
mod trade;

const BUYER: &str = "alice";
const SELLER: &str = "carol";
const NOW: u64 = 120 * trade::DAY;
const HOST: &str = "alibaba.com";

fn ctx(actor: &str) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: format!("{actor}-mac"),
        tick: NOW,
        seed: 1,
        instance: "alibaba".into(),
    }
}
fn load() -> Value {
    let path = cw_service_common::reference::reference_site_path("alibaba");
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).expect(&path)).unwrap();
    let mut seed = file["initial_state"].clone();
    cw_internet::merge(&mut seed, &trade::overlay(BUYER, SELLER, NOW));
    ShopService
        .initialize(seed, &ctx(BUYER))
        .unwrap_or_else(|e| panic!("alibaba: {e}"))
}
/// One request, with a body when it is a `POST`.
fn request(state: &mut Value, actor: &str, method: &str, path: &str, body: &str) -> (u16, String) {
    let mut r = HttpRequest::get(format!("http://{HOST}{path}"));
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
        String::from_utf8_lossy(&reply.body).into_owned(),
    )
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

/// Every page of this part, for the buyer and for the store, and whatever each links: no
/// link that leads nowhere, no form whose action is not a route, no page that fails the
/// audit of its own controls. The sweep goes a little past these pages, into what they
/// link, and stops there: the rest of the site has its own sweep.
#[test]
fn no_page_of_an_orders_life_draws_a_control_that_cannot_act() {
    let seed = load();
    let (buyer, store) = trade::pages();
    for (actor, pages) in [(BUYER, buyer), (SELLER, store)] {
        let mut state = seed.clone();
        let mut call = |method: &str, path: &str| -> (u16, String) {
            // A probe of a form runs on a scratch copy, so pressing every button does not
            // change what the next page says.
            if method == "POST" {
                request(&mut state.clone(), actor, method, path, "")
            } else {
                request(&mut state, actor, method, path, "")
            }
        };
        let seeds: Vec<&str> = pages.iter().map(String::as_str).collect();
        let faults = Sweep::new(&seeds, &mut call)
            .allow_self(&["wordmark"])
            .limit(seeds.len() + 40)
            .run();
        assert!(
            faults.is_empty(),
            "alibaba as {actor}:\n  {}",
            faults.join("\n  ")
        );
    }
}

#[test]
fn every_control_of_an_orders_life_that_needs_no_typing_works_when_it_is_pressed() {
    let seed = load();
    let (buyer, store) = trade::pages();
    let mut pressed = BTreeSet::new();
    for (actor, pages) in [(BUYER, buyer), (SELLER, store)] {
        let mut state = seed.clone();
        for path in pages {
            let (status, body) = request(&mut state, actor, "GET", &path, "");
            assert_eq!(status, 200, "{path} as {actor}");
            cw_service_common::html::validate_strict(&body)
                .unwrap_or_else(|e| panic!("{path} as {actor}: {e}"));
            for (id, method, action, fields) in ready_forms(&body) {
                let mut scratch = state.clone();
                let target = if method == "GET" && !fields.is_empty() {
                    format!("{action}?{fields}")
                } else {
                    action.clone()
                };
                let (status, answer) = request(&mut scratch, actor, &method, &target, &fields);
                assert!(
                    status < 400,
                    "alibaba as {actor}, {path}: pressing #{id} ({method} {action}) answers {status}: {}",
                    answer.chars().take(200).collect::<String>()
                );
                pressed.insert(format!("{actor}:{id}"));
            }
        }
    }
    for id in [
        "alice:confirm",
        "alice:decline",
        "carol:revise",
        "alice:pay",
        "alice:pay-balance",
        "carol:ready",
        "alice:inspect",
        "alice:inspect-monitoring",
        "alice:inspect-premium-loading",
        "alice:inspect-31003",
        "alice:insp-pay",
        "alice:insp-cancel",
        "alice:dispute-inspection",
        "carol:handover",
        "alice:pay-duties",
        "alice:receive",
        "alice:postpone",
        "carol:postpone",
        "alice:cancel",
        "alice:compensation",
        "alice:accept-p1",
        "alice:withdraw",
        "alice:escalate",
        "carol:escalate",
        "carol:refund",
        "alice:quote",
        "alice:book-express",
        "alice:book-air",
        "alice:book-sea",
        "alice:lgpay-lg-12",
        "alice:lgcancel-lg-12",
        "alice:lgcancel-lg-14",
        "alice:lgrecv-lg-13",
    ] {
        assert!(pressed.contains(id), "#{id} was never pressed: {pressed:?}");
    }
}

/// Each page shows the controls its state calls for and no others: what is on the buyer's
/// page of one order is not on the store's, and a step that is not due has no button.
#[test]
fn each_side_sees_its_own_controls_at_each_step() {
    let mut state = load();
    let has = |body: &str, id: &str| !cw_web::html::parse(body).by_id(id).is_empty();
    let mut page = |actor: &str, order: u32| {
        request(&mut state, actor, "GET", &format!("/order/{order}"), "").1
    };
    for (order, buyer, store) in [
        (
            31001,
            &["confirm", "change", "decline", "term-change"][..],
            &["revise", "term-change"][..],
        ),
        (31002, &["pay"][..], &[][..]),
        (
            31003,
            &["cancel", "inspect", "inspect-advanced"][..],
            &["production", "ready", "ship"][..],
        ),
        (
            31004,
            &[
                "pay-balance",
                "insp-pay",
                "insp-cancel",
                "prod-0-file",
                "ready-line",
            ][..],
            &["ship-wait", "production", "prod-1"][..],
        ),
        (
            31005,
            &[
                "cancel",
                "dispute-inspection",
                "insp-late",
                "freight-line",
                "insp-report",
            ][..],
            &["handover"][..],
        ),
        (31006, &["book-freight", "inspect"][..], &["ship-wait"][..]),
        (
            31007,
            &["pay-duties", "customs-amount", "postpone", "trk-2"][..],
            &["customs-status", "postpone"][..],
        ),
        (
            31008,
            &["customs-hold", "customs-doc"][..],
            &["customs-hold"][..],
        ),
        (
            31009,
            &[
                "receive",
                "postpone",
                "compensation",
                "trk-delivered",
                "dispute",
            ][..],
            &["trk-delivered", "postpone"][..],
        ),
        (
            31010,
            &[
                "accept-p1",
                "withdraw",
                "escalate",
                "evidence",
                "evi-0-file",
                "prop-p1",
            ][..],
            &["refund", "propose", "reject", "escalate", "evidence"][..],
        ),
        (
            31011,
            &["withdraw", "evidence", "case-status"][..],
            &["refund", "evidence"][..],
        ),
        (31012, &["return", "withdraw"][..], &["case-status"][..]),
        (
            31013,
            &["review", "dispute", "dispute-after", "case-1", "claim"][..],
            &["payout", "case-1", "claim"][..],
        ),
        (
            31014,
            &["reviewed", "review-reply"][..],
            &["reviewed", "review-reply"][..],
        ),
        (31015, &["claim"][..], &["claim"][..]),
        (31016, &["pay-balance", "received"][..], &["received"][..]),
        (31017, &["insp-status"][..], &["ship-wait"][..]),
    ] {
        let (mine, theirs) = (page(BUYER, order), page(SELLER, order));
        for id in buyer {
            assert!(
                has(&mine, id),
                "order {order}: the buyer's page has no #{id}"
            );
        }
        for id in store {
            assert!(
                has(&theirs, id),
                "order {order}: the store's page has no #{id}"
            );
        }
        // The buyer's own steps are never on the store's page, nor the store's on the buyer's.
        for id in [
            "confirm",
            "pay",
            "pay-balance",
            "receive",
            "cancel",
            "compensation",
            "dispute",
            "withdraw",
            "return",
            "review",
            "inspect",
            "insp-pay",
            "pay-duties",
            "customs-doc",
            "book-freight",
        ] {
            assert!(
                !has(&theirs, id),
                "order {order}: the store's page has the buyer's #{id}"
            );
        }
        for id in [
            "revise",
            "production",
            "ready",
            "ship",
            "handover",
            "refund",
            "propose",
            "reject",
            "payout",
        ] {
            assert!(
                !has(&mine, id),
                "order {order}: the buyer's page has the store's #{id}"
            );
        }
    }
    // Nothing to receive, review or dispute where it is not due.
    assert!(!has(&page(BUYER, 31007), "receive"), "duties are due");
    assert!(!has(&page(BUYER, 31008), "receive"), "held at customs");
    assert!(!has(&page(BUYER, 31016), "receive"), "already received");
    assert!(!has(&page(BUYER, 31015), "review") && !has(&page(BUYER, 31015), "dispute"));
    assert!(!has(&page(BUYER, 31014), "review"), "one review an order");
    assert!(
        !has(&page(SELLER, 31012), "refund"),
        "the refund waits for the return"
    );
    assert!(
        !has(&page(SELLER, 31011), "propose"),
        "the platform has the case"
    );
}
