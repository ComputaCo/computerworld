//! No dead controls in the messenger's fuller parts: a thread with a file, every kind of
//! card, a reply, marks and automatic lines; each panel under it; a group chat; a
//! quotation's and a proforma invoice's page; and a store's messenger settings. The same
//! two audits `controls.rs` runs: a sweep from these pages for each person, and every
//! control that needs no typing pressed as the page rendered it.
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext};
use cw_service_common::audit::Sweep;
use cw_service_shop::ShopService;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const HOST: &str = "alibaba.com";
/// `alice` buys, `carol` runs the store, `dave` was added to the chat on the buyer's side.
const ACTORS: [&str; 3] = ["alice", "carol", "dave"];
const ALLOW_SELF: &[&str] = &["wordmark"];
const CHAT: &str = "/message/messenger.htm";

fn ctx(actor: &str) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: "alice-mac".into(),
        tick: 12,
        seed: 1,
        instance: "shop".into(),
    }
}
/// alibaba.com with five categories and a conversation that uses everything.
fn fixture() -> Value {
    let path = cw_service_common::reference::reference_site_path("alibaba");
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).expect(&path)).unwrap();
    let mut seed = file["initial_state"].clone();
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
    let item = json!([{"product": "linear-actuator", "title": "Linear Actuator", "qty": 5, "price_cents": 2580}]);
    let line = json!([{"title": "Linear Actuator", "product": "linear-actuator", "qty": 50, "unit": "piece", "price_cents": 2290}]);
    cw_internet::merge(
        &mut seed,
        &json!({
            "suppliers": {"corvane": {"members": ["carol"],
                "messenger": {"welcome": "Welcome to Corvane.", "auto_reply": "We answer within 6 hours."}}},
            "accounts": {
                "alice": {"name": "Alice Example", "company": "Example Robotics", "postcode": "98101"},
                "dave": {"name": "Dave Example", "company": "Example Robotics"},
                "erin": {"name": "Erin Example", "company": "Example Test Lab"}
            },
            "viewed": {"alice": ["servo-motor-400w"]},
            "favorites": {"alice": ["planetary-gearbox"]},
            "rails": {"bank": {"host": "bank.example", "account": "acct-1", "routing": "021000021",
                               "number": "000123456789", "holder": "Client Funds", "bank": "Harbor National Bank"}},
            "inquiries": {"rfq-2": {"id": "rfq-2", "buyer": "alice", "title": "Hub motors", "qty": 200, "unit": "piece",
                                     "status": "New", "tick": 8}},
            "orders": {
                "30001": {"id": "30001", "buyer": "alice", "supplier": "corvane", "status": "Unpaid", "tick": 9,
                          "total_cents": 12900, "items": item},
                "30002": {"id": "30002", "buyer": "alice", "supplier": "corvane", "status": "To be confirmed", "tick": 10,
                          "total_cents": 12900, "items": item, "trade": {"drafted_by": "carol", "drafted": 10}}
            },
            "next_order": 30003,
            "documents": {
                "QT-1": {"id": "QT-1", "kind": "quotation", "supplier": "corvane", "buyer": "alice", "by": "carol", "tick": 6,
                         "conversation": "c1", "lines": line, "shipping_cents": 8000, "incoterm": "FOB", "lead_days": 18,
                         "deposit_percent": 30, "valid_until": 864000000000u64, "notes": "Cartons of 20."},
                "QT-2": {"id": "QT-2", "kind": "quotation", "supplier": "corvane", "buyer": "alice", "by": "carol", "tick": 6,
                         "conversation": "c1", "lines": line, "order": "30001"},
                "PI-1": {"id": "PI-1", "kind": "invoice", "supplier": "corvane", "buyer": "alice", "by": "carol", "tick": 7,
                         "conversation": "c1", "order": "30001", "lines": line, "deposit_percent": 30}
            },
            "conversations": {
                "c1": {"id": "c1", "buyer": "alice", "supplier": "corvane", "title": "Actuators",
                       "members": {"dave": "buyer", "erin": "supplier"}, "rating": 4, "rated": 9, "messages": {
                    "m0001": {"id": "m0001", "side": "supplier", "text": "Welcome to Corvane.", "tick": 2, "auto": true, "read": true},
                    "m0002": {"id": "m0002", "from": "alice", "side": "buyer", "text": "Do you stock the 60mm frame?", "tick": 3, "read": true},
                    "m0003": {"id": "m0003", "side": "supplier", "text": "Wir haben 600 Stück.", "translation": "We have 600 pieces.",
                              "tick": 4, "read": true, "reply_to": "m0002", "feedback": {"alice": "helpful", "dave": "unhelpful"}},
                    "m0004": {"id": "m0004", "from": "carol", "side": "supplier", "text": "The drawing.", "tick": 5, "read": true,
                              "attachment": {"name": "drawing.txt", "mime": "text/plain", "size": 12, "print": "0000000000000000",
                                             "data": "Rk9CIFNoYW5naGFp"}},
                    "m0005": {"id": "m0005", "from": "carol", "side": "supplier", "tick": 6, "card": {"kind": "product", "id": "linear-actuator"}},
                    "m0006": {"id": "m0006", "from": "carol", "side": "supplier", "tick": 6, "card": {"kind": "quotation", "id": "QT-1"}},
                    "m0007": {"id": "m0007", "from": "carol", "side": "supplier", "tick": 7, "card": {"kind": "invoice", "id": "PI-1"}},
                    "m0008": {"id": "m0008", "from": "carol", "side": "supplier", "tick": 8, "card": {"kind": "order", "id": "30002"}},
                    "m0009": {"id": "m0009", "from": "alice", "side": "buyer", "tick": 9, "card": {"kind": "rfq", "id": "rfq-2"}},
                    "m0010": {"id": "m0010", "from": "dave", "side": "buyer", "text": "Is IP65 possible?", "tick": 10},
                    "m0011": {"id": "m0011", "from": "alice", "side": "buyer", "text": "And in grey?", "tick": 11},
                    "m0012": {"id": "m0012", "from": "carol", "side": "supplier", "text": "Both, yes.", "tick": 11},
                    "m0013": {"id": "m0013", "from": "erin", "side": "supplier", "tick": 11, "recalled": true}
                }},
                "c2": {"id": "c2", "buyer": "alice", "supplier": "hartbeam", "messages": {}}
            }
        }),
    );
    ShopService
        .initialize(seed, &ctx("alice"))
        .unwrap_or_else(|e| panic!("alibaba: {e}"))
}
/// The pages of this part, in every state the fixture reaches.
fn pages() -> Vec<String> {
    let mut out: Vec<String> = [
        "",
        "?c=c1",
        "?c=c1&t=m0003",
        "?c=c1&reply=m0003",
        "?c=c1&show=product",
        "?c=c1&show=order",
        "?c=c1&show=quote",
        "?c=c1&show=invoice",
        "?c=c1&show=draft",
        "?c=c1&show=group",
        "?c=c1&show=rate",
        "?c=c2",
        "?c=c2&show=group",
        "?c=c2&show=product",
        "?show=actions",
    ]
    .iter()
    .map(|q| format!("{CHAT}{q}"))
    .collect();
    out.extend(
        [
            "/doc/QT-1",
            "/doc/QT-2",
            "/doc/PI-1",
            "/seller/messenger-settings",
        ]
        .map(str::to_owned),
    );
    out
}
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
        String::from_utf8(reply.body).unwrap_or_default(),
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

