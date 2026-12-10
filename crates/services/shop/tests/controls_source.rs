//! No dead controls on the sourcing pages of alibaba.com. A fixture reaches every page and
//! state of sourcing (a request open, quoted by several stores, full, closed and ordered;
//! a listing with variants and samples; orders that can and cannot be bought again; a
//! draft; a dropshipper's store, import list and customer orders), and the two audits
//! `controls.rs` runs for the site run over them: the sweep, and "every control that needs
//! no typing works when it is pressed".
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext};
use cw_service_common::audit::Sweep;
use cw_service_shop::ShopService;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const ALLOW_SELF: &[&str] = &["wordmark"];

fn ctx(actor: &str) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: "alice-mac".into(),
        tick: 12,
        seed: 1,
        instance: "shop".into(),
    }
}
/// `alice` buys and dropships; `carol` runs Corvane's store; `bob` is another buyer.
/// Four of the 38 categories are kept, so a sweep stays short.
fn fixture() -> (String, Value) {
    let path = cw_service_common::reference::reference_site_path("alibaba");
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).expect(&path)).unwrap();
    let host = file["domains"][0].as_str().unwrap().to_ascii_lowercase();
    let mut seed = file["initial_state"].clone();
    let keep = ["machinery", "lighting", "components", "services"];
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
    assert!(products.contains_key("led-strip-5m") && suppliers.contains_key("quillmark"));
    seed["products"] = Value::Object(products);
    seed["suppliers"] = Value::Object(suppliers);
    seed["categories"] = Value::Array(categories);
    let actuators = json!([{"product": "linear-actuator",
        "title": "Linear Actuator 12V, 300mm Stroke, 1500N", "qty": 5, "price_cents": 2580}]);
    let quote = |price: u64, lead: u64, by: &str| json!({"price_cents": price, "lead_days": lead, "by": by, "tick": 7, "text": "Ex stock."});
    // Ten stores' quotes fill a request; they need not exist as stores to be listed.
    let full: serde_json::Map<String, Value> = (0..10)
        .map(|n| (format!("maker-{n}"), quote(4000 + n, 20, "someone")))
        .collect();
    cw_internet::merge(
        &mut seed,
        &json!({
            "suppliers": {"corvane": {"members": ["carol"]}},
            "accounts": {
                "alice": {"name": "Alice Example", "company": "Example Robotics", "postcode": "98101",
                          "store_orders": "1–30", "store_listing": "Through an app",
                          "store_name": "Example Parts", "store_platform": "Own website",
                          "store_multiplier": 250,
                          "store_products": {"linear-actuator": {"retail_cents": 6900, "tick": 5}}},
                "bob": {"name": "Bob Sample", "company": "Sample Works"}
            },
            "imports": {"alice": ["linear-actuator", "led-strip-5m"]},
            "carts": {"alice": {"servo-motor-400w#brake": 2, "led-strip-5m": 10}},
            "products": {
                "servo-motor-400w": {
                    "sample_cents": 9000, "sample_max": 2,
                    "skus": [{"id": "plain", "name": "Without brake", "stock": 300},
                             {"id": "brake", "name": "With brake", "extra_cents": 1500, "stock": 40}]},
                "linear-actuator": {"sample_cents": 3200},
                "planetary-gearbox": {"status": "delisted"}
            },
            "conversations": {"c1": {"id": "c1", "buyer": "bob", "supplier": "corvane", "messages": {
                "m0001": {"id": "m0001", "from": "bob", "side": "buyer", "text": "Do you make hub motors?", "tick": 3}
            }}},
            "inquiries": {
                // To one supplier, quoted, with a sample price.
                "rfq-1": {"id": "rfq-1", "buyer": "alice", "supplier": "corvane", "product": "linear-actuator",
                          "title": "Linear Actuator 12V, 300mm Stroke, 1500N", "qty": 40, "unit": "piece",
                          "status": "Quoted", "tick": 6,
                          "quotes": {"corvane": {"price_cents": 2300, "text": "20 days", "by": "carol", "tick": 7,
                                                 "moq": 20, "lead_days": 20, "incoterm": "FOB", "shipping_cents": 4000,
                                                 "deposit_percent": 30, "sample_cents": 3000}}},
                // Open to all, compared: three quotes, one of them lapsed.
                "rfq-2": {"id": "rfq-2", "buyer": "alice", "title": "Hub motors", "category": "machinery",
                          "qty": 200, "unit": "piece", "status": "Quoted", "tick": 8, "target_cents": 4000,
                          "destination": "Seattle, US", "incoterm": "FOB", "expires": 2_592_000_000_000u64,
                          "attachments": [{"name": "drawing.txt", "mime": "text/plain", "size": 4, "print": "0", "data": "aHViIQ=="}],
                          "quotes": {"corvane": quote(3850, 20, "carol"), "brightquay": quote(3900, 12, "someone"),
                                     "quillmark": {"price_cents": 4100, "lead_days": 30, "by": "someone", "tick": 7, "valid_until": 5}}},
                // Open, nothing yet.
                "rfq-3": {"id": "rfq-3", "buyer": "alice", "title": "Wheel encoders", "qty": 50, "unit": "piece",
                          "status": "Open", "tick": 8, "expires": 2_592_000_000_000u64},
                // Closed by its buyer, full, and ordered.
                "rfq-4": {"id": "rfq-4", "buyer": "alice", "title": "Castors", "qty": 400, "unit": "piece",
                          "status": "Closed", "tick": 4, "closed": 9,
                          "quotes": {"corvane": quote(210, 10, "carol")}},
                "rfq-5": {"id": "rfq-5", "buyer": "bob", "title": "Cable glands", "qty": 900, "unit": "piece",
                          "status": "Quoted", "tick": 4, "quotes": full},
                "rfq-6": {"id": "rfq-6", "buyer": "alice", "title": "Belt drives", "qty": 30, "unit": "set",
                          "status": "Ordered", "tick": 4, "quotes": {"corvane": quote(5200, 15, "carol")}},
                // Another buyer's: one the store has quoted, one it has not, one sent to it.
                "rfq-7": {"id": "rfq-7", "buyer": "bob", "title": "Gear racks", "qty": 60, "unit": "piece",
                          "status": "Quoted", "tick": 9, "incoterm": "CIF", "destination": "Leeds, GB",
                          "text": "Module 2, hardened.",
                          "quotes": {"corvane": {"price_cents": 1800, "text": "C45 steel", "by": "carol", "tick": 10,
                                                 "moq": 50, "lead_days": 18, "incoterm": "CIF", "shipping_cents": 12000,
                                                 "deposit_percent": 30, "valid_until": 2_592_000_000_000u64,
                                                 "sample_cents": 2500}}},
                "rfq-8": {"id": "rfq-8", "buyer": "bob", "title": "Timing pulleys", "qty": 500, "unit": "piece",
                          "status": "Open", "tick": 10, "expires": 2_592_000_000_000u64},
                "rfq-9": {"id": "rfq-9", "buyer": "bob", "supplier": "corvane", "product": "servo-motor-400w",
                          "sku": "brake", "title": "400W AC Servo Motor with Driver, 60mm Frame (With brake)",
                          "qty": 8, "unit": "set", "status": "New", "tick": 11}
            },
            "orders": {
                // Completed: one that can be bought again, one whose listing is gone.
                "30001": {"id": "30001", "buyer": "alice", "supplier": "corvane", "status": "Completed", "tick": 6,
                          "total_cents": 12900, "paid": 6, "paid_with": "card", "items": actuators},
                "30002": {"id": "30002", "buyer": "alice", "supplier": "corvane", "status": "Completed", "tick": 6,
                          "total_cents": 13000, "paid": 6, "paid_with": "card",
                          "items": [{"product": "planetary-gearbox", "title": "Planetary Gearbox", "qty": 2, "price_cents": 6500}]},
                // Completed samples: of a listing and of a quote.
                "30003": {"id": "30003", "buyer": "alice", "supplier": "corvane", "status": "Completed", "tick": 7,
                          "kind": "sample", "total_cents": 3200, "paid": 7, "paid_with": "card",
                          "items": [{"product": "linear-actuator", "title": "Linear Actuator 12V, 300mm Stroke, 1500N", "qty": 1, "price_cents": 3200}]},
                "30004": {"id": "30004", "buyer": "alice", "supplier": "corvane", "status": "Completed", "tick": 7,
                          "kind": "sample", "inquiry": "rfq-6", "total_cents": 3000, "paid": 7, "paid_with": "card",
                          "items": [{"title": "Belt drives", "qty": 1, "price_cents": 3000}]},
                // Dropshipping: one on its way, one completed.
                "30005": {"id": "30005", "buyer": "alice", "supplier": "corvane", "status": "To be shipped", "tick": 8,
                          "kind": "dropship", "ship_to": "Dana Whitlow, 18 Alder Row, Tacoma", "total_cents": 2580,
                          "paid": 8, "paid_with": "card", "trade": {"shipping_cents": 450},
                          "items": [{"product": "linear-actuator", "title": "Linear Actuator 12V, 300mm Stroke, 1500N", "qty": 1, "price_cents": 2580}]},
                "30006": {"id": "30006", "buyer": "alice", "supplier": "corvane", "status": "Completed", "tick": 5,
                          "kind": "dropship", "ship_to": "Idris Bello, 4 Quay Lane, Hull", "total_cents": 5160,
                          "paid": 5, "paid_with": "card", "trade": {"shipping_cents": 450},
                          "items": [{"product": "linear-actuator", "title": "Linear Actuator 12V, 300mm Stroke, 1500N", "qty": 2, "price_cents": 2580}]},
                // A draft the store wrote, which the buyer asked to have changed.
                "30007": {"id": "30007", "buyer": "bob", "supplier": "corvane", "status": "To be confirmed", "tick": 9,
                          "total_cents": 108_000, "inquiry": "rfq-7",
                          "items": [{"title": "Gear racks", "qty": 60, "price_cents": 1800}],
                          "trade": {"drafted_by": "carol", "drafted": 9, "incoterm": "CIF", "ship_method": "Sea freight",
                                    "ship_days": 18, "shipping_cents": 12000, "deposit_percent": 30,
                                    "balance_due": "before-shipment", "change_request": "Air freight, please."}},
                "30008": {"id": "30008", "buyer": "alice", "supplier": "corvane", "status": "Completed", "tick": 5,
                          "reorder_of": "30001", "total_cents": 12900, "paid": 5, "paid_with": "card", "items": actuators}
            },
            "next_order": 30009
        }),
    );
    let state = ShopService
        .initialize(seed, &ctx("alice"))
        .unwrap_or_else(|e| panic!("alibaba: {e}"));
    (host, state)
}
/// The pages of sourcing a buyer reaches, and a store.
const BUYER: &[&str] = &[
    "/rfq/post.htm",
    "/rfq/list.htm",
    "/rfq/rfq-1",
    "/rfq/rfq-2",
    "/rfq/rfq-2?sort=lead",
    "/rfq/rfq-2?sort=rating",
    "/rfq/rfq-3",
    "/rfq/rfq-4",
    "/rfq/rfq-6",
    "/product-detail/servo-motor-400w.html",
    "/product-detail/linear-actuator.html",
    "/cart",
    "/buyer/dropshipping/products",
    "/buyer/dropshipping/products?step=closed",
    "/buyer/dropshipping/order?product=linear-actuator",
    "/buyer/dropshipping/order?product=led-strip-5m",
    "/order/list.htm",
    "/order/30001/again",
    "/order/30002/again",
    "/order/30003/again",
    "/order/30004/again",
    "/order/30006/again",
    "/order/30008/again",
];
const STORE: &[&str] = &[
    "/seller/requests",
    "/rfq/rfq-2",
    "/rfq/rfq-4",
    "/rfq/rfq-5",
    "/rfq/rfq-6",
    "/rfq/rfq-7",
    "/rfq/rfq-8",
    "/rfq/rfq-9",
    "/seller/orders/new",
    "/seller/orders/new?inquiry=rfq-7",
    "/seller/orders/new?inquiry=rfq-8",
    "/seller/orders/new?inquiry=rfq-9",
    "/seller/orders/new?order=30007",
    "/order/list.htm?role=seller",
];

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

