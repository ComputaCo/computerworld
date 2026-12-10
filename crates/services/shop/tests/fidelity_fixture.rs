//! Writes the state the fidelity tours of alibaba.com open on (`fidelity/tours/alibaba/
//! world.json`'s overlay) and reads every toured page from it, so the fixture can be made
//! again when the site changes. Ignored: a tool, not a check.
//! `FID_OUT=<dir> FID_WORLD=fidelity/tours/alibaba/world.json
//! FID_PAGES=fidelity/tours/alibaba/pages.txt cargo test -p cw-service-shop --test
//! fidelity_fixture -- --ignored`.
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext};
use cw_service_shop::ShopService;
use serde_json::{json, Value};

// The order fixture also serves tests that use more of it than this tool does.
#[allow(dead_code)]
#[path = "fixtures/trade.rs"]
mod trade;

const DAY: u64 = 86_400_000_000;

fn ctx(actor: &str, source: &str, tick: u64) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: source.into(),
        tick,
        seed: 1,
        instance: "alibaba".into(),
    }
}
/// The fixture's ticks are days behind a `now` of 120 days; the tours' world starts at
/// tick 0, so what is behind `now` is at 0 and what is ahead keeps its distance.
fn shift(v: &mut Value, now: u64) {
    match v {
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                if u >= 1_000_000_000 {
                    *v = json!(u.saturating_sub(now));
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| shift(x, now)),
        Value::Object(o) => o.values_mut().for_each(|x| shift(x, now)),
        _ => {}
    }
}
/// A merge patch that turns `a` into `b` (objects by key, anything else whole).
fn diff(a: &Value, b: &Value) -> Option<Value> {
    if a == b {
        return None;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let mut out = serde_json::Map::new();
            for (k, v) in y {
                match x.get(k) {
                    Some(old) => {
                        if let Some(d) = diff(old, v) {
                            out.insert(k.clone(), d);
                        }
                    }
                    None => {
                        out.insert(k.clone(), v.clone());
                    }
                }
            }
            for k in x.keys() {
                assert!(y.contains_key(k), "a flow removed {k}");
            }
            Some(Value::Object(out))
        }
        _ => Some(b.clone()),
    }
}
fn post(
    state: &mut Value,
    actor: &str,
    source: &str,
    path: &str,
    body: &[(&str, &str)],
) -> (u16, String) {
    let mut r = HttpRequest::get(format!("http://alibaba.com{path}"));
    r.method = "POST".into();
    r.headers.insert(
        "content-type".into(),
        "application/x-www-form-urlencoded".into(),
    );
    r.body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(body)
        .finish()
        .into_bytes();
    let t = ShopService
        .handle_with_effects(state, &ctx(actor, source, 0), &r)
        .unwrap();
    (
        t.response.status,
        String::from_utf8(t.response.body).unwrap(),
    )
}
fn post_json(state: &mut Value, source: &str, path: &str, body: &Value) -> u16 {
    let mut r = HttpRequest::get(format!("http://alibaba.com{path}"));
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(body).unwrap();
    ShopService
        .handle_with_effects(state, &ctx("keystone", source, 0), &r)
        .unwrap()
        .response
        .status
}

