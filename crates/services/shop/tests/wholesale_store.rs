//! A store's back office on alibaba.com, through its pages and through JSON: listings with
//! a price ladder, variants and a quality score; analytics; the inquiry inbox and the
//! response numbers; quotations; the RFQ market; the store's page; membership; policy
//! notices and penalties; payouts; and the monitor, which records a change whoever made it.
use cw_protocol::{HttpRequest, HttpResponse};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_shop::{ShopService, ShopState};
use serde_json::{json, Value};

const HOST: &str = "http://www.alibaba.com";
/// One day of the world clock, which starts at 09:00 on Sep 17, 2026.
const DAY: u64 = 86_400_000_000;
const HOUR: u64 = 3_600_000_000;

fn ctx(actor: &str, tick: u64) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: format!("{actor}-pc"),
        tick,
        seed: 1,
        instance: "alibaba".into(),
    }
}
/// The site with a world's people on it: `lin` runs Corvane's store, `mei` runs Hartbeam's,
/// `omar` buys. `more` is the rest of a test's overlay.
fn load(more: Value) -> Value {
    let file: Value =
        serde_json::from_str(cw_service_common::reference::reference_site_json("alibaba")).unwrap();
    let mut state = file["initial_state"].clone();
    cw_internet::merge(
        &mut state,
        &json!({
            "suppliers": {"corvane": {"members": ["lin"]}, "hartbeam": {"members": ["mei"]}},
            "accounts": {
                "omar": {"name": "Omar Haddad", "company": "Halyard Robotics", "country": "US"},
                "lin": {"name": "Lin Wei", "company": "Corvane Motion Technology Co., Ltd."}
            }
        }),
    );
    cw_internet::merge(&mut state, &more);
    ShopService
        .initialize(state, &ctx("omar", 0))
        .expect("the seed loads")
}
fn checked(status: u16, body: &str) {
    if status == 200 && body.starts_with("<!DOCTYPE html>") {
        cw_service_common::html::validate_strict(body).unwrap_or_else(|e| panic!("{e}"));
    }
}
fn get(state: &mut Value, actor: &str, tick: u64, path: &str) -> (u16, String) {
    let r = ShopService
        .handle(
            state,
            &ctx(actor, tick),
            &HttpRequest::get(format!("{HOST}{path}")),
        )
        .unwrap();
    let body = String::from_utf8(r.body).unwrap();
    checked(r.status, &body);
    (r.status, body)
}
fn api(state: &mut Value, actor: &str, tick: u64, path: &str) -> Value {
    let (status, body) = get(state, actor, tick, path);
    assert_eq!(status, 200, "{path}: {body}");
    serde_json::from_str(&body).unwrap()
}
/// A form post, as a browser sends it: the answer is the next page.
fn post(
    state: &mut Value,
    actor: &str,
    tick: u64,
    path: &str,
    body: &[(&str, &str)],
) -> (u16, String) {
    let (status, body, _) = post_fx(state, actor, tick, path, body);
    (status, body)
}
fn post_fx(
    state: &mut Value,
    actor: &str,
    tick: u64,
    path: &str,
    body: &[(&str, &str)],
) -> (u16, String, Vec<ServiceEffect>) {
    let mut r = HttpRequest::get(format!("{HOST}{path}"));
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
        .handle_with_effects(state, &ctx(actor, tick), &r)
        .unwrap();
    let body = String::from_utf8(t.response.body).unwrap();
    checked(t.response.status, &body);
    (t.response.status, body, t.effects)
}
/// A JSON post, as an agent's client sends it: the answer is the record.
fn send(state: &mut Value, actor: &str, tick: u64, path: &str, body: Value) -> (u16, Value) {
    let mut r = HttpRequest::get(format!("{HOST}{path}"));
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(&body).unwrap();
    let reply = ShopService.handle(state, &ctx(actor, tick), &r).unwrap();
    let text = String::from_utf8(reply.body).unwrap();
    (
        reply.status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}
fn has(body: &str, id: &str) -> bool {
    !cw_web::html::parse(body).by_id(id).is_empty()
}
fn text(body: &str, id: &str) -> String {
    let doc = cw_web::html::parse(body);
    let node = *doc.by_id(id).first().unwrap_or_else(|| panic!("no #{id}"));
    cw_web::paint::semantics::collapse(&doc.text_content(node))
}
fn attr(body: &str, id: &str, name: &str) -> String {
    let doc = cw_web::html::parse(body);
    let node = *doc.by_id(id).first().unwrap_or_else(|| panic!("no #{id}"));
    doc.attr(node, name).unwrap_or_default().to_owned()
}
fn shop(state: &Value) -> ShopState {
    serde_json::from_value(state.clone()).unwrap()
}
/// A timer of the site's fires.
fn timer(state: &mut Value, tick: u64, token: &str) -> Vec<ServiceEffect> {
    ShopService
        .on_effect(
            state,
            &ctx("service:alibaba", tick),
            token,
            &ServiceEffectResult::Timer { data: Value::Null },
        )
        .unwrap()
}
/// Another site answers a request the site made.
fn reply(
    state: &mut Value,
    tick: u64,
    token: &str,
    status: u16,
    body: Value,
) -> Vec<ServiceEffect> {
    ShopService
        .on_effect(
            state,
            &ctx("service:alibaba", tick),
            token,
            &ServiceEffectResult::Http {
                result: HttpResponse::json(status, &body),
            },
        )
        .unwrap()
}
fn kinds(events: &Value) -> Vec<(String, String, String, String)> {
    events["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let t = |k: &str| e[k].as_str().unwrap().to_owned();
            (t("product"), t("kind"), t("from"), t("to"))
        })
        .collect()
}
fn row(product: &str, kind: &str, from: &str, to: &str) -> (String, String, String, String) {
    (product.into(), kind.into(), from.into(), to.into())
}