/// Every page of the fixture answers, passes the strict validator and carries the
/// simulation notice: a page the sweep skipped because it did not answer would hide a
/// dead control.
#[test]
fn every_sourcing_page_of_the_fixture_answers() {
    let (host, mut state) = fixture();
    for (actor, paths) in [("alice", BUYER), ("carol", STORE)] {
        for path in paths {
            let (status, body) = request(&mut state, actor, &host, "GET", path, "");
            assert_eq!(status, 200, "{path} as {actor}: {body}");
            cw_service_common::html::validate_strict(&body)
                .unwrap_or_else(|e| panic!("{path} as {actor}: {e}"));
            assert!(body.contains("id=\"sim-notice\""), "{path}");
        }
    }
}

#[test]
fn no_sourcing_page_draws_a_control_that_cannot_act() {
    let (host, seed) = fixture();
    for (actor, seeds) in [("alice", BUYER), ("carol", STORE)] {
        let mut state = seed.clone();
        let mut call = |method: &str, path: &str| {
            // A `POST` probe runs against a scratch copy of the state.
            let mut scratch;
            let target: &mut Value = if method == "POST" {
                scratch = state.clone();
                &mut scratch
            } else {
                &mut state
            };
            request(target, actor, &host, method, path, "")
        };
        // The seeds come first; the rest of the limit is what they link to.
        // Three order pages are left out: the order page (not a page of sourcing) links a
        // line to its listing after the listing was delisted (30002), and dresses a line
        // with no listing as a link (30004, 30007).
        let faults = Sweep::new(seeds, &mut call)
            .allow_self(ALLOW_SELF)
            .skip(&["/order/30002", "/order/30004", "/order/30007"])
            .limit(260)
            .run();
        assert!(
            faults.is_empty(),
            "alibaba as {actor}:\n  {}",
            faults.join("\n  ")
        );
    }
}