#[test]
fn every_page_of_the_fixture_is_there_for_the_people_it_is_for() {
    let seed = fixture();
    for actor in ACTORS {
        let mut state = seed.clone();
        for path in pages() {
            let (status, body) = request(&mut state, actor, "GET", &path, "");
            // A document is its buyer's and its store's; the added person has no part in it.
            let expected = if actor == "dave" && path.starts_with("/doc/") {
                404
            } else {
                200
            };
            assert_eq!(status, expected, "{path} as {actor}");
            if status == 200 {
                cw_service_common::html::validate_strict(&body)
                    .unwrap_or_else(|e| panic!("{path} as {actor}: {e}"));
            }
        }
    }
}

#[test]
fn no_page_of_the_messenger_or_a_document_draws_a_control_that_cannot_act() {
    let seed = fixture();
    for actor in ACTORS {
        let mut state = seed.clone();
        let mut call = |method: &str, path: &str| {
            // A probe runs on a scratch copy, so pressing every button changes no page.
            if method == "POST" {
                let mut scratch = state.clone();
                request(&mut scratch, actor, method, path, "")
            } else {
                request(&mut state, actor, method, path, "")
            }
        };
        let all = pages();
        let seeds: Vec<&str> = all
            .iter()
            .filter(|p| !(actor == "dave" && p.starts_with("/doc/")))
            .map(String::as_str)
            .collect();
        let faults = Sweep::new(&seeds, &mut call)
            .allow_self(ALLOW_SELF)
            .limit(220)
            .run();
        assert!(
            faults.is_empty(),
            "alibaba as {actor}:\n  {}",
            faults.join("\n  ")
        );
    }
}

#[test]
fn every_messenger_control_that_needs_no_typing_works_when_it_is_pressed() {
    let seed = fixture();
    let mut pressed = BTreeSet::new();
    for actor in ACTORS {
        let mut state = seed.clone();
        for path in pages() {
            let (status, body) = request(&mut state, actor, "GET", &path, "");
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
                let (status, answer) = request(&mut scratch, actor, &method, &target, &fields);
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
        "chat-product",
        "chat-order",
        "chat-quote",
        "chat-invoice",
        "chat-draft",
        "chat-group",
        "chat-rate",
        "chat-settings",
        "send-product-servo-motor-400w",
        "send-product-planetary-gearbox",
        "send-product-linear-actuator",
        "send-order-30001",
        "send-order-30002",
        "invoice-order-30001",
        "helpful-m0003",
        "unhelpful-m0003",
        "helpful-m0010",
        "recall-m0010",
        "recall-m0011",
        "recall-m0012",
        "remove-dave",
        "remove-erin",
        "group-leave",
        "group-title",
        "rate-1",
        "rate-5",
        "doc-order",
        "doc-draft",
        "mset",
        "conv-c1",
        "read-all",
    ] {
        assert!(pressed.contains(id), "#{id} was never pressed: {pressed:?}");
    }
}