/// The price ladder: up to three tiers, the first at the minimum order, each next one at a
/// larger quantity and no dearer; through the form and through JSON.
#[test]
fn a_listing_has_a_price_ladder_with_rules() {
    let mut state = load(json!({}));
    let (_, blank) = get(&mut state, "lin", DAY, "/seller/products/new");
    assert_eq!(attr(&blank, "new", "action"), "/api/seller/products");
    assert_eq!(attr(&blank, "new-title", "maxlength"), "128");
    let base = [
        ("title", "Hub Motor 250W, 8 inch"),
        ("category", "machinery"),
        ("unit", "piece"),
        ("moq", "10"),
        ("price", "38.50"),
        ("stock", "400"),
    ];
    let with = |more: &[(&'static str, &'static str)]| {
        let mut all = base.to_vec();
        all.extend_from_slice(more);
        all
    };
    // A tier needs both its parts; a larger quantity is never dearer; quantities rise.
    for (bad, why) in [
        (with(&[("qty2", "50")]), "tier 2 needs both"),
        (
            with(&[("qty2", "50"), ("price2", "39.00")]),
            "cannot cost more",
        ),
        (
            with(&[("qty2", "10"), ("price2", "30.00")]),
            "a larger quantity than the one before",
        ),
        (
            with(&[
                ("qty2", "50"),
                ("price2", "35"),
                ("qty3", "40"),
                ("price3", "30"),
            ]),
            "a larger quantity than the one before",
        ),
    ] {
        let (status, body) = post(&mut state, "lin", DAY, "/api/seller/products", &bad);
        assert_eq!(status, 400, "{why}");
        assert!(body.contains(why), "{body}");
    }
    let long = "x".repeat(129);
    let (status, body) = post(
        &mut state,
        "lin",
        DAY,
        "/api/seller/products",
        &[
            ("title", long.as_str()),
            ("category", "machinery"),
            ("moq", "1"),
            ("price", "1"),
        ],
    );
    assert_eq!(status, 400);
    assert!(body.contains("at most 128 characters"));
    // The whole form: three tiers, keywords, a lead time and a sample.
    let (status, made) = post(
        &mut state,
        "lin",
        DAY,
        "/api/seller/products",
        &with(&[
            ("keywords", "hub motor, brushless, rover"),
            ("description", "A brushless hub motor for carts and rovers."),
            ("qty2", "50"),
            ("price2", "35.00"),
            ("qty3", "200"),
            ("price3", "35.00"),
            ("lead_days", "12"),
            ("sample_price", "45"),
            ("sample_max", "2"),
        ]),
    );
    assert_eq!(status, 200, "{made}");
    assert_eq!(text(&made, "lead"), "Hub Motor 250W, 8 inch");
    assert_eq!(
        text(&made, "hist-0"),
        "Sep 18, 2026, 09:00 · Listed at $38.50, minimum order 10, stock 400, price tiers 10+ \
         $38.50, 50+ $35.00, 200+ $35.00, sample $45.00 · Lin Wei"
    );
    assert_eq!(attr(&made, "edit-qty3", "value"), "200");
    assert_eq!(attr(&made, "edit-price3", "value"), "35.00");
    assert_eq!(
        attr(&made, "edit-keywords", "value"),
        "hub motor, brushless, rover"
    );
    assert_eq!(attr(&made, "edit-sample-price", "value"), "45.00");
    let p = &shop(&state).products["hub-motor-250w-8-inch"];
    assert_eq!(p.price_tiers.len(), 3);
    assert_eq!((p.lead_days, p.sample_cents, p.sample_max), (12, 4500, 2));
    assert_eq!(p.keywords, ["hub motor", "brushless", "rover"]);
    // A buyer sees the ladder.
    let (_, detail) = get(
        &mut state,
        "omar",
        DAY,
        "/product-detail/hub-motor-250w-8-inch.html",
    );
    assert_eq!(text(&detail, "price"), "$35.00-38.50");
    assert_eq!(text(&detail, "tier-1-p"), "$35.00");

    // The form saves as it was drawn, and changes nothing by it.
    let edit = "/api/seller/products/hub-motor-250w-8-inch";
    let (status, _) = post(
        &mut state,
        "lin",
        2 * DAY,
        edit,
        &[
            ("title", "Hub Motor 250W, 8 inch"),
            ("category", "machinery"),
            ("keywords", "hub motor, brushless, rover"),
            ("description", "A brushless hub motor for carts and rovers."),
            ("unit", "piece"),
            ("moq", "10"),
            ("price", "38.50"),
            ("qty2", "50"),
            ("price2", "35.00"),
            ("qty3", "200"),
            ("price3", "35.00"),
            ("stock", "400"),
            ("lead_days", "12"),
            ("sample_price", "45.00"),
            ("sample_max", "2"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(
        shop(&state).products["hub-motor-250w-8-inch"].history.len(),
        1
    );
    // Emptying the third tier removes it; the first tier follows the minimum order.
    let (status, saved) = post(
        &mut state,
        "lin",
        2 * DAY,
        edit,
        &[
            ("moq", "20"),
            ("price", "37.00"),
            ("qty2", "50"),
            ("price2", "34.00"),
            ("qty3", ""),
            ("price3", ""),
        ],
    );
    assert_eq!(status, 200, "{saved}");
    assert_eq!(
        text(&saved, "hist-1"),
        "Sep 19, 2026, 09:00 · Changed price $38.50 to $37.00, minimum order 10 to 20, price \
         tiers to 20+ $37.00, 50+ $34.00 · Lin Wei"
    );
    // The same edit as JSON, with the ladder as a list; its first tier is the minimum order.
    let (status, record) = send(
        &mut state,
        "lin",
        3 * DAY,
        edit,
        json!({"tiers": [{"min_qty": 25, "price": "36.00"}, {"min_qty": 100, "price_cents": 3300},
                         {"min_qty": 500, "price_cents": 3000}]}),
    );
    assert_eq!(status, 200, "{record}");
    assert_eq!(record["moq"], 25);
    assert_eq!(record["price_cents"], 3600);
    assert_eq!(record["price_tiers"][2]["price_cents"], 3000);
    let (status, refused) = send(
        &mut state,
        "lin",
        3 * DAY,
        edit,
        json!({"moq": 30, "tiers": [{"min_qty": 25, "price": "36.00"}]}),
    );
    assert_eq!(status, 400);
    assert!(refused.to_string().contains("starts at the minimum order"));
    let four: Vec<Value> = (1..=4)
        .map(|n| json!({"min_qty": 25 * n, "price_cents": 3000}))
        .collect();
    assert_eq!(
        send(&mut state, "lin", 3 * DAY, edit, json!({"tiers": four})).0,
        400,
        "a ladder has at most three tiers"
    );
    // A price alone moves every tier by the same amount, as it always did.
    let (_, moved) = send(&mut state, "lin", 4 * DAY, edit, json!({"price": "35.00"}));
    let prices: Vec<u64> = moved["price_tiers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["price_cents"].as_u64().unwrap())
        .collect();
    assert_eq!(prices, [3500, 3200, 2900]);
    // Only the store's members edit it.
    assert_eq!(
        send(&mut state, "omar", 4 * DAY, edit, json!({"price": "1"})).0,
        400
    );
    assert_eq!(
        send(&mut state, "mei", 4 * DAY, edit, json!({"price": "1"})).0,
        400
    );
    assert_eq!(
        get(
            &mut state,
            "mei",
            4 * DAY,
            "/seller/products/hub-motor-250w-8-inch"
        )
        .0,
        404
    );
}

/// Variants are added, changed and removed, each with its own stock; the listing's stock
/// is their sum.
#[test]
fn a_listing_with_variants_has_their_summed_stock() {
    let mut state = load(json!({}));
    let base = "/api/seller/products/linear-actuator";
    let (_, page) = get(&mut state, "lin", DAY, "/seller/products/linear-actuator");
    assert_eq!(
        text(&page, "variants-n"),
        "This listing has no variant: it is sold as one product."
    );
    assert_eq!(attr(&page, "edit-stock", "value"), "2100");
    assert_eq!(attr(&page, "addvar", "action"), format!("{base}/variants"));
    let (status, page) = post(
        &mut state,
        "lin",
        DAY,
        &format!("{base}/variants"),
        &[
            ("name", "300 mm stroke"),
            ("extra", "0.00"),
            ("stock", "500"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "hist-0"),
        "Sep 18, 2026, 09:00 · Added variant 300 mm stroke, extra $0.00, stock 500 · Lin Wei"
    );
    let (status, added) = send(
        &mut state,
        "lin",
        DAY,
        &format!("{base}/variants"),
        json!({"name": "500 mm stroke", "extra": "4.50", "stock": 120}),
    );
    assert_eq!(status, 200);
    assert_eq!(added["skus"][1]["id"], "v2");
    assert_eq!(added["skus"][1]["extra_cents"], 450);
    assert_eq!(added["stock"], 620);
    // Two variants cannot share a name, and one needs a name.
    assert_eq!(
        send(
            &mut state,
            "lin",
            DAY,
            &format!("{base}/variants"),
            json!({"name": "500 mm stroke"})
        )
        .0,
        400
    );
    assert_eq!(
        send(
            &mut state,
            "lin",
            DAY,
            &format!("{base}/variants"),
            json!({"stock": 3})
        )
        .0,
        400
    );
    let (_, page) = get(&mut state, "lin", DAY, "/seller/products/linear-actuator");
    assert_eq!(
        text(&page, "variants-n"),
        "2 variants. The listing's stock, 620, is the sum of its variants'."
    );
    assert!(
        !has(&page, "edit-stock"),
        "the stock is the variants' to set"
    );
    assert_eq!(attr(&page, "var-v2-extra", "value"), "4.50");
    assert_eq!(text(&page, "var-v2-go"), "Save variant 500 mm stroke");
    assert_eq!(text(&page, "unvar-v1-go"), "Remove variant 300 mm stroke");
    // Changing one variant's stock changes the listing's.
    let (status, page) = post(
        &mut state,
        "lin",
        2 * DAY,
        &format!("{base}/variants/v2"),
        &[
            ("name", "500 mm stroke"),
            ("extra", "5.00"),
            ("stock", "80"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "hist-2"),
        "Sep 19, 2026, 09:00 · Changed variant 500 mm stroke: extra $4.50 to $5.00, stock 120 \
         to 80 · Lin Wei"
    );
    assert_eq!(shop(&state).products["linear-actuator"].stock, 580);
    // The listing's own stock cannot be set against the sum.
    let (status, refused) = send(&mut state, "lin", 2 * DAY, base, json!({"stock": 9}));
    assert_eq!(status, 400);
    assert!(refused.to_string().contains("sum of its variants"));
    assert_eq!(
        send(&mut state, "lin", 2 * DAY, base, json!({"stock": 580})).0,
        200
    );
    // Removing one leaves the other's stock; an unknown variant and a stranger are refused.
    assert_eq!(
        post(
            &mut state,
            "lin",
            3 * DAY,
            &format!("{base}/variants/v9/remove"),
            &[]
        )
        .0,
        400
    );
    assert_eq!(
        post(
            &mut state,
            "omar",
            3 * DAY,
            &format!("{base}/variants/v1/remove"),
            &[]
        )
        .0,
        400
    );
    let (status, page) = post(
        &mut state,
        "lin",
        3 * DAY,
        &format!("{base}/variants/v1/remove"),
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "hist-3"),
        "Sep 20, 2026, 09:00 · Removed variant 300 mm stroke · Lin Wei"
    );
    let p = &shop(&state).products["linear-actuator"];
    assert_eq!((p.skus.len(), p.stock), (1, 80));
    // A listing made with its variants in one JSON body.
    let (status, made) = send(
        &mut state,
        "lin",
        3 * DAY,
        "/api/seller/products",
        json!({"title": "Shaft Coupling", "category": "machinery", "price": "3.20", "moq": 10,
               "variants": [{"name": "8 mm", "stock": 300}, {"name": "10 mm", "extra": "0.40", "stock": 200}]}),
    );
    assert_eq!(status, 200, "{made}");
    assert_eq!(made["stock"], 500);
    assert_eq!(made["skus"][1]["extra_cents"], 40);
}

/// The product information score: a base up to 5.0 for a complete listing and a bonus up
/// to 1.0, with a level and what would raise it.
#[test]
fn a_listing_has_a_quality_score_at_three_levels() {
    let mut state = load(json!({}));
    // The seeded actuator: a 40-character title, a short description, no keywords, three
    // tiers, three attributes, a lead time, stock, no sample; a store that is verified.
    let (_, page) = get(&mut state, "lin", DAY, "/seller/products/linear-actuator");
    assert_eq!(text(&page, "score"), "Product information score 4.5 · Good");
    assert_eq!(
        text(&page, "tip-0"),
        "Describe the product in 200 characters or more (+0.6)"
    );
    assert_eq!(text(&page, "tip-1"), "Give three keywords or more (+0.5)");
    assert_eq!(text(&page, "tip-2"), "Offer a sample (+0.4)");
    assert!(!has(&page, "tip-3"));
    // A bare listing.
    let (_, bare) = post(
        &mut state,
        "lin",
        DAY,
        "/api/seller/products",
        &[
            ("title", "Hub Motor 250W"),
            ("category", "machinery"),
            ("moq", "10"),
            ("price", "38.50"),
        ],
    );
    assert_eq!(
        text(&bare, "score"),
        "Product information score 1.3 · To be optimized"
    );
    assert_eq!(
        text(&bare, "tip-0"),
        "Use a title of 40 to 128 characters (+0.7)"
    );
    // The same listing, completed.
    let long = "A brushless hub motor for carts and rovers, wound for 24 V and 36 V packs, with \
                a sealed planetary stage, hall sensors, a keyed 12 mm axle and a cable gland \
                rated IP65; every unit is run in and tested before it is packed.";
    assert!(long.chars().count() >= 200);
    let (status, _) = send(
        &mut state,
        "lin",
        DAY,
        "/api/seller/products/hub-motor-250w",
        json!({"title": "Hub Motor 250W, 8 inch, Brushless, for Carts and Rovers",
               "description": long, "keywords": ["hub motor", "brushless", "rover"],
               "lead_days": 10, "sample_price": "45", "sample_max": 1, "stock": 400,
               "tiers": [{"min_qty": 10, "price": "38.50"}, {"min_qty": 50, "price": "35"},
                         {"min_qty": 200, "price": "32"}]}),
    );
    assert_eq!(status, 200);
    for name in ["24 V", "36 V"] {
        send(
            &mut state,
            "lin",
            DAY,
            "/api/seller/products/hub-motor-250w/variants",
            json!({"name": name, "stock": 200}),
        );
    }
    let (_, full) = get(&mut state, "lin", DAY, "/seller/products/hub-motor-250w");
    assert_eq!(
        text(&full, "score"),
        "Product information score 6.0 · High quality"
    );
    assert!(!has(&full, "tip-0"));
    let (_, table) = get(&mut state, "lin", DAY, "/seller/products");
    assert_eq!(
        text(&table, "li-hub-motor-250w-score"),
        "6.0 · High quality"
    );
    assert_eq!(text(&table, "li-linear-actuator-score"), "4.5 · Good");
    let listed = api(&mut state, "lin", DAY, "/api/seller/products");
    let scores: Vec<(String, u64)> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["id"].as_str().unwrap().to_owned(),
                p["score"]["tenths"].as_u64().unwrap(),
            )
        })
        .collect();
    assert!(scores.contains(&("hub-motor-250w".into(), 60)));
    assert!(scores.contains(&("linear-actuator".into(), 45)));
}

/// Analytics: impressions and views are counted when a page is drawn, once a request and
/// never for the store's own members; inquiries, orders and revenue come from the records
/// that name the listing; a world seeds past days.
#[test]
fn analytics_count_what_was_shown_opened_asked_and_ordered() {
    let now = 20 * DAY;
    let mut state = load(json!({
        "products": {"rival-actuator": {
            "id": "rival-actuator", "supplier": "hartbeam", "category": "machinery",
            "title": "Linear Actuator 24V, 200mm", "price_cents": 2400, "moq": 5, "stock": 900,
            "price_tiers": [{"min_qty": 5, "price_cents": 2400}]}},
        "stats": {
            "linear-actuator": {"2026-09-20": {"impressions": 100, "views": 10, "inquiries": 2,
                                               "orders": 1, "units": 5, "revenue_cents": 12900}},
            "rival-actuator": {"2026-10-01": {"impressions": 400, "views": 40, "inquiries": 5,
                                              "orders": 3, "units": 30, "revenue_cents": 90000}}
        },
        "conversations": {"c9": {"id": "c9", "buyer": "casey", "supplier": "corvane",
            "product": "linear-actuator", "messages": {"m0001": {"id": "m0001", "from": "casey",
                "side": "buyer", "text": "Do you have the 500 mm stroke?", "tick": 19 * DAY}}}}
    }));
    // Omar searches twice, opens the store's page once and the listing twice.
    for _ in 0..2 {
        let (_, hits) = get(
            &mut state,
            "omar",
            now,
            "/trade/search?SearchText=linear+actuator",
        );
        assert!(has(&hits, "p-linear-actuator"));
        get(
            &mut state,
            "omar",
            now,
            "/product-detail/linear-actuator.html",
        );
    }
    get(&mut state, "omar", now, "/supplier/corvane");
    let day = |s: &ShopState, id: &str| s.stats[id]["2026-10-07"].clone();
    let s = shop(&state);
    assert_eq!(
        (
            day(&s, "linear-actuator").impressions,
            day(&s, "linear-actuator").views
        ),
        (3, 2)
    );
    assert_eq!(day(&s, "servo-motor-400w").impressions, 1);
    assert_eq!(day(&s, "rival-actuator").impressions, 2);
    // The store's own member looks at the same pages: nothing is counted for its listings.
    get(
        &mut state,
        "lin",
        now,
        "/trade/search?SearchText=linear+actuator",
    );
    get(
        &mut state,
        "lin",
        now,
        "/product-detail/linear-actuator.html",
    );
    get(&mut state, "lin", now, "/supplier/corvane");
    let s = shop(&state);
    assert_eq!(
        (
            day(&s, "linear-actuator").impressions,
            day(&s, "linear-actuator").views
        ),
        (3, 2)
    );
    assert_eq!(
        day(&s, "rival-actuator").impressions,
        3,
        "another store's listing was shown to her"
    );
    // Omar asks and orders; neither route knows about analytics.
    let (status, _) = post(
        &mut state,
        "omar",
        now,
        "/api/inquiries",
        &[
            ("product", "linear-actuator"),
            ("qty", "60"),
            ("text", "Sixty by November?"),
        ],
    );
    assert_eq!(status, 200);
    let (status, _) = post(
        &mut state,
        "omar",
        now,
        "/api/orders",
        &[("product", "linear-actuator"), ("qty", "60")],
    );
    assert_eq!(status, 200);

    let (status, page) = get(&mut state, "lin", now, "/seller/analytics");
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "period"),
        "2026-09-08 to 2026-10-07 · the last 30 days"
    );
    // 100 seeded and 3 counted; 10 and 2; 2 seeded, Casey's first message and Omar's
    // inquiry (which is also a message, counted once); 1 seeded order and Omar's.
    let id = "an-linear-actuator";
    assert_eq!(text(&page, &format!("{id}-imp")), "103");
    assert_eq!(text(&page, &format!("{id}-views")), "12");
    assert_eq!(text(&page, &format!("{id}-ctr")), "11.7%");
    assert_eq!(text(&page, &format!("{id}-inq")), "4");
    assert_eq!(text(&page, &format!("{id}-inqrate")), "33.3%");
    assert_eq!(text(&page, &format!("{id}-orders")), "2");
    assert_eq!(text(&page, &format!("{id}-conv")), "16.7%");
    assert_eq!(text(&page, &format!("{id}-rev")), "$1503.00");
    assert_eq!(text(&page, "an-servo-motor-400w-imp"), "1");
    assert_eq!(text(&page, "an-servo-motor-400w-ctr"), "0.0%");
    assert_eq!(text(&page, "tot-impressions"), "Impressions 105");
    assert_eq!(text(&page, "tot-revenue"), "Revenue $1503.00");
    // Shown and never opened or ordered: non-performing.
    assert_eq!(
        text(&page, "np-servo-motor-400w"),
        "400W AC Servo Motor with Driver, 60mm Frame"
    );
    assert!(has(&page, "np-planetary-gearbox") && !has(&page, "np-linear-actuator"));
    // Beside the other stores of its category: one, so it is the average and the leader.
    assert_eq!(
        text(&page, "cmp-title"),
        "Your store in Industrial Machinery"
    );
    assert_eq!(text(&page, "cmp-you-views"), "12");
    assert_eq!(text(&page, "cmp-you-rev"), "$1503.00");
    assert_eq!(text(&page, "cmp-average-views"), "40");
    assert_eq!(text(&page, "cmp-leader-orders"), "3");
    assert_eq!(text(&page, "cmp-leader-rev"), "$900.00");
    // Seven days leave the seeded day out; one listing is shown day by day.
    let week = attr(&page, "days-7", "href");
    assert_eq!(week, "/seller/analytics?days=7");
    let (_, page) = get(&mut state, "lin", now, &week);
    assert_eq!(text(&page, &format!("{id}-imp")), "3");
    assert_eq!(text(&page, &format!("{id}-inq")), "2");
    assert_eq!(text(&page, &format!("{id}-rev")), "$1374.00");
    let one = attr(&page, &format!("{id}-days"), "href");
    assert_eq!(one, "/seller/analytics?days=7&product=linear-actuator");
    let (_, page) = get(&mut state, "lin", now, &one);
    assert_eq!(
        text(&page, "daily-title"),
        "Linear Actuator 12V, 300mm Stroke, 1500N, day by day"
    );
    assert_eq!(text(&page, "day-2026-10-07-views"), "2");
    assert_eq!(text(&page, "day-2026-10-07-orders"), "1");
    assert_eq!(text(&page, "day-2026-10-06-inq"), "1");
    assert_eq!(text(&page, "day-2026-10-01-imp"), "0");
    assert!(!has(&page, "day-2026-09-30-imp"));
    // The same as JSON.
    let data = api(
        &mut state,
        "lin",
        now,
        "/api/seller/analytics?days=30&product=linear-actuator",
    );
    assert_eq!(data["from"], "2026-09-08");
    assert_eq!(data["totals"]["views"], 12);
    let mine = data["listings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["product"] == "linear-actuator")
        .unwrap();
    assert_eq!(mine["revenue_cents"], 150_300);
    assert_eq!(mine["ctr"], "11.7%");
    assert_eq!(
        data["non_performing"],
        json!(["planetary-gearbox", "servo-motor-400w"])
    );
    assert_eq!(data["compare"]["leader"]["revenue_cents"], 90_000);
    let days = data["daily"]["days"].as_array().unwrap();
    assert_eq!(days.len(), 30);
    assert_eq!(days[17]["day"], "2026-09-20");
    assert_eq!(days[17]["impressions"], 100);
    // A buyer has no analytics.
    assert_eq!(get(&mut state, "omar", now, "/seller/analytics").0, 404);
    assert_eq!(get(&mut state, "omar", now, "/api/seller/analytics").0, 404);
}

fn message(id: &str, from: &str, side: &str, tick: u64) -> Value {
    json!({"id": id, "from": from, "side": side, "text": format!("Line {id}"), "tick": tick})
}
fn talk(id: &str, buyer: &str, lines: Value) -> Value {
    json!({"id": id, "buyer": buyer, "supplier": "corvane", "messages": lines})
}

/// The response rate and time: first inquiries and messages of the last 30 days, answered
/// within 24 hours; a late answer and none at all count against the store.
#[test]
fn the_inbox_lists_what_waits_and_the_response_numbers_are_measured() {
    let now = 20 * DAY;
    let mut state = load(json!({}));
    // Until the store has answered anything, a buyer reads the hours it stated.
    let (_, public) = get(&mut state, "omar", now, "/supplier/corvane");
    assert_eq!(text(&public, "response"), "Response time ≤6h");
    let (_, inbox) = get(&mut state, "lin", now, "/seller/inquiries");
    assert_eq!(
        text(&inbox, "response-rate"),
        "Response rate: no first inquiry or message in the last 30 days"
    );
    assert_eq!(text(&inbox, "empty"), "Nothing waits for a first answer.");
    cw_internet::merge(
        &mut state,
        &json!({"conversations": {
            // Answered in two hours.
            "c1": talk("c1", "omar", json!({
                "m0001": message("m0001", "omar", "buyer", 10 * DAY),
                "m0002": message("m0002", "lin", "supplier", 10 * DAY + 2 * HOUR),
                "m0003": message("m0003", "omar", "buyer", 11 * DAY)})),
            // Answered two days later, by the store's contact.
            "c2": talk("c2", "casey", json!({
                "m0001": message("m0001", "casey", "buyer", 12 * DAY),
                "m0002": message("m0002", "", "supplier", 14 * DAY)})),
            // Never answered.
            "c3": talk("c3", "dana", json!({
                "m0001": message("m0001", "dana", "buyer", 15 * DAY),
                "m0002": message("m0002", "dana", "buyer", 16 * DAY)})),
            // Asked an hour ago: not yet held against the store.
            "c4": talk("c4", "eve", json!({
                "m0001": message("m0001", "eve", "buyer", now - HOUR)})),
            // Another store's conversation is not this store's.
            "c5": {"id": "c5", "buyer": "omar", "supplier": "hartbeam", "messages": {
                "m0001": message("m0001", "omar", "buyer", 15 * DAY)}}
        }}),
    );
    let (_, inbox) = get(&mut state, "lin", now, "/seller/inquiries");
    assert_eq!(
        text(&inbox, "response-rate"),
        "Response rate: 33% (1 of 3 first inquiries and messages of the last 30 days answered \
         within 24 hours)"
    );
    assert_eq!(
        text(&inbox, "response-time"),
        "Average response time: 25.0 h to the first reply"
    );
    assert_eq!(text(&inbox, "waiting-n"), "2 waiting for a first answer");
    assert_eq!(text(&inbox, "wait-c3-wait"), "Waiting 5 days");
    assert_eq!(text(&inbox, "wait-c3-from"), "From dana · Oct 2, 2026");
    assert_eq!(text(&inbox, "wait-c3-text"), "Line m0001");
    assert_eq!(text(&inbox, "wait-c4-wait"), "Waiting 1 hour");
    assert_eq!(
        attr(&inbox, "wait-c3", "href"),
        "/message/messenger.htm?c=c3"
    );
    assert!(!has(&inbox, "wait-c1") && !has(&inbox, "wait-c2") && !has(&inbox, "wait-c5"));
    let data = api(&mut state, "lin", now, "/api/seller/inbox");
    assert_eq!(data["response_rate"], "33%");
    assert_eq!(data["response_time"], "25.0 h");
    assert_eq!(data["waiting"][0]["conversation"], "c3");
    assert_eq!(data["waiting"][0]["waited_us"], 5 * DAY);
    assert_eq!(data["waiting"][1]["buyer"], "eve");
    // The public page and the store's card say the measured numbers now.
    let (_, public) = get(&mut state, "omar", now, "/supplier/corvane");
    assert_eq!(
        text(&public, "response"),
        "Response rate 33% · Response time 25.0 h"
    );
    let (_, found) = get(&mut state, "omar", now, "/factory/index.html?q=corvane");
    assert_eq!(
        text(&found, "sup-corvane-response"),
        "Response rate 33% · Response time 25.0 h"
    );
    // Lin answers Dana through the messenger: the line leaves the inbox and counts, late.
    let (status, _) = post(
        &mut state,
        "lin",
        now,
        "/api/messages",
        &[("conversation", "c3"), ("text", "Sorry for the wait.")],
    );
    assert_eq!(status, 200);
    let data = api(&mut state, "lin", now, "/api/seller/inbox");
    assert_eq!(data["waiting"].as_array().unwrap().len(), 1);
    assert_eq!(data["answered_within_24h"], 1);
    assert_eq!(data["first_contacts"], 3);
    // (2 + 48 + 120) hours over three answers.
    assert_eq!(data["response_time"], "56.7 h");
    // An inquiry waits until it is quoted, and is the conversation's own line here.
    let (_, _) = post(
        &mut state,
        "zoe",
        now,
        "/api/inquiries",
        &[("product", "planetary-gearbox"), ("qty", "40")],
    );
    let (_, inbox) = get(&mut state, "lin", now + 3 * HOUR, "/seller/inquiries");
    assert_eq!(text(&inbox, "waiting-n"), "2 waiting for a first answer");
    assert_eq!(
        text(&inbox, "inq-rfq-1-t"),
        "Planetary Gearbox 60mm, Ratio 10:1, Low Backlash"
    );
    assert_eq!(text(&inbox, "inq-rfq-1-qty"), "40 pieces");
    assert_eq!(text(&inbox, "inq-rfq-1-wait"), "Waiting 3 hours");
    assert_eq!(attr(&inbox, "inq-rfq-1", "href"), "/rfq/rfq-1");
    let (status, _) = post(
        &mut state,
        "lin",
        now + 4 * HOUR,
        "/api/inquiries/rfq-1/quote",
        &[("price", "55"), ("text", "6 arcmin.")],
    );
    assert_eq!(status, 200);
    let data = api(&mut state, "lin", now + 5 * HOUR, "/api/seller/inbox");
    assert_eq!(data["waiting"].as_array().unwrap().len(), 1, "Eve's");
    assert_eq!(data["answered_within_24h"], 2);
    // Thirty days on, the old conversations are out of the window.
    let later = api(&mut state, "lin", 47 * DAY, "/api/seller/inbox");
    assert_eq!(later["first_contacts"], 2, "Eve's and the inquiry");
    assert_eq!(later["response_rate"], "50%");
    assert_eq!(get(&mut state, "omar", now, "/api/seller/inbox").0, 404);
}

/// Every quote the store gave, with what became of it.
#[test]
fn quotations_say_what_became_of_each() {
    let now = 20 * DAY;
    let quote = |by: &str, price: u64, more: Value| {
        let mut q = json!({"price_cents": price, "text": "FOB", "by": by, "tick": 5 * DAY});
        cw_internet::merge(&mut q, &more);
        q
    };
    let rfq = |id: &str, title: &str, more: Value| {
        let mut i = json!({"id": id, "buyer": "omar", "title": title, "qty": 100, "unit": "piece",
                           "tick": 4 * DAY, "status": "Quoted"});
        cw_internet::merge(&mut i, &more);
        i
    };
    let mut state = load(json!({
        "inquiries": {
            "rfq-1": rfq("rfq-1", "Open request", json!({"quotes": {"corvane": quote("lin", 1000, json!({}))}})),
            "rfq-2": rfq("rfq-2", "Taken request", json!({"status": "Ordered",
                "quotes": {"corvane": quote("lin", 2000, json!({})), "hartbeam": quote("mei", 2100, json!({}))}})),
            "rfq-3": rfq("rfq-3", "Lapsed request", json!({
                "quotes": {"corvane": quote("lin", 3000, json!({"valid_until": 10 * DAY}))}})),
            "rfq-4": rfq("rfq-4", "Lost request", json!({"status": "Ordered",
                "quotes": {"corvane": quote("lin", 4000, json!({})), "hartbeam": quote("mei", 3900, json!({}))}})),
            "rfq-5": rfq("rfq-5", "Not ours", json!({"quotes": {"hartbeam": quote("mei", 5000, json!({}))}}))
        },
        "orders": {
            "30001": {"id": "30001", "buyer": "omar", "supplier": "corvane", "status": "Unpaid",
                      "tick": 6 * DAY, "inquiry": "rfq-2", "total_cents": 200000},
            "30002": {"id": "30002", "buyer": "omar", "supplier": "hartbeam", "status": "Unpaid",
                      "tick": 6 * DAY, "inquiry": "rfq-4", "total_cents": 390000}
        },
        "conversations": {"c1": talk("c1", "omar", json!({"m0001": message("m0001", "omar", "buyer", DAY)}))},
        "documents": {
            "QT-1": {"id": "QT-1", "kind": "quotation", "supplier": "corvane", "buyer": "omar", "by": "lin",
                     "tick": 8 * DAY, "conversation": "c1", "shipping_cents": 5000,
                     "lines": [{"title": "Servo motor", "qty": 10, "unit": "set", "price_cents": 11500}]},
            "PI-1": {"id": "PI-1", "kind": "invoice", "supplier": "corvane", "buyer": "omar", "tick": 9 * DAY}
        }
    }));
    let (status, page) = get(&mut state, "lin", now, "/seller/quotations");
    assert_eq!(status, 200);
    assert_eq!(text(&page, "lead"), "5 quotations");
    // Newest first: the document, then the four quotes in the order of their requests.
    assert_eq!(text(&page, "qt-0-what"), "Servo motor");
    assert_eq!(text(&page, "qt-0-price"), "$1200.00");
    assert_eq!(text(&page, "qt-0-state"), "Open");
    assert_eq!(
        attr(&page, "qt-0-chat", "href"),
        "/message/messenger.htm?c=c1"
    );
    assert_eq!(text(&page, "qt-1-what"), "Open request");
    assert_eq!(text(&page, "qt-1-buyer"), "To Omar Haddad · Sep 22, 2026");
    assert_eq!(text(&page, "qt-1-state"), "Open");
    assert_eq!(attr(&page, "qt-1-rfq", "href"), "/rfq/rfq-1");
    assert_eq!(text(&page, "qt-2-state"), "Taken as an order");
    assert_eq!(attr(&page, "qt-2-order", "href"), "/order/30001");
    assert_eq!(text(&page, "qt-3-state"), "Lapsed");
    assert_eq!(text(&page, "qt-4-state"), "Lost to another store");
    assert!(!has(&page, "qt-4-order") && !has(&page, "qt-5-what"));
    let data = api(&mut state, "lin", now, "/api/seller/quotations");
    let states: Vec<&str> = data
        .as_array()
        .unwrap()
        .iter()
        .map(|q| q["state"].as_str().unwrap())
        .collect();
    assert_eq!(
        states,
        [
            "Open",
            "Open",
            "Taken as an order",
            "Lapsed",
            "Lost to another store"
        ]
    );
    assert_eq!(
        api(&mut state, "lin", now, "/api/seller/summary")["quotations_open"],
        2
    );
    assert_eq!(get(&mut state, "omar", now, "/seller/quotations").0, 404);
}

/// The requests a store may bid on, and its quota of quotes for the month by membership.
#[test]
fn the_rfq_market_lists_open_requests_and_the_months_quota() {
    let now = 20 * DAY + 5 * HOUR;
    let request = |id: &str, more: Value| {
        let mut i = json!({"id": id, "buyer": "omar", "title": format!("Request {id}"), "qty": 500,
                           "unit": "piece", "tick": 20 * DAY, "status": "New"});
        cw_internet::merge(&mut i, &more);
        i
    };
    let mut state = load(json!({
        "suppliers": {
            "corvane": {"verified": false, "membership": {"quotes": {"2026-10": 3, "2026-09": 19}}},
            "brightquay": {"members": ["bo"]}
        },
        "inquiries": {
            "rfq-1": request("rfq-1", json!({"category": "machinery", "destination": "Oakland, US",
                "quotes": {"hartbeam": {"price_cents": 100, "by": "mei", "tick": 20 * DAY},
                           "corvane": {"price_cents": 90, "by": "lin", "tick": 20 * DAY}}})),
            "rfq-2": request("rfq-2", json!({"category": "lighting", "tick": 19 * DAY})),
            "rfq-3": request("rfq-3", json!({"category": "machinery", "closed": 20 * DAY})),
            "rfq-4": request("rfq-4", json!({"category": "machinery", "expires": 20 * DAY + HOUR})),
            "rfq-5": request("rfq-5", json!({"status": "Ordered"})),
            "rfq-6": request("rfq-6", json!({"supplier": "corvane", "product": "linear-actuator"})),
            "rfq-7": request("rfq-7", json!({"buyer": "lin", "category": "machinery"}))
        }
    }));
    let (status, page) = get(&mut state, "lin", now, "/seller/rfq");
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "quota"),
        "Quotes this month: 3 of 5 used, 2 left (no membership)"
    );
    assert_eq!(text(&page, "inq-rfq-1-t"), "Request rfq-1");
    assert_eq!(text(&page, "inq-rfq-1-qty"), "500 pieces");
    assert_eq!(text(&page, "inq-rfq-1-dest"), "Ship to Oakland, US");
    assert_eq!(text(&page, "inq-rfq-1-slots"), "8 of 10 quote slots left");
    assert_eq!(text(&page, "inq-rfq-1-age"), "Posted 5 hours ago");
    assert_eq!(text(&page, "inq-rfq-1-mine"), "You quoted");
    assert_eq!(attr(&page, "inq-rfq-1", "href"), "/rfq/rfq-1");
    assert_eq!(text(&page, "inq-rfq-2-age"), "Posted 1 day 5 hours ago");
    // Closed, expired, ordered, sent to one store, and the member's own: none is listed.
    for gone in ["rfq-3", "rfq-4", "rfq-5", "rfq-6", "rfq-7"] {
        assert!(!has(&page, &format!("inq-{gone}")), "{gone}");
    }
    // By category.
    assert_eq!(text(&page, "rc-lighting"), "Lights & Lighting");
    let (_, lit) = get(&mut state, "lin", now, &attr(&page, "rc-lighting", "href"));
    assert!(has(&lit, "inq-rfq-2") && !has(&lit, "inq-rfq-1"));
    let data = api(&mut state, "lin", now, "/api/seller/rfq?c=machinery");
    assert_eq!(
        (data["quota"].clone(), data["left"].clone()),
        (json!(5), json!(2))
    );
    assert_eq!(data["requests"].as_array().unwrap().len(), 1);
    assert_eq!(data["requests"][0]["slots_left"], 8);
    assert_eq!(data["requests"][0]["quoted"], true);
    // The quota follows the membership: 20, 40 and 60.
    for (patch, quota, name) in [
        (json!({"membership": {"tier": "gold"}}), 20, "Gold Supplier"),
        (
            json!({"membership": {"tier": "gold-plus"}}),
            40,
            "Gold Supplier Plus",
        ),
        (json!({"verified": true}), 60, "Verified Supplier"),
    ] {
        cw_internet::merge(&mut state, &json!({"suppliers": {"corvane": patch}}));
        let (_, page) = get(&mut state, "lin", now, "/seller/rfq");
        assert_eq!(
            text(&page, "quota"),
            format!(
                "Quotes this month: 3 of {quota} used, {} left ({name})",
                quota - 3
            )
        );
    }
    assert_eq!(get(&mut state, "omar", now, "/seller/rfq").0, 404);
}