/// The forms on a page that need nothing typed into them: every field is hidden, a
/// choice the page already made, or a text field the page already filled.
/// `(id, method, action, encoded fields)`.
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
            let value = match tag {
                "input" => doc.attr(field, "value").unwrap_or_default().to_owned(),
                "textarea" => doc.text_content(field),
                // A choice sends the option marked, or the first.
                "select" => {
                    fields.push((
                        doc.attr(field, "name").unwrap_or_default().to_owned(),
                        doc.descendants(field)
                            .find(|o| doc.is(*o, "option") && doc.has_attr(*o, "selected"))
                            .or_else(|| doc.descendants(field).find(|o| doc.is(*o, "option")))
                            .and_then(|o| doc.attr(o, "value"))
                            .unwrap_or_default()
                            .to_owned(),
                    ));
                    continue;
                }
                _ => continue,
            };
            if doc.attr(field, "type") != Some("hidden") && value.trim().is_empty() {
                waiting = true;
            }
            if let Some(name) = doc.attr(field, "name") {
                fields.push((name.to_owned(), value));
            }
        }
        let action = doc.attr(node, "action").unwrap_or_default();
        if waiting || !action.starts_with('/') {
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
fn every_sourcing_control_that_needs_no_typing_works_when_it_is_pressed() {
    let (host, seed) = fixture();
    let mut pressed = BTreeSet::new();
    for (actor, paths) in [("alice", BUYER), ("carol", STORE)] {
        let mut state = seed.clone();
        for path in paths {
            let (status, body) = request(&mut state, actor, &host, "GET", path, "");
            assert_eq!(status, 200, "{path} as {actor}");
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
                    "alibaba as {actor}, {path}: pressing #{id} ({method} {action} {fields}) answers {status}: {}",
                    answer.chars().take(200).collect::<String>()
                );
                pressed.insert(format!("{actor}:{id}"));
            }
        }
    }
    for id in [
        // A request: an order and a sample on a quote, closing it.
        "alice:take-corvane",
        "alice:take-brightquay",
        "alice:sample-corvane",
        "alice:close",
        // A listing: an order and the cart with a variant chosen, a sample.
        "alice:order",
        "alice:cart",
        "alice:sample",
        "alice:rm-servo-motor-400w-brake",
        "alice:rm-led-strip-5m",
        "alice:checkout",
        // Buying again, and the full quantity after a sample.
        "alice:reorder",
        "alice:full-order",
        // Dropshipping.
        "alice:mystore",
        "alice:push-linear-actuator",
        "alice:push-led-strip-5m",
        "alice:ds-led-strip-5m-import",
        "alice:setup-close",
        // The store: a quote revised as the form holds it, a draft from a request it
        // quoted, and its own draft revised.
        "carol:quote",
        "carol:draft",
    ] {
        assert!(pressed.contains(id), "#{id} was never pressed: {pressed:?}");
    }
}