fn overlay() -> Value {
    let (ada, carol) = ("ada", "carol");
    let line = json!([{"title": "Linear Actuator 12V, 300mm Stroke, 1500N, with the long mounting bracket",
        "product": "linear-actuator", "sku": "Grey / IP65", "qty": 50, "unit": "piece", "price_cents": 2290}]);
    let item = json!([{"product": "linear-actuator",
        "title": "Linear Actuator 12V, 300mm Stroke, 1500N", "qty": 5, "price_cents": 2580}]);
    let mut o = json!({});
    // Orders at every step after payment (the crate's own fixture), moved to the world's clock.
    const NOW: u64 = 120 * DAY;
    let mut t = trade::overlay(ada, carol, NOW);
    shift(&mut t, NOW);
    t.as_object_mut().unwrap().remove("rails");
    t.as_object_mut().unwrap().remove("accounts");
    // The order in transit also shows what the store reported while it made the goods.
    let file = json!({"name": "castings-line-two.png", "mime": "image/png", "size": 8,
                      "print": "00000000000000aa", "data": "iVBORw0KGgo="});
    t["orders"]["31007"]["trade"]["production"] = json!([
        {"tick": 0, "by": carol, "stage": "In production", "note": "Castings done", "attachment": file},
        {"tick": 0, "by": carol, "stage": "Ready to ship", "note": "Packed in four cartons"}]);
    t["orders"]["31007"]["trade"]["ready"] = json!(0);
    // Two card orders a cardholder disputed at their bank.
    for (id, pay) in [("31018", "pay-cb1"), ("31019", "pay-cb2")] {
        let mut order = t["orders"]["31009"].clone();
        order["id"] = json!(id);
        order["paid_with"] = json!("card");
        order["tracking"] = json!("KX-2291-0045");
        t["orders"][id] = order;
        t["payments"][pay] = json!({"id": pay, "order": id, "purpose": "full", "payer": ada,
            "amount_cents": 200_000, "fee_cents": 5980, "method": "card", "status": "paid",
            "created": 0, "paid": 0, "reference": format!("nw-{pay}"), "last4": "1124",
            "auth_code": "OK1234", "settled_on": "2026-09-17"});
    }
    let mut unpaid = t["orders"]["31002"].clone();
    unpaid["id"] = json!("31020");
    t["orders"]["31020"] = unpaid;
    // A plan at a pay-later provider and a European transfer the site waits for, and a
    // bank debit that came back after the goods had left.
    let owed = t["orders"]["31002"]["total_cents"].as_i64().unwrap();
    for (id, pay, more) in [
        (
            "31021",
            "pay-kl1",
            json!({"method": "klarna", "code": "PAY-KL1"}),
        ),
        (
            "31022",
            "pay-eu1",
            json!({"method": "ideal", "code": "PAY-EU1", "fee_cents": 1500,
                   "euro_cents": (owed + 1500) * 92 / 100}),
        ),
    ] {
        let mut order = t["orders"]["31002"].clone();
        order["id"] = json!(id);
        t["orders"][id] = order;
        let mut p = json!({"id": pay, "order": id, "purpose": "initial", "payer": ada,
            "amount_cents": owed, "status": "awaiting", "created": 0});
        cw_internet::merge(&mut p, &more);
        t["payments"][pay] = p;
    }
    let mut left = t["orders"]["31009"].clone();
    left["id"] = json!("31023");
    left["paid_with"] = json!("ach");
    t["orders"]["31023"] = left;
    t["payments"]["pay-rt1"] = json!({"id": "pay-rt1", "order": "31023", "purpose": "full",
        "payer": ada, "amount_cents": 200_000, "fee_cents": 3000, "method": "ach",
        "status": "returned", "created": 0, "paid": 0, "code": "PAY-RT1", "last4": "0418",
        "reference": "321080400000093",
        "decline": "The bank returned the debit: R10 Customer advises originator is not known or not authorized"});
    t["next_order"] = json!(31024);
    cw_internet::merge(&mut o, &t);
    // The buyer's side: a cart, AI Mode, requests for quotation, documents, a conversation
    // with a file, cards and a reply, a dropshipper's store.
    cw_internet::merge(
        &mut o,
        &json!({
            "accounts": {
                "carol": {"name": "Carol Lindqvist", "company": "Corvane Motion Technology"},
                "dave": {"name": "Dave Okafor", "company": "Meridian Labs"},
                "ada": {"store_orders": "1–30", "store_listing": "Through an app",
                    "store_name": "Meridian Labs Parts Outlet",
                    "store_platform": "Marketplace storefront", "store_multiplier": 250,
                    "store_products": {"linear-actuator": {"retail_cents": 6900, "tick": 0}}}
            },
            "viewed": {"ada": ["servo-motor-400w", "mailer-box"]},
            "carts": {"ada": {"tft-lcd-35": 2}},
            "imports": {"ada": ["linear-actuator", "led-strip-5m"]},
            "suppliers": {"corvane": {
                "messenger": {"welcome": "Welcome to Corvane. Tell us the motor, the quantity and the port.",
                              "auto_reply": "Thank you. We answer within 6 hours on working days."},
                "balance_cents": 133_965, "watching": ["hartbeam"],
                "payout": {"routing": "026009593", "number": "7711223344", "name": "Corvane Motion Technology"},
                "withdrawals": [{"amount_cents": 5000, "tick": 0, "by": carol, "status": "Sent", "reference": "091000019000077"}],
                "page": {"banner": "Motion parts for mobile robots and conveyors, shipped in 10 days",
                         "intro": "We wind, machine and test every servo motor, gearbox and actuator in our own plant in Suzhou.",
                         "showcase": ["planetary-gearbox", "servo-motor-400w"],
                         "groups": {"Rotary drives and gearboxes": ["servo-motor-400w", "planetary-gearbox"]}}}},
            "products": {
                "servo-motor-400w": {"sample_cents": 9000, "sample_max": 2, "skus": [
                    {"id": "plain", "name": "Without brake, 17-bit absolute encoder", "stock": 300},
                    {"id": "brake", "name": "With holding brake, 17-bit absolute encoder", "extra_cents": 1500, "stock": 40}]},
                "linear-actuator": {
                    "history": [{"tick": 0, "by": carol, "what": "Changed price $25.80 to $24.80, minimum order 5 to 10, stock 2100 to 1900"}],
                    "keywords": ["linear actuator", "12V actuator", "tilt table actuator"],
                    "sample_cents": 3000, "sample_max": 2,
                    "skus": [{"id": "v1", "name": "300 mm stroke, 1500 N", "extra_cents": 0, "stock": 1500},
                             {"id": "v2", "name": "500 mm stroke, 1500 N, with limit switches", "extra_cents": 450, "stock": 600}]}},
            "documents": {
                "QT-1": {"id": "QT-1", "kind": "quotation", "supplier": "corvane", "buyer": ada, "by": carol, "tick": 0,
                         "conversation": "c3", "lines": line, "shipping_cents": 8000, "incoterm": "FOB", "lead_days": 18,
                         "deposit_percent": 30, "valid_until": 10 * DAY,
                         "notes": "Cartons of 20, palletised, with the test report of every tenth unit in the carton."},
                "PI-1": {"id": "PI-1", "kind": "invoice", "supplier": "corvane", "buyer": ada, "by": carol, "tick": 0,
                         "conversation": "c3", "order": "31002", "lines": line, "deposit_percent": 30, "incoterm": "DDP"}
            },
            "conversations": {"c3": {"id": "c3", "buyer": ada, "supplier": "corvane", "product": "linear-actuator",
                "title": "Actuators for the tilt table, autumn order", "members": {"dave": "buyer"}, "messages": {
                "m0001": {"id": "m0001", "from": ada, "side": "buyer", "tick": 0, "read": true,
                          "text": "Do you stock the 300 mm stroke with the IP65 seals and the long bracket?"},
                "m0002": {"id": "m0002", "side": "supplier", "text": "Wir haben 600 Stück.", "translation": "We have 600 pieces.", "tick": 0},
                "m0003": {"id": "m0003", "from": carol, "side": "supplier", "tick": 0, "reply_to": "m0001",
                          "text": "The drawing of the bracket.", "feedback": {"ada": "helpful"},
                          "attachment": {"name": "bracket-drawing-revision-B-with-tolerances.txt", "mime": "text/plain",
                                         "size": 12, "data": "Rk9CIFNoYW5naGFp"}},
                "m0004": {"id": "m0004", "from": carol, "side": "supplier", "tick": 0, "card": {"kind": "product", "id": "linear-actuator"}},
                "m0005": {"id": "m0005", "from": carol, "side": "supplier", "tick": 0, "card": {"kind": "quotation", "id": "QT-1"}},
                "m0006": {"id": "m0006", "from": carol, "side": "supplier", "tick": 0, "card": {"kind": "invoice", "id": "PI-1"}},
                "m0007": {"id": "m0007", "from": ada, "side": "buyer", "tick": 0, "card": {"kind": "order", "id": "31002"}},
                "m0008": {"id": "m0008", "from": ada, "side": "buyer", "tick": 0, "card": {"kind": "rfq", "id": "rfq-1"}},
                "m0009": {"id": "m0009", "side": "supplier", "tick": 0, "auto": true,
                          "text": "Thank you. We answer within 6 hours on working days."}
            }}},
            "inquiries": {
                "rfq-1": {"id": "rfq-1", "buyer": ada, "supplier": "corvane", "product": "planetary-gearbox",
                    "title": "Planetary Gearbox 60mm, Ratio 10:1, Low Backlash", "qty": 40, "unit": "piece", "status": "Quoted", "tick": 0,
                    "quotes": {"corvane": {"price_cents": 5600, "text": "FOB Shanghai, 20 days", "by": carol, "tick": 0}}},
                "rfq-2": {"id": "rfq-2", "buyer": ada, "title": "Brushless hub motors, 250W, with hall sensors and a 2 m lead",
                    "category": "machinery", "qty": 200, "unit": "piece", "status": "Quoted", "tick": 0, "target_cents": 4000,
                    "destination": "Seattle, Washington, United States", "incoterm": "FOB", "expires": 30 * DAY,
                    "text": "For a tote rover. IP54 or better, with the connector we name in the drawing.",
                    "attachments": [{"name": "hub-motor-drawing-rev-c.pdf", "mime": "application/pdf", "size": 4, "print": "0", "data": "aHViIQ=="}],
                    "quotes": {
                        "corvane": {"price_cents": 3850, "text": "IP55, hall sensors, connector as drawn; tooling charge waived over 500 pieces",
                                    "by": carol, "tick": 0, "moq": 100, "lead_days": 20, "incoterm": "CIF", "shipping_cents": 30000,
                                    "deposit_percent": 30, "valid_until": 30 * DAY, "sample_cents": 4500},
                        "brightquay": {"price_cents": 3900, "by": "someone", "tick": 0, "lead_days": 12, "moq": 200,
                                       "incoterm": "FOB", "deposit_percent": 50, "valid_until": 20 * DAY,
                                       "text": "From stock, the connector fitted on request"},
                        "quillmark": {"price_cents": 4100, "by": "someone", "tick": 0, "lead_days": 30, "moq": 50,
                                      "incoterm": "DDP", "shipping_cents": 0, "valid_until": 15 * DAY, "sample_cents": 5200,
                                      "text": "Delivered duty paid to Seattle"}}},
                "rfq-3": {"id": "rfq-3", "buyer": "bob", "title": "Timing pulleys, 20 teeth, 6 mm bore, anodised", "qty": 500,
                    "category": "machinery", "unit": "piece", "status": "Open", "tick": 0, "incoterm": "CIF",
                    "destination": "Leeds, United Kingdom", "expires": 30 * DAY},
                "rfq-4": {"id": "rfq-4", "buyer": "bob", "supplier": "corvane", "product": "servo-motor-400w",
                    "title": "400W AC Servo Motor with Driver, 60mm Frame", "qty": 12, "unit": "set", "status": "Open", "tick": 0,
                    "text": "With the holding brake. What is the lead time to Leeds?"}},
            "orders": {
                "30005": {"id": "30005", "buyer": ada, "supplier": "corvane", "status": "Completed", "tick": 0,
                          "kind": "dropship", "ship_to": "Dana Whitlow, 18 Alder Row, Tacoma, Washington 98402",
                          "total_cents": 12900, "paid": 1, "paid_with": "card", "trade": {"shipping_cents": 450}, "items": item},
                "30006": {"id": "30006", "buyer": "bob", "supplier": "corvane", "status": "To be confirmed", "tick": 0,
                          "total_cents": 12900, "items": item,
                          "trade": {"drafted_by": carol, "drafted": 0, "incoterm": "CIF", "ship_method": "Sea freight",
                                    "ship_days": 18, "shipping_cents": 12000, "deposit_percent": 30,
                                    "change_request": "Air freight, please, and the balance after delivery."}}},
            "stats": {"linear-actuator": {"2026-09-17": {"impressions": 120_400, "views": 14_200, "inquiries": 210,
                                                         "orders": 110, "units": 5200, "revenue_cents": 129_000_000}},
                      "servo-motor-400w": {"2026-09-17": {"impressions": 48_100, "views": 3900, "inquiries": 64,
                                                          "orders": 21, "units": 260, "revenue_cents": 2_990_000}},
                      "planetary-gearbox": {"2026-09-17": {"impressions": 30_250, "views": 2100, "inquiries": 38,
                                                           "orders": 9, "units": 140, "revenue_cents": 784_000}}},
            "security": {"notices": {"n1": {"id": "n1", "actor": carol, "kind": "warning", "tick": 0, "points": 6,
                "reason": "A listing used another maker's brand name in its title and its first three keywords."}}},
            "monitor": {"next": 2, "events": [
                {"n": 1, "tick": 0, "supplier": "corvane", "product": "linear-actuator", "kind": "price",
                 "title": "Linear Actuator 12V, 300mm Stroke, 1500N", "from": "$19.80-25.80", "to": "$18.80-24.80"},
                {"n": 2, "tick": 0, "supplier": "hartbeam", "product": "gone-loader", "kind": "removed",
                 "title": "Skid Steer Loader with a Long Name for a Narrow Screen",
                 "from": "$9000.00-12500.00, minimum order 1, stock 4", "to": ""}]}
        }),
    );
    o
}