/// The store's page: a banner, an introduction, the listings it puts first and its own
/// groups; a buyer sees them with the store's badge, stars and response numbers.
#[test]
fn a_store_edits_its_page_and_buyers_see_it() {
    let mut state = load(json!({"suppliers": {"corvane": {"verified": false}}}));
    let (_, public) = get(&mut state, "omar", DAY, "/supplier/corvane");
    assert!(!has(&public, "badge") && !has(&public, "banner"));
    assert_eq!(text(&public, "stars"), "5 of 5 stars");
    let (_, editor) = get(&mut state, "lin", DAY, "/seller/store");
    assert_eq!(attr(&editor, "page", "action"), "/api/seller/store");
    assert_eq!(
        text(&editor, "showcase-n"),
        "0 of 20 showcases used. Showcased listings come first on the store's page."
    );
    assert_eq!(
        text(&editor, "listing-ids"),
        "Listings on sale: linear-actuator, planetary-gearbox, servo-motor-400w"
    );
    let (status, editor) = post(
        &mut state,
        "lin",
        DAY,
        "/api/seller/store",
        &[
            ("banner", "Motion parts, shipped in 10 days"),
            ("intro", "We wind, machine and test every unit in Suzhou."),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(
        attr(&editor, "page-banner", "value"),
        "Motion parts, shipped in 10 days"
    );
    // The servo first, then the gearbox; then the gearbox put first.
    for product in ["servo-motor-400w", "planetary-gearbox"] {
        let (status, _) = post(
            &mut state,
            "lin",
            DAY,
            "/api/seller/store/showcase",
            &[("product", product), ("step", "add")],
        );
        assert_eq!(status, 200);
    }
    let (_, editor) = get(&mut state, "lin", DAY, "/seller/store");
    assert_eq!(
        text(&editor, "sc-servo-motor-400w"),
        "1. 400W AC Servo Motor with Driver, 60mm Frame"
    );
    assert!(has(&editor, "first-planetary-gearbox") && !has(&editor, "first-servo-motor-400w"));
    assert!(has(&editor, "show-linear-actuator") && !has(&editor, "show-servo-motor-400w"));
    let (status, _) = post(
        &mut state,
        "lin",
        DAY,
        "/api/seller/store/showcase",
        &[("product", "planetary-gearbox"), ("step", "first")],
    );
    assert_eq!(status, 200);
    assert_eq!(
        shop(&state).suppliers["corvane"].page.showcase,
        ["planetary-gearbox", "servo-motor-400w"]
    );
    // Twice is refused, and so are another store's listing and one past the limit.
    let showcase = "/api/seller/store/showcase";
    assert_eq!(
        post(
            &mut state,
            "lin",
            DAY,
            showcase,
            &[("product", "servo-motor-400w")]
        )
        .0,
        400
    );
    assert_eq!(
        post(
            &mut state,
            "lin",
            DAY,
            showcase,
            &[("product", "led-driver-60w")]
        )
        .0,
        400
    );
    let many: Vec<String> = (0..21).map(|_| "linear-actuator".to_owned()).collect();
    assert_eq!(
        send(
            &mut state,
            "lin",
            DAY,
            "/api/seller/store",
            json!({"showcase": many})
        )
        .0,
        200,
        "one listing is one showcase however often it is named"
    );
    send(
        &mut state,
        "lin",
        DAY,
        "/api/seller/store",
        json!({"showcase": ["planetary-gearbox", "servo-motor-400w"]}),
    );
    // Groups.
    let groups = "/api/seller/store/groups";
    for product in ["servo-motor-400w", "planetary-gearbox"] {
        let (status, _) = post(
            &mut state,
            "lin",
            DAY,
            groups,
            &[("step", "add"), ("name", "Rotary"), ("product", product)],
        );
        assert_eq!(status, 200);
    }
    let (status, editor) = post(
        &mut state,
        "lin",
        DAY,
        groups,
        &[
            ("step", "add"),
            ("name", "Linear"),
            ("product", "linear-actuator"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&editor, "grp-0-name"), "Linear");
    assert_eq!(text(&editor, "grp-1-name"), "Rotary");
    assert_eq!(
        text(&editor, "ungrp-1-planetary-gearbox-go"),
        "Remove Planetary Gearbox 60mm, Ratio 10:1, Low Backlash from Rotary"
    );
    assert_eq!(
        post(
            &mut state,
            "lin",
            DAY,
            groups,
            &[("name", "Rotary"), ("product", "servo-motor-400w")]
        )
        .0,
        400,
        "already in the group"
    );
    let (status, _) = post(
        &mut state,
        "lin",
        DAY,
        groups,
        &[
            ("step", "remove"),
            ("name", "Rotary"),
            ("product", "planetary-gearbox"),
        ],
    );
    assert_eq!(status, 200);
    let (status, _) = post(
        &mut state,
        "lin",
        DAY,
        groups,
        &[("step", "delete"), ("name", "Linear")],
    );
    assert_eq!(status, 200);
    let page = &shop(&state).suppliers["corvane"].page;
    assert_eq!(page.groups.len(), 1);
    assert_eq!(page.groups["Rotary"], ["servo-motor-400w"]);
    // A buyer's view: the showcased listings lead the grid.
    cw_internet::merge(
        &mut state,
        &json!({"suppliers": {"corvane": {"membership": {"tier": "gold-plus"}}}}),
    );
    let (_, public) = get(&mut state, "omar", DAY, "/supplier/corvane");
    assert_eq!(text(&public, "badge"), "Gold Supplier Plus");
    assert_eq!(text(&public, "banner"), "Motion parts, shipped in 10 days");
    assert_eq!(
        text(&public, "intro"),
        "We wind, machine and test every unit in Suzhou."
    );
    assert_eq!(text(&public, "grp-0"), "Rotary");
    assert_eq!(
        attr(&public, "grp-0-servo-motor-400w", "href"),
        "/product-detail/servo-motor-400w.html"
    );
    let order: Vec<usize> = [
        "p-planetary-gearbox",
        "p-servo-motor-400w",
        "p-linear-actuator",
    ]
    .iter()
    .map(|id| public.find(&format!("id=\"{id}\"")).unwrap())
    .collect();
    assert!(order[0] < order[1] && order[1] < order[2], "{order:?}");
    let (_, found) = get(&mut state, "omar", DAY, "/factory/index.html?q=corvane");
    assert!(text(&found, "sup-corvane-name").ends_with("Gold Supplier Plus"));
    let data = api(&mut state, "lin", DAY, "/api/seller/store");
    assert_eq!(data["page"]["showcase"][0], "planetary-gearbox");
    assert_eq!(data["badge"], "Gold Supplier Plus");
    // A Verified Supplier has 60 showcases.
    cw_internet::merge(
        &mut state,
        &json!({"suppliers": {"corvane": {"verified": true}}}),
    );
    assert_eq!(
        api(&mut state, "lin", DAY, "/api/seller/store")["showcases"],
        60
    );
    assert_eq!(
        post(
            &mut state,
            "omar",
            DAY,
            "/api/seller/store",
            &[("banner", "x")]
        )
        .0,
        400
    );
}

/// The simulated bank and the site's account at it.
fn rails() -> Value {
    json!({"rails": {"host": "alibaba.com", "merchant": "ALIBABA.COM",
        "bank": {"host": "meridianbank.com", "account": "acct-funds", "routing": "021000021",
                 "number": "4400112233", "holder": "Alibaba.com client funds", "bank": "Meridian Bank"},
        "supplier_fee_bps": 250}})
}

/// A store buys a membership through the checkout; the payment turning up turns it on for
/// a year, and a timer ends it.
#[test]
fn a_membership_is_bought_and_lapses_after_a_year() {
    let mut overlay = rails();
    cw_internet::merge(
        &mut overlay,
        &json!({"suppliers": {"corvane": {"verified": false}}}),
    );
    let mut state = load(overlay);
    let (_, page) = get(&mut state, "lin", DAY, "/seller/membership");
    assert_eq!(text(&page, "tier"), "No membership");
    assert_eq!(text(&page, "mt-gold-price"), "$2999.00 a year");
    assert_eq!(text(&page, "mt-gold-quota"), "20 quotes a month");
    assert_eq!(text(&page, "mt-gold-plus-quota"), "40 quotes a month");
    assert_eq!(text(&page, "mt-verified-quota"), "60 quotes a month");
    assert_eq!(text(&page, "mt-verified-showcase"), "60 showcases");
    assert_eq!(text(&page, "mt-none-quota"), "5 quotes a month");
    assert!(text(&page, "prices-note").contains("invented"));
    assert!(!has(&page, "audit-request"), "a check needs a membership");
    // Buying leads to the checkout, which bills the tier asked for.
    assert_eq!(attr(&page, "buy-gold", "action"), "/api/seller/membership");
    let (status, checkout) = post(
        &mut state,
        "lin",
        DAY,
        "/api/seller/membership",
        &[("tier", "gold")],
    );
    assert_eq!(status, 200);
    assert!(
        checkout.contains("Gold Supplier membership, one year") && checkout.contains("$2999.00"),
        "the checkout bills a year of Gold Supplier"
    );
    assert_eq!(
        post(
            &mut state,
            "lin",
            DAY,
            "/api/seller/membership",
            &[("tier", "platinum")]
        )
        .0,
        400
    );
    assert_eq!(
        post(
            &mut state,
            "omar",
            DAY,
            "/api/seller/membership",
            &[("tier", "gold")]
        )
        .0,
        400
    );
    // The store pays by wire; the bank's list of wires shows it arrived.
    let (status, payment) = send(
        &mut state,
        "lin",
        DAY,
        "/api/payments",
        json!({"membership": "corvane", "method": "wire"}),
    );
    assert_eq!(status, 200, "{payment}");
    assert_eq!(payment["amount_cents"], 299_900);
    assert_eq!(payment["purpose"], "membership");
    let code = payment["code"].as_str().unwrap().to_owned();
    assert_eq!(shop(&state).suppliers["corvane"].membership.tier, "");
    let effects = reply(
        &mut state,
        2 * DAY,
        "pay:wires",
        200,
        json!([{"direction": "in", "status": "received", "wire": {
            "imad": "20260919MMQFMP9N000001", "amount_cents": 299_900, "memo": code,
            "sender_name": "Corvane Motion", "sender_routing": "026009593", "sender_account": "7711"}}]),
    );
    let s = shop(&state);
    let m = &s.suppliers["corvane"].membership;
    assert_eq!(
        (m.tier.as_str(), m.since, m.renews),
        ("gold", 2 * DAY, 367 * DAY)
    );
    assert!(
        effects.iter().any(
            |e| matches!(e, ServiceEffect::Schedule { delay_us, token, .. }
            if *delay_us == 365 * DAY && token == "store:lapse:corvane")
        ),
        "{effects:?}"
    );
    let (_, page) = get(&mut state, "lin", 3 * DAY, "/seller/membership");
    assert_eq!(
        text(&page, "tier"),
        "Gold Supplier, since Sep 19, 2026, until Sep 19, 2027"
    );
    assert!(!has(&page, "buy-gold"));
    assert_eq!(
        text(&page, "buy-gold-plus-go"),
        "Upgrade to Gold Supplier Plus for a year"
    );
    let (_, public) = get(&mut state, "omar", 3 * DAY, "/supplier/corvane");
    assert_eq!(text(&public, "badge"), "Gold Supplier");
    assert_eq!(
        api(&mut state, "lin", 3 * DAY, "/api/seller/membership")["quote_quota"],
        20
    );
    // The same tier is not bought twice; the next one is, at its own price.
    assert_eq!(
        post(
            &mut state,
            "lin",
            3 * DAY,
            "/api/seller/membership",
            &[("tier", "gold")]
        )
        .0,
        400
    );
    let (status, upgrade) = send(
        &mut state,
        "lin",
        3 * DAY,
        "/api/seller/membership",
        json!({"tier": "gold-plus"}),
    );
    assert_eq!(status, 200);
    assert_eq!(upgrade["pay"], "/payment/checkout?membership=corvane");
    let (_, payment) = send(
        &mut state,
        "lin",
        3 * DAY,
        "/api/payments",
        json!({"membership": "corvane", "method": "wire"}),
    );
    assert_eq!(payment["amount_cents"], 599_900);
    reply(
        &mut state,
        4 * DAY,
        "pay:wires",
        200,
        json!([{"direction": "in", "status": "received", "wire": {
            "imad": "20260921MMQFMP9N000002", "amount_cents": 599_900,
            "memo": payment["code"].as_str().unwrap()}}]),
    );
    let m = shop(&state).suppliers["corvane"].membership.clone();
    assert_eq!((m.tier.as_str(), m.renews), ("gold-plus", 369 * DAY));
    // The first purchase's timer comes too early for the second year and ends nothing.
    timer(&mut state, 367 * DAY, "store:lapse:corvane");
    assert_eq!(
        shop(&state).suppliers["corvane"].membership.tier,
        "gold-plus"
    );
    timer(&mut state, 369 * DAY, "store:lapse:corvane");
    let m = shop(&state).suppliers["corvane"].membership.clone();
    assert_eq!((m.tier.as_str(), m.since, m.renews), ("", 0, 0));
    let (_, page) = get(&mut state, "lin", 370 * DAY, "/seller/membership");
    assert_eq!(text(&page, "tier"), "No membership");
    assert!(has(&page, "buy-gold"));
}

/// A Verified Supplier is checked on site: asked for, scheduled, and passed by timers; a
/// world can fail the check before the visit.
#[test]
fn the_on_site_check_makes_a_store_a_verified_supplier() {
    let mut state = load(json!({"suppliers": {
        "corvane": {"verified": false, "membership": {"tier": "gold", "since": DAY, "renews": 366 * DAY}},
        "hartbeam": {"verified": false}
    }}));
    let (_, page) = get(&mut state, "lin", 2 * DAY, "/seller/membership");
    assert!(text(&page, "audit").starts_with("A third party visits the factory"));
    // A store with no membership cannot ask.
    assert_eq!(
        post(
            &mut state,
            "mei",
            2 * DAY,
            "/api/seller/membership/audit",
            &[]
        )
        .0,
        400
    );
    let (status, page, effects) = post_fx(
        &mut state,
        "lin",
        2 * DAY,
        "/api/seller/membership/audit",
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "audit"),
        "On-site check requested. It will be scheduled by Sep 21, 2026."
    );
    assert!(!has(&page, "audit-request"));
    assert!(
        matches!(&effects[..], [ServiceEffect::Schedule { delay_us, token, .. }]
            if *delay_us == 2 * DAY && token == "store:audit:corvane"),
        "{effects:?}"
    );
    assert_eq!(
        post(
            &mut state,
            "lin",
            2 * DAY,
            "/api/seller/membership/audit",
            &[]
        )
        .0,
        400,
        "one check at a time"
    );
    // The first timer schedules the visit and sets the timer for it.
    let next = timer(&mut state, 4 * DAY, "store:audit:corvane");
    assert!(
        matches!(&next[..], [ServiceEffect::Schedule { delay_us, token, .. }]
            if *delay_us == 5 * DAY && token == "store:audit:corvane"),
        "{next:?}"
    );
    let (_, page) = get(&mut state, "lin", 5 * DAY, "/seller/membership");
    assert_eq!(
        text(&page, "audit"),
        "On-site check scheduled for Sep 26, 2026."
    );
    assert!(!shop(&state).suppliers["corvane"].verified);
    // The visit passes.
    assert!(timer(&mut state, 9 * DAY, "store:audit:corvane").is_empty());
    let s = shop(&state);
    assert!(s.suppliers["corvane"].verified);
    assert_eq!(s.suppliers["corvane"].membership.audit, "Passed");
    let (_, public) = get(&mut state, "omar", 10 * DAY, "/supplier/corvane");
    assert_eq!(text(&public, "badge"), "Verified Supplier");
    let (_, page) = get(&mut state, "lin", 10 * DAY, "/seller/membership");
    assert_eq!(
        text(&page, "audit"),
        "On-site check passed on Sep 26, 2026."
    );
    assert_eq!(
        api(&mut state, "lin", 10 * DAY, "/api/seller/membership")["quote_quota"],
        60
    );
    // When the membership ends, so does the tag it brought.
    timer(&mut state, 366 * DAY, "store:lapse:corvane");
    assert!(!shop(&state).suppliers["corvane"].verified);

    // A world fails a check by writing its state before the visit.
    let mut state = load(json!({"suppliers": {"corvane": {"verified": false,
        "membership": {"tier": "gold", "since": DAY, "renews": 366 * DAY}}}}));
    post(
        &mut state,
        "lin",
        2 * DAY,
        "/api/seller/membership/audit",
        &[],
    );
    timer(&mut state, 4 * DAY, "store:audit:corvane");
    cw_internet::merge(
        &mut state,
        &json!({"suppliers": {"corvane": {"membership": {"audit": "Failed"}}}}),
    );
    assert!(timer(&mut state, 9 * DAY, "store:audit:corvane").is_empty());
    let s = shop(&state);
    assert!(!s.suppliers["corvane"].verified);
    let (_, page) = get(&mut state, "lin", 10 * DAY, "/seller/membership");
    assert_eq!(
        text(&page, "audit"),
        "The on-site check did not pass. The store may ask for another."
    );
    assert!(has(&page, "audit-request"));
}

fn notice(id: &str, kind: &str, points: u64, tick: u64) -> Value {
    json!({"id": id, "actor": "lin", "kind": kind, "points": points, "tick": tick,
           "reason": format!("Reason of {id}")})
}

/// Policy notices carry penalty points; a notice is acknowledged and may be appealed within
/// three days; an appeal the platform upholds removes its points.
#[test]
fn a_notice_carries_points_and_an_appeal_can_remove_them() {
    let mut state = load(json!({"security": {"notices": {
        "n1": notice("n1", "warning", 6, 10 * DAY),
        "n2": notice("n2", "warning", 12, 5 * DAY),
        "n3": {"id": "n3", "actor": "omar", "kind": "warning", "points": 3, "tick": 10 * DAY,
               "reason": "A buyer's own notice"}
    }}}));
    let now = 11 * DAY;
    let (status, page) = get(&mut state, "lin", now, "/seller/notices");
    assert_eq!(status, 200);
    assert_eq!(text(&page, "points"), "Penalty points: 18");
    assert_eq!(text(&page, "standing"), "Points on record");
    assert_eq!(
        text(&page, "th-1"),
        "At 36 points the store's star rating is not shown."
    );
    assert_eq!(text(&page, "nt-n1-kind"), "Warning");
    assert_eq!(text(&page, "nt-n1-reason"), "Reason of n1");
    assert_eq!(
        text(&page, "nt-n1-when"),
        "Sep 27, 2026, 09:00 · to Lin Wei"
    );
    assert_eq!(text(&page, "nt-n1-points"), "6 points");
    assert_eq!(text(&page, "nt-n1-ack"), "Not acknowledged");
    assert!(
        !has(&page, "nt-n3-kind"),
        "a buyer's notice is not the store's"
    );
    // The older notice is past its three days.
    assert!(has(&page, "appeal-n1") && !has(&page, "appeal-n2"));
    assert_eq!(shop(&state).suppliers["corvane"].points, 18);
    // Acknowledge.
    let (status, page) = post(
        &mut state,
        "lin",
        now,
        "/api/seller/notices/n1/acknowledge",
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&page, "nt-n1-ack"), "Acknowledged Sep 28, 2026");
    assert!(!has(&page, "ack-n1") && has(&page, "ack-n2"));
    // Appeal: with words, in time, once, by a member.
    let appeal = "/api/seller/notices/n1/appeal";
    assert_eq!(
        post(&mut state, "lin", now, appeal, &[("text", " ")]).0,
        400
    );
    assert_eq!(
        post(&mut state, "omar", now, appeal, &[("text", "Not ours")]).0,
        400
    );
    let (status, late) = post(
        &mut state,
        "lin",
        now,
        "/api/seller/notices/n2/appeal",
        &[("text", "Too late")],
    );
    assert_eq!(status, 400);
    assert!(late.contains("within 3 days"));
    let (status, page) = post(
        &mut state,
        "lin",
        now,
        appeal,
        &[("text", "The listing is our own design.")],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "nt-n1-appeal"),
        "Appeal submitted, waiting for the platform's answer: The listing is our own design."
    );
    assert!(!has(&page, "appeal-n1"));
    assert_eq!(
        post(&mut state, "lin", now, appeal, &[("text", "Again")]).0,
        400
    );
    let data = api(&mut state, "lin", now, "/api/seller/notices");
    assert_eq!(data["points"], 18);
    assert_eq!(data["notices"][0]["id"], "n1");
    assert_eq!(data["notices"][0]["appeal_state"], "Submitted");
    assert_eq!(data["notices"][0]["acknowledged"], now);
    // The platform (the world) upholds it: its points go.
    cw_internet::merge(
        &mut state,
        &json!({"security": {"notices": {"n1": {"appeal_state": "Upheld"}}}}),
    );
    let (_, page) = get(&mut state, "lin", 12 * DAY, "/seller/notices");
    assert_eq!(text(&page, "points"), "Penalty points: 12");
    assert_eq!(text(&page, "nt-n1-points"), "6 points removed");
    assert!(text(&page, "nt-n1-appeal").starts_with("Appeal upheld"));
    // A rejected appeal keeps them, and points lapse twelve months after the notice.
    cw_internet::merge(
        &mut state,
        &json!({"security": {"notices": {"n1": {"appeal_state": "Rejected"}}}}),
    );
    assert_eq!(
        api(&mut state, "lin", 12 * DAY, "/api/seller/notices")["points"],
        18
    );
    let later = api(&mut state, "lin", 372 * DAY, "/api/seller/notices");
    assert_eq!(later["points"], 6, "the notice of day 5 lapsed on day 370");
    assert_eq!(get(&mut state, "omar", now, "/seller/notices").0, 404);
}

/// At 36 points a store shows no stars; at 48 it is closed: its listings come off sale and
/// its members read a closure page.
#[test]
fn a_store_loses_its_stars_at_36_points_and_is_closed_at_48() {
    let mut state = load(json!({"security": {"notices": {
        "n1": notice("n1", "warning", 12, DAY),
        "n2": notice("n2", "warning", 12, DAY),
        "n3": notice("n3", "warning", 12, DAY)
    }}}));
    let now = 2 * DAY;
    let (_, public) = get(&mut state, "omar", now, "/supplier/corvane");
    assert_eq!(text(&public, "stars"), "No star rating");
    let (_, page) = get(&mut state, "lin", now, "/seller/notices");
    assert_eq!(text(&page, "points"), "Penalty points: 36");
    assert_eq!(text(&page, "standing"), "No star rating is shown");
    assert_eq!(get(&mut state, "lin", now, "/seller").0, 200);
    // A fourth violation closes the store.
    cw_internet::merge(
        &mut state,
        &json!({"security": {"notices": {"n4": notice("n4", "warning", 12, 2 * DAY)}}}),
    );
    let now = 3 * DAY;
    let (status, page) = get(&mut state, "lin", now, "/seller");
    assert_eq!(status, 200);
    assert_eq!(text(&page, "lead"), "Your store is closed");
    assert_eq!(
        text(&page, "closure"),
        "Corvane Motion Technology Co., Ltd. was closed on Sep 20, 2026 at 48 penalty points. \
         Its listings are off sale and it takes no new orders."
    );
    for path in [
        "/seller/products",
        "/seller/products/new",
        "/seller/products/linear-actuator",
        "/seller/analytics",
        "/seller/inquiries",
        "/seller/quotations",
        "/seller/rfq",
        "/seller/store",
        "/seller/membership",
        "/seller/monitor",
        "/seller/reviews",
        "/seller/history",
    ] {
        let (_, page) = get(&mut state, "lin", now, path);
        assert!(has(&page, "closure"), "{path}");
    }
    let s = shop(&state);
    assert_eq!(s.suppliers["corvane"].closed, 3 * DAY);
    assert!(s
        .products
        .values()
        .filter(|p| p.supplier == "corvane")
        .all(|p| !p.listed()));
    assert_eq!(
        s.products["linear-actuator"].history.last().unwrap().what,
        "Removed by the platform: the store is closed"
    );
    // Buyers no longer find it, and the monitor recorded the listings coming off sale.
    assert_eq!(
        get(
            &mut state,
            "omar",
            now,
            "/product-detail/linear-actuator.html"
        )
        .0,
        404
    );
    let (_, found) = get(&mut state, "omar", now, "/factory/index.html?q=corvane");
    assert!(!has(&found, "sup-corvane"));
    let (_, public) = get(&mut state, "omar", now, "/supplier/corvane");
    assert_eq!(text(&public, "closed"), "This store is closed.");
    let off: Vec<&str> = s
        .monitor
        .events
        .iter()
        .filter(|e| e.kind == "delisted")
        .map(|e| e.product.as_str())
        .collect();
    assert_eq!(
        off,
        ["linear-actuator", "planetary-gearbox", "servo-motor-400w"]
    );
    // Nothing of the store can be changed, but its notices and its funds are still its.
    for (path, body) in [
        ("/api/seller/products/linear-actuator/relist", vec![]),
        (
            "/api/seller/products/linear-actuator",
            vec![("price", "20.00")],
        ),
        ("/api/seller/store", vec![("banner", "Open again")]),
        ("/api/seller/membership", vec![("tier", "gold")]),
    ] {
        let (status, answer) = post(&mut state, "lin", now, path, &body);
        assert_eq!(status, 400, "{path}");
        assert!(answer.contains("this store is closed"), "{answer}");
    }
    let (status, page) = get(&mut state, "lin", now, "/seller/notices");
    assert_eq!(status, 200);
    assert_eq!(text(&page, "standing"), "The store is closed");
    assert!(has(&page, "closure") && has(&page, "appeal-n4") && has(&page, "to-funds"));
    assert_eq!(get(&mut state, "lin", now, "/seller/funds").0, 200);
    assert_eq!(
        api(&mut state, "lin", now, "/api/seller/summary")["closed"],
        true
    );
    // The appeal of the last notice is upheld: the store opens, and relists what it sells.
    post(
        &mut state,
        "lin",
        now,
        "/api/seller/notices/n4/appeal",
        &[("text", "The evidence was a competitor's.")],
    );
    cw_internet::merge(
        &mut state,
        &json!({"security": {"notices": {"n4": {"appeal_state": "Upheld"}}}}),
    );
    let (_, page) = get(&mut state, "lin", 4 * DAY, "/seller");
    assert_eq!(text(&page, "kpi-points-n"), "36");
    assert_eq!(text(&page, "kpi-listings-n"), "0");
    let (status, _) = post(
        &mut state,
        "lin",
        4 * DAY,
        "/api/seller/products/linear-actuator/relist",
        &[],
    );
    assert_eq!(status, 200);
}