#[test]
#[ignore = "a tool that writes the fidelity fixture; set FID_OUT, FID_WORLD, FID_PAGES"]
fn write_the_tours_fixture() {
    let out = std::env::var("FID_OUT").expect("FID_OUT");
    std::fs::create_dir_all(format!("{out}/pages")).unwrap();
    let seed: Value =
        serde_json::from_str(cw_service_common::reference::reference_site_json("alibaba")).unwrap();
    // What fidelity/tours/alibaba/world.json already gives the site.
    let world: Value = serde_json::from_str(
        &std::fs::read_to_string(std::env::var("FID_WORLD").unwrap()).unwrap(),
    )
    .unwrap();
    let old = world["internet_overlays"]["alibaba"]["initial_state"].clone();
    let mut over = old.clone();
    cw_internet::merge(&mut over, &overlay());
    let mut raw = seed["initial_state"].clone();
    cw_internet::merge(&mut raw, &over);
    let mut state = ShopService
        .initialize(raw, &ctx("ada", "workstation", 0))
        .unwrap();
    // What the pages' own controls make: a wire the site waits for, and two chargebacks,
    // one of them answered by the store.
    let before = state.clone();
    let (status, page) = post(
        &mut state,
        "ada",
        "workstation",
        "/api/payments",
        &[("order", "31020"), ("method", "wire")],
    );
    assert_eq!(status, 200, "{page}");
    for (id, pay, reason) in [("cbk-1", "pay-cb1", "13.1"), ("cbk-2", "pay-cb2", "13.3")] {
        let status = post_json(
            &mut state,
            "keystone",
            "/network/disputes",
            &json!({"id": id, "network_ref": format!("nw-{pay}"), "acquirer_ref": pay,
                    "reason_code": reason, "amount_cents": 205_980, "evidence_due": 7 * DAY}),
        );
        assert_eq!(status, 200);
    }
    let (status, page) = post(
        &mut state,
        "carol",
        "storefront",
        "/api/chargebacks/cbk-2/evidence",
        &[(
            "product_description",
            "100 linear actuators, 12 V, 300 mm stroke, as listed and as quoted in QT-1",
        )],
    );
    assert_eq!(status, 200, "{page}");
    let made = diff(&before, &state).unwrap();
    eprintln!("FLOWS {}", serde_json::to_string_pretty(&made).unwrap());
    cw_internet::merge(&mut over, &made);
    std::fs::write(
        format!("{out}/overlay.json"),
        serde_json::to_string_pretty(&over).unwrap(),
    )
    .unwrap();

    // The world boots from the seed and the overlay: read every toured page from that.
    let mut raw = seed["initial_state"].clone();
    cw_internet::merge(&mut raw, &over);
    let mut state = ShopService
        .initialize(raw, &ctx("ada", "workstation", 0))
        .unwrap();
    let pays: Vec<String> = state["payments"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, p)| p["status"] == "awaiting")
        .map(|(k, _)| k.clone())
        .collect();
    eprintln!("AWAITING {pays:?}");
    let pages = std::fs::read_to_string(std::env::var("FID_PAGES").unwrap()).unwrap();
    for l in pages.lines().filter(|l| !l.trim().is_empty()) {
        let mut it = l.split_whitespace();
        let (name, actor, path) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
        let path = path.replace("{pay}", &pays[0]);
        let ids: Vec<&str> = it.collect();
        let r = ShopService
            .handle(
                &mut state,
                &ctx(actor, "x", 3_000_000),
                &HttpRequest::get(format!("http://alibaba.com{path}")),
            )
            .unwrap();
        let body = String::from_utf8(r.body).unwrap();
        std::fs::write(format!("{out}/pages/{name}.html"), &body).unwrap();
        let doc = cw_web::html::parse(&body);
        let missing: Vec<&&str> = ids.iter().filter(|i| doc.by_id(i).is_empty()).collect();
        let text =
            cw_web::paint::semantics::collapse(&doc.text_content(cw_web::dom::Document::ROOT));
        eprintln!(
            "PAGE {name} {actor} {path} status {} bytes {} words {} missing {missing:?}",
            r.status,
            body.len(),
            text.split(' ').count()
        );
        assert_eq!(r.status, 200, "{name}");
    }
}