/// Where a store is paid, what each order paid out, and what the site holds for it: the
/// balance is withdrawn to the store's bank account by ACH.
#[test]
fn a_store_names_its_bank_and_withdraws_its_balance() {
    let mut overlay = rails();
    cw_internet::merge(
        &mut overlay,
        &json!({
            "suppliers": {"corvane": {"balance_cents": 133_965}},
            "orders": {
                "30001": {"id": "30001", "buyer": "omar", "supplier": "corvane", "status": "Completed",
                          "tick": DAY, "total_cents": 137_400,
                          "trade": {"payout": {"status": "Held", "amount_cents": 133_965, "fee_cents": 3435, "tick": 6 * DAY}}},
                "30002": {"id": "30002", "buyer": "omar", "supplier": "corvane", "status": "Completed",
                          "tick": 2 * DAY, "total_cents": 20_000,
                          "trade": {"payout": {"status": "Sent", "amount_cents": 19_500, "fee_cents": 500,
                                               "tick": 7 * DAY, "reference": "091000019000042"}}},
                "30003": {"id": "30003", "buyer": "omar", "supplier": "corvane", "status": "Unpaid",
                          "tick": 3 * DAY, "total_cents": 5000}
            }
        }),
    );
    let mut state = load(overlay);
    let now = 8 * DAY;
    let (status, page) = get(&mut state, "lin", now, "/seller/funds");
    assert_eq!(status, 200);
    assert_eq!(text(&page, "balance"), "Held for your store: $1339.65");
    assert_eq!(
        text(&page, "withdraw-note"),
        "Name a bank account below to withdraw the balance."
    );
    assert!(!has(&page, "withdraw"));
    assert_eq!(text(&page, "po-30001-amount"), "$1339.65");
    assert_eq!(text(&page, "po-30001-fee"), "$34.35");
    assert_eq!(text(&page, "po-30001-when"), "Sep 23, 2026");
    assert_eq!(text(&page, "po-30001-state"), "Held by the site");
    assert_eq!(text(&page, "po-30002-ref"), "091000019000042");
    assert_eq!(text(&page, "po-30002-state"), "Sent to the bank");
    assert!(!has(&page, "po-30003-amount"));
    // No account, no withdrawal.
    let withdraw = "/api/seller/funds/withdraw";
    assert_eq!(post(&mut state, "lin", now, withdraw, &[]).0, 400);
    // The bank account: a name, nine digits of routing, an account number.
    let bank = "/api/seller/funds/bank";
    for bad in [
        [
            ("name", ""),
            ("routing", "026009593"),
            ("number", "7711223344"),
        ],
        [
            ("name", "Corvane Motion"),
            ("routing", "02600"),
            ("number", "7711223344"),
        ],
        [
            ("name", "Corvane Motion"),
            ("routing", "026009593"),
            ("number", "77-11"),
        ],
    ] {
        assert_eq!(post(&mut state, "lin", now, bank, &bad).0, 400);
    }
    assert_eq!(
        post(
            &mut state,
            "omar",
            now,
            bank,
            &[
                ("name", "Omar"),
                ("routing", "026009593"),
                ("number", "7711223344")
            ]
        )
        .0,
        400
    );
    let (status, page) = post(
        &mut state,
        "lin",
        now,
        bank,
        &[
            ("name", "Corvane Motion Technology"),
            ("routing", "026009593"),
            ("number", "7711223344"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(attr(&page, "bank-routing", "value"), "026009593");
    assert_eq!(text(&page, "withdraw-go"), "Withdraw to my bank account");
    // Withdraw: one ACH credit from the client-funds account for the whole balance.
    let (status, page, effects) = post_fx(&mut state, "lin", now, withdraw, &[]);
    assert_eq!(status, 200);
    assert_eq!(text(&page, "balance"), "Held for your store: $0.00");
    assert_eq!(text(&page, "wd-0-amount"), "$1339.65");
    assert_eq!(text(&page, "wd-0-state"), "Sent to the bank");
    assert_eq!(text(&page, "wd-0-ref"), "-");
    let [ServiceEffect::HttpAsService {
        request,
        reply_token,
    }] = &effects[..]
    else {
        panic!("{effects:?}");
    };
    assert_eq!(request.url, "http://meridianbank.com/api/ach");
    let sent: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(sent["amount_cents"], 133_965);
    assert_eq!(sent["direction"], "credit");
    assert_eq!(sent["routing"], "026009593");
    assert_eq!(sent["account_number"], "7711223344");
    assert_eq!(sent["account"], "acct-funds");
    assert_eq!(reply_token, "store:withdrawn:corvane:0");
    assert_eq!(
        post(&mut state, "lin", now, withdraw, &[]).0,
        400,
        "nothing left"
    );
    // The bank accepts the entry: the withdrawal has its trace number.
    reply(
        &mut state,
        now,
        "store:withdrawn:corvane:0",
        200,
        json!({"entry": {"trace": "091000019000077"}}),
    );
    let data = api(&mut state, "lin", now, "/api/seller/funds");
    assert_eq!(data["balance_cents"], 0);
    assert_eq!(data["withdrawals"][0]["reference"], "091000019000077");
    assert_eq!(data["bank"]["name"], "Corvane Motion Technology");
    assert_eq!(data["payouts"].as_array().unwrap().len(), 2);
    // A withdrawal the bank refuses comes back to the balance.
    cw_internet::merge(
        &mut state,
        &json!({"suppliers": {"corvane": {"balance_cents": 5000}}}),
    );
    let (_, _, effects) = post_fx(&mut state, "lin", 9 * DAY, withdraw, &[]);
    assert_eq!(effects.len(), 1);
    reply(
        &mut state,
        9 * DAY,
        "store:withdrawn:corvane:1",
        422,
        json!({"error": "account closed"}),
    );
    let (_, page) = get(&mut state, "lin", 9 * DAY, "/seller/funds");
    assert_eq!(text(&page, "balance"), "Held for your store: $50.00");
    assert_eq!(text(&page, "wd-1-state"), "Returned by the bank");
    assert_eq!(get(&mut state, "omar", now, "/seller/funds").0, 404);
}

/// The monitor records a change whoever made it: the store through its form, or the world
/// writing the state. The baseline is taken when the site starts, with no event.
#[test]
fn the_monitor_records_a_form_edit_and_a_raw_state_patch() {
    let mut state = load(json!({}));
    let s = shop(&state);
    assert_eq!(s.monitor.seen.len(), s.products.len());
    assert!(s.monitor.events.is_empty());
    assert_eq!(s.monitor.seen["linear-actuator"].low_cents, 1980);
    // A request that changes nothing writes nothing to the monitor.
    get(&mut state, "lin", DAY, "/seller/monitor");
    assert_eq!(shop(&state).monitor, s.monitor);
    let feed = api(&mut state, "lin", DAY, "/api/seller/monitor");
    assert_eq!(feed["events"], json!([]));
    assert_eq!(feed["last"], 0);

    // The store edits price, minimum order and stock through its form.
    let (status, _) = post(
        &mut state,
        "lin",
        2 * DAY,
        "/api/seller/products/linear-actuator",
        &[("price", "24.80"), ("moq", "10"), ("stock", "1900")],
    );
    assert_eq!(status, 200);
    let feed = api(&mut state, "lin", 2 * DAY, "/api/seller/monitor");
    assert_eq!(
        kinds(&feed),
        [
            row("linear-actuator", "price", "$19.80-25.80", "$18.80-24.80"),
            row("linear-actuator", "moq", "5", "10"),
            row("linear-actuator", "stock", "2100", "1900"),
        ]
    );
    assert_eq!(feed["events"][0]["n"], 1);
    assert_eq!(feed["events"][0]["tick"], 2 * DAY);
    assert_eq!(feed["events"][0]["supplier"], "corvane");
    assert_eq!(feed["last"], 3);

    // The world writes a listing's price, stock and minimum order straight into the state;
    // the site records them at the tick it first sees them.
    cw_internet::merge(
        &mut state,
        &json!({"products": {"servo-motor-400w": {
            "moq": 2, "stock": 12, "title": "AC Servo Motor 400W, 60mm Frame",
            "price_tiers": [{"min_qty": 2, "price_cents": 11900}, {"min_qty": 50, "price_cents": 9900}]
        }}}),
    );
    let feed = api(&mut state, "lin", 3 * DAY, "/api/seller/monitor?since=3");
    assert_eq!(
        kinds(&feed),
        [
            row(
                "servo-motor-400w",
                "title",
                "400W AC Servo Motor with Driver, 60mm Frame",
                "AC Servo Motor 400W, 60mm Frame"
            ),
            row(
                "servo-motor-400w",
                "price",
                "$108.00-123.00",
                "$99.00-119.00"
            ),
            row("servo-motor-400w", "moq", "1", "2"),
            row("servo-motor-400w", "stock", "640", "12"),
        ]
    );
    assert_eq!(feed["events"][0]["tick"], 3 * DAY);
    assert_eq!(feed["last"], 7);
    // Asking again from the last number returns nothing new.
    let feed = api(&mut state, "lin", 3 * DAY, "/api/seller/monitor?since=7");
    assert_eq!(feed["events"], json!([]));
    assert_eq!(feed["last"], 7);

    // Delisted and relisted; a new listing; and one a world removes from the state.
    post(
        &mut state,
        "lin",
        4 * DAY,
        "/api/seller/products/linear-actuator/delist",
        &[],
    );
    post(
        &mut state,
        "lin",
        5 * DAY,
        "/api/seller/products/linear-actuator/relist",
        &[],
    );
    post(
        &mut state,
        "lin",
        5 * DAY,
        "/api/seller/products",
        &[
            ("title", "Hub Motor 250W"),
            ("category", "machinery"),
            ("moq", "10"),
            ("price", "38.50"),
            ("stock", "400"),
        ],
    );
    state["products"]
        .as_object_mut()
        .unwrap()
        .remove("planetary-gearbox");
    let feed = api(&mut state, "lin", 6 * DAY, "/api/seller/monitor?since=7");
    assert_eq!(
        kinds(&feed),
        [
            row("linear-actuator", "delisted", "On sale", "Delisted"),
            row("linear-actuator", "relisted", "Delisted", "On sale"),
            row(
                "hub-motor-250w",
                "new",
                "",
                "$38.50, minimum order 10, stock 400"
            ),
            row(
                "planetary-gearbox",
                "removed",
                "$52.00-65.00, minimum order 1, stock 900",
                ""
            ),
        ]
    );
    assert_eq!(feed["events"][3]["tick"], 6 * DAY);
    assert_eq!(
        feed["events"][3]["title"],
        "Planetary Gearbox 60mm, Ratio 10:1, Low Backlash"
    );
    // One kind, as JSON and as a page.
    let stock = api(&mut state, "lin", 6 * DAY, "/api/seller/monitor?kind=stock");
    assert_eq!(stock["events"].as_array().unwrap().len(), 2);
    let (status, page) = get(&mut state, "lin", 6 * DAY, "/seller/monitor");
    assert_eq!(status, 200);
    assert_eq!(text(&page, "mon-n"), "11 changes · page 1 of 1");
    // Newest first.
    assert_eq!(text(&page, "ev-11-kind"), "Removed");
    assert_eq!(text(&page, "ev-11-when"), "Sep 23, 2026, 09:00");
    assert_eq!(
        text(&page, "ev-11-store"),
        "Corvane Motion Technology Co., Ltd."
    );
    assert_eq!(
        text(&page, "ev-11-from"),
        "$52.00-65.00, minimum order 1, stock 900"
    );
    assert_eq!(text(&page, "ev-11-to"), "-");
    assert_eq!(text(&page, "ev-1-kind"), "Price");
    assert_eq!(text(&page, "ev-1-from"), "$19.80-25.80");
    assert_eq!(text(&page, "ev-1-to"), "$18.80-24.80");
    assert!(page.find("id=\"ev-11-kind\"").unwrap() < page.find("id=\"ev-1-kind\"").unwrap());
    let (_, only) = get(&mut state, "lin", 6 * DAY, &attr(&page, "mk-moq", "href"));
    assert_eq!(text(&only, "mon-n"), "2 changes · page 1 of 1");
    assert!(has(&only, "ev-2-kind") && has(&only, "ev-6-kind") && !has(&only, "ev-1-kind"));
    // One listing's changes over time, and a removed listing's.
    let one = attr(&page, "ev-1-p", "href");
    assert_eq!(one, "/seller/monitor?product=linear-actuator");
    let (_, listing) = get(&mut state, "lin", 6 * DAY, &one);
    assert_eq!(
        text(&listing, "lead"),
        "Linear Actuator 12V, 300mm Stroke, 1500N"
    );
    assert_eq!(text(&listing, "mon-n"), "5 changes recorded");
    assert_eq!(
        text(&listing, "mon-now"),
        "Corvane Motion Technology Co., Ltd. · $18.80-24.80 · minimum order 10 · stock 1,900 · \
         On sale"
    );
    let (_, gone) = get(
        &mut state,
        "lin",
        6 * DAY,
        "/seller/monitor?product=planetary-gearbox",
    );
    assert_eq!(
        text(&gone, "mon-now"),
        "This listing is no longer on the site."
    );
    assert_eq!(text(&gone, "ev-11-kind"), "Removed");
    // The listing's page links to both.
    let (_, edit) = get(
        &mut state,
        "lin",
        6 * DAY,
        "/seller/products/linear-actuator",
    );
    assert_eq!(attr(&edit, "to-monitor", "href"), one);
    // A buyer's account has no monitor.
    assert_eq!(get(&mut state, "omar", 6 * DAY, "/seller/monitor").0, 404);
    assert_eq!(
        get(&mut state, "omar", 6 * DAY, "/api/seller/monitor").0,
        404
    );
    // A timer that finds a change records it too.
    cw_internet::merge(
        &mut state,
        &json!({"products": {"linear-actuator": {"stock": 1500}}}),
    );
    timer(&mut state, 7 * DAY, "store:lapse:corvane");
    let s = shop(&state);
    let last = s.monitor.events.last().unwrap();
    assert_eq!(
        (last.kind.as_str(), last.to.as_str(), last.tick),
        ("stock", "1500", 7 * DAY)
    );
}

/// A store watches competitors: their listings' changes are in its feed, and their
/// listings as they are now on its monitor page.
#[test]
fn a_store_watches_a_competitor_and_polls_the_feed() {
    let mut state = load(json!({}));
    let hartbeam: Vec<String> = shop(&state)
        .products
        .values()
        .filter(|p| p.supplier == "hartbeam")
        .map(|p| p.id.clone())
        .collect();
    let theirs = hartbeam[0].clone();
    // The world moves a competitor's price: Lin does not watch it, and sees nothing.
    let raise = |state: &mut Value, product: &str, stock: u64| {
        cw_internet::merge(state, &json!({"products": {product: {"stock": stock}}}));
    };
    raise(&mut state, &theirs, 7);
    let feed = api(&mut state, "lin", DAY, "/api/seller/monitor");
    assert_eq!(feed["events"], json!([]));
    assert_eq!(
        api(&mut state, "mei", DAY, "/api/seller/monitor")["events"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "its own store sees it"
    );
    // Lin watches Hartbeam from its public page.
    let (_, public) = get(&mut state, "lin", DAY, "/supplier/hartbeam");
    assert_eq!(text(&public, "watch-go"), "Watch this store in the monitor");
    let (status, public) = post(
        &mut state,
        "lin",
        DAY,
        "/api/seller/watching",
        &[("store", "hartbeam"), ("from", "supplier")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&public, "watch-go"), "Stop watching this store");
    assert_eq!(shop(&state).suppliers["corvane"].watching, ["hartbeam"]);
    // A buyer has no such button; a store does not watch itself or a store that is not.
    let (_, as_buyer) = get(&mut state, "omar", DAY, "/supplier/hartbeam");
    assert!(!has(&as_buyer, "watch"));
    let (_, own) = get(&mut state, "lin", DAY, "/supplier/corvane");
    assert!(!has(&own, "watch"));
    let watching = "/api/seller/watching";
    assert_eq!(
        post(&mut state, "lin", DAY, watching, &[("store", "corvane")]).0,
        400
    );
    assert_eq!(
        post(&mut state, "lin", DAY, watching, &[("store", "nonesuch")]).0,
        400
    );
    assert_eq!(
        post(&mut state, "omar", DAY, watching, &[("store", "hartbeam")]).0,
        400
    );
    // A store is named as a person reads it, too: its name toggles the watch as its id does.
    let name = shop(&state).suppliers["hartbeam"].name.to_uppercase();
    assert_eq!(
        post(&mut state, "lin", DAY, watching, &[("store", &name)]).0,
        200
    );
    assert!(shop(&state).suppliers["corvane"].watching.is_empty());
    assert_eq!(
        post(&mut state, "lin", DAY, watching, &[("store", &name)]).0,
        200
    );
    assert_eq!(shop(&state).suppliers["corvane"].watching, ["hartbeam"]);
    // The feed now has the competitor's changes, the earlier one too.
    raise(&mut state, &theirs, 3);
    post(
        &mut state,
        "lin",
        2 * DAY,
        "/api/seller/products/linear-actuator",
        &[("stock", "2000")],
    );
    let feed = api(&mut state, "lin", 2 * DAY, "/api/seller/monitor");
    assert_eq!(feed["watching"], json!(["hartbeam"]));
    assert_eq!(
        kinds(&feed)
            .iter()
            .map(|(p, _, _, to)| (p.as_str(), to.as_str()))
            .collect::<Vec<_>>(),
        [
            (theirs.as_str(), "7"),
            (theirs.as_str(), "3"),
            ("linear-actuator", "2000")
        ]
    );
    // An agent polls with the last number it read, by store.
    let since = feed["events"][0]["n"].as_u64().unwrap();
    let next = api(
        &mut state,
        "lin",
        2 * DAY,
        &format!("/api/seller/monitor?since={since}&store=hartbeam"),
    );
    assert_eq!(next["events"].as_array().unwrap().len(), 1);
    assert_eq!(next["events"][0]["to"], "3");
    let mine = api(&mut state, "lin", 2 * DAY, "/api/seller/monitor?store=mine");
    assert_eq!(mine["events"].as_array().unwrap().len(), 1);
    assert_eq!(mine["events"][0]["product"], "linear-actuator");
    // The page: the watched store's tab and its listings as they are now.
    let (_, page) = get(&mut state, "lin", 2 * DAY, "/seller/monitor");
    assert_eq!(text(&page, "watch-n"), "Watching 1 of 20 stores.");
    assert_eq!(
        attr(&page, "ms-hartbeam", "href"),
        "/seller/monitor?store=hartbeam"
    );
    assert_eq!(attr(&page, "ws-hartbeam", "href"), "/supplier/hartbeam");
    assert_eq!(text(&page, &format!("wl-{theirs}-stock")), "3");
    assert_eq!(text(&page, &format!("wl-{theirs}-state")), "On sale");
    for id in &hartbeam {
        assert!(has(&page, &format!("wl-{id}-price")), "{id}");
    }
    let (_, theirs_only) = get(&mut state, "lin", 2 * DAY, "/seller/monitor?store=hartbeam");
    assert_eq!(text(&theirs_only, "mon-n"), "2 changes · page 1 of 1");
    // The kind tabs keep the store.
    assert_eq!(
        attr(&theirs_only, "mk-stock", "href"),
        "/seller/monitor?store=hartbeam&kind=stock"
    );
    let (_, watched_listing) = get(
        &mut state,
        "lin",
        2 * DAY,
        &format!("/seller/monitor?product={theirs}"),
    );
    assert_eq!(text(&watched_listing, "mon-n"), "2 changes recorded");
    // Unwatch from the monitor page: the competitor's lines leave the feed.
    assert_eq!(
        text(&page, "unwatch-hartbeam-go"),
        format!("Stop watching {}", shop(&state).suppliers["hartbeam"].name)
    );
    let (status, page) = post(
        &mut state,
        "lin",
        3 * DAY,
        watching,
        &[("store", "hartbeam")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&page, "watch-n"), "Watching 0 of 20 stores.");
    assert_eq!(text(&page, "mon-n"), "1 change · page 1 of 1");
    assert_eq!(
        get(
            &mut state,
            "lin",
            3 * DAY,
            &format!("/seller/monitor?product={theirs}")
        )
        .0,
        404
    );
    // At most twenty.
    let all: Vec<String> = shop(&state)
        .suppliers
        .keys()
        .filter(|id| *id != "corvane")
        .cloned()
        .collect();
    assert!(all.len() > 20);
    for (n, id) in all.iter().enumerate() {
        let (status, _) = send(&mut state, "lin", 3 * DAY, watching, json!({"store": id}));
        assert_eq!(status, if n < 20 { 200 } else { 400 }, "{n}");
    }
}

/// The feed keeps its newest 5,000 events and is read a page at a time.
#[test]
fn the_feed_keeps_five_thousand_events_and_has_a_pager() {
    let mut state = load(json!({}));
    let old: Vec<Value> = (1..=5000)
        .map(|n| {
            json!({"n": n, "tick": HOUR, "supplier": "corvane", "product": "linear-actuator",
                   "title": "Linear Actuator", "kind": "stock", "from": n.to_string(),
                   "to": (n + 1).to_string()})
        })
        .collect();
    cw_internet::merge(
        &mut state,
        &json!({"monitor": {"events": old, "next": 5000},
                "products": {"linear-actuator": {"stock": 1, "moq": 6}}}),
    );
    let (_, page) = get(&mut state, "lin", DAY, "/seller/monitor");
    let s = shop(&state);
    assert_eq!(s.monitor.events.len(), 5000);
    assert_eq!(s.monitor.events[0].n, 3);
    assert_eq!(s.monitor.events.last().unwrap().n, 5002);
    assert_eq!(s.monitor.next, 5002);
    assert_eq!(text(&page, "mon-n"), "5,000 changes · page 1 of 167");
    assert!(
        has(&page, "ev-5002-kind") && has(&page, "ev-4973-kind") && !has(&page, "ev-4972-kind")
    );
    assert!(!has(&page, "mon-prev"));
    let older = attr(&page, "mon-next", "href");
    assert_eq!(older, "/seller/monitor?pg=2");
    let (_, page) = get(&mut state, "lin", DAY, &older);
    assert!(has(&page, "ev-4972-kind") && !has(&page, "ev-4973-kind"));
    assert_eq!(attr(&page, "mon-prev", "href"), "/seller/monitor");
    let (_, last) = get(&mut state, "lin", DAY, "/seller/monitor?kind=moq&pg=9");
    assert_eq!(text(&last, "mon-n"), "1 change · page 1 of 1");
}

/// The dashboard counts every part of the back office and links to each page.
#[test]
fn the_dashboard_links_and_counts_every_page() {
    let mut state = load(json!({
        "suppliers": {"corvane": {"balance_cents": 5000, "watching": ["hartbeam"]}},
        "security": {"notices": {"n1": notice("n1", "warning", 3, DAY)}},
        "inquiries": {"rfq-1": {"id": "rfq-1", "buyer": "omar", "title": "Hub motors", "qty": 200,
                                "unit": "piece", "status": "New", "tick": DAY}}
    }));
    let (status, page) = get(&mut state, "lin", 2 * DAY, "/seller");
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "store-level"),
        "Verified Supplier · 5 of 5 stars · response rate - · response time -"
    );
    for (id, n, href) in [
        ("listings", "3", "/seller/products"),
        ("inquiries", "1", "/seller/inquiries"),
        ("quotations", "0", "/seller/quotations"),
        ("rfq", "1", "/seller/rfq"),
        ("notices", "1", "/seller/notices"),
        ("points", "3", "/seller/notices#points"),
        ("watching", "1", "/seller/monitor"),
        ("funds", "$50.00", "/seller/funds"),
    ] {
        assert_eq!(text(&page, &format!("kpi-{id}-n")), n, "{id}");
        assert_eq!(attr(&page, &format!("kpi-{id}"), "href"), href);
    }
    for (id, href) in [
        ("sn-products", "/seller/products"),
        ("sn-analytics", "/seller/analytics"),
        ("sn-inquiries", "/seller/inquiries"),
        ("sn-quotations", "/seller/quotations"),
        ("sn-rfq", "/seller/rfq"),
        ("sn-store", "/seller/store"),
        ("sn-membership", "/seller/membership"),
        ("sn-notices", "/seller/notices"),
        ("sn-funds", "/seller/funds"),
        ("sn-monitor", "/seller/monitor"),
        ("seller-analytics", "/seller/analytics"),
        ("seller-page", "/seller/store"),
        ("seller-membership", "/seller/membership"),
    ] {
        assert_eq!(attr(&page, id, "href"), href);
        assert_eq!(get(&mut state, "lin", 2 * DAY, href).0, 200, "{href}");
    }
    assert_eq!(attr(&page, "sn-home", "aria-current"), "page");
    let summary = api(&mut state, "lin", 2 * DAY, "/api/seller/summary");
    assert_eq!(summary["listings"], 3);
    assert_eq!(summary["rfq_open"], 1);
    assert_eq!(summary["quote_quota"], 60);
    assert_eq!(summary["penalty_points"], 3);
    assert_eq!(summary["notices_unacknowledged"], 1);
    assert_eq!(summary["balance_cents"], 5000);
    assert_eq!(summary["membership"], "verified");
    assert_eq!(summary["watching"], 1);
    assert_eq!(
        api(&mut state, "lin", 2 * DAY, "/api/seller/history"),
        json!([])
    );
}
