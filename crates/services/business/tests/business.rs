//! The three business services driven as the browser and the kernel drive them: form
//! posts, page views, the effects a service asks for and the answers it is handed back.
use cw_protocol::{HttpRequest, HttpResponse};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_business::{AdsService, HostingService, PaymentsService};
use serde_json::{json, Value};

fn ctx(actor: &str, tick: u64) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: format!("{actor}-machine"),
        tick,
        seed: 7,
        instance: "biz".into(),
    }
}
fn get(svc: &dyn Service, state: &mut Value, actor: &str, url: &str) -> HttpResponse {
    svc.handle(state, &ctx(actor, 1_000), &HttpRequest::get(url))
        .unwrap()
}
fn form_request(url: &str, fields: &[(&str, &str)]) -> HttpRequest {
    let mut r = HttpRequest::get(url);
    r.method = "POST".into();
    r.headers.insert(
        "content-type".into(),
        "application/x-www-form-urlencoded".into(),
    );
    r.body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish()
        .into_bytes();
    r
}
fn post(
    svc: &dyn Service,
    state: &mut Value,
    actor: &str,
    tick: u64,
    url: &str,
    fields: &[(&str, &str)],
) -> (HttpResponse, Vec<ServiceEffect>) {
    let t = svc
        .handle_with_effects(state, &ctx(actor, tick), &form_request(url, fields))
        .unwrap();
    (t.response, t.effects)
}
fn location(r: &HttpResponse) -> String {
    assert!(
        matches!(r.status, 302 | 303),
        "expected a redirect, got {} {}",
        r.status,
        String::from_utf8_lossy(&r.body)
    );
    r.header("location").unwrap().to_owned()
}
fn body(r: &HttpResponse) -> String {
    String::from_utf8(r.body.clone()).unwrap()
}
/// A dashboard page as the browser receives it: strict HTML, every control with an id.
fn page(r: &HttpResponse) -> String {
    assert_eq!(
        r.header("content-type"),
        Some(cw_service_common::html::HTML_MEDIA_TYPE)
    );
    let html = body(r);
    cw_service_common::html::validate_strict(&html).unwrap_or_else(|e| panic!("{e}\n{html}"));
    html
}

// ------------------------------------------------------------------- hosting

fn hosting() -> Value {
    HostingService
        .initialize(
            json!({
                "brand": "Netlify",
                "dashboard": ["app.netlify.com", "netlify.com"],
                "site_domain": "netlify.app",
                "registrar": {"tlds": ["store", "shop"], "price_cents": 1299},
            }),
            &ctx("alice", 0),
        )
        .unwrap()
}

#[test]
fn a_site_deployed_from_the_dashboard_is_served_at_its_name_and_its_domain() {
    let svc = &HostingService;
    let mut s = hosting();
    page(&get(svc, &mut s, "alice", "http://app.netlify.com/"));
    let (r, _) = post(
        svc,
        &mut s,
        "alice",
        10,
        "http://app.netlify.com/sites",
        &[("name", "brightloop"), ("team", "carol")],
    );
    assert_eq!(location(&r), "/sites/brightloop");
    let html = page(&get(
        svc,
        &mut s,
        "carol",
        "http://app.netlify.com/sites/brightloop",
    ));
    assert!(html.contains("https://brightloop.netlify.app"));
    // Not deployed yet: the name answers, with nothing to serve.
    assert_eq!(
        get(svc, &mut s, "bob", "http://brightloop.netlify.app/").status,
        404
    );
    for (path, content) in [
        (
            "index.html",
            "<!DOCTYPE html><title>Brightloop</title><h1 id=hero>Cold brew</h1>\r\n",
        ),
        ("about.html", "<p>About us</p>"),
        ("css/site.css", "h1 { color: teal; }"),
    ] {
        let (r, _) = post(
            svc,
            &mut s,
            "carol",
            20,
            "http://app.netlify.com/sites/brightloop/files",
            &[("path", path), ("content", content)],
        );
        assert_eq!(location(&r), "/sites/brightloop");
    }
    let (r, effects) = post(
        svc,
        &mut s,
        "carol",
        30,
        "http://app.netlify.com/sites/brightloop/deploys",
        &[("message", "First launch")],
    );
    assert!(effects.is_empty(), "an upload deploy needs no fetch");
    assert_eq!(location(&r), "/sites/brightloop/deploys/dpl-1");
    page(&get(
        svc,
        &mut s,
        "carol",
        "http://app.netlify.com/sites/brightloop/deploys/dpl-1",
    ));
    assert_eq!(s["sites"]["brightloop"]["published"], "dpl-1");
    assert_eq!(
        s["sites"]["brightloop"]["deploys"]["dpl-1"]["author"],
        "carol"
    );

    let home = get(svc, &mut s, "bob", "https://brightloop.netlify.app/");
    assert_eq!(home.status, 200);
    assert_eq!(
        home.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert!(
        body(&home).ends_with("Cold brew</h1>\n"),
        "CRLF from a textarea is stored as LF"
    );
    assert_eq!(
        body(&get(
            svc,
            &mut s,
            "bob",
            "http://brightloop.netlify.app/about"
        )),
        "<p>About us</p>"
    );
    let css = get(
        svc,
        &mut s,
        "bob",
        "http://brightloop.netlify.app/css/site.css",
    );
    assert_eq!(css.header("content-type"), Some("text/css; charset=utf-8"));
    assert_eq!(
        get(svc, &mut s, "bob", "http://brightloop.netlify.app/nope").status,
        404
    );
    assert_eq!(
        get(svc, &mut s, "bob", "http://elsewhere.netlify.app/").status,
        404
    );

    // A second deploy replaces it; rolling back publishes the first again.
    post(
        svc,
        &mut s,
        "carol",
        40,
        "http://app.netlify.com/sites/brightloop/files",
        &[("path", "index.html"), ("content", "v2")],
    );
    post(
        svc,
        &mut s,
        "carol",
        41,
        "http://app.netlify.com/sites/brightloop/deploys",
        &[],
    );
    assert_eq!(
        body(&get(svc, &mut s, "bob", "http://brightloop.netlify.app/")),
        "v2"
    );
    let (r, _) = post(
        svc,
        &mut s,
        "alice",
        42,
        "http://app.netlify.com/sites/brightloop/deploys/dpl-1/publish",
        &[],
    );
    location(&r);
    assert!(body(&get(svc, &mut s, "bob", "http://brightloop.netlify.app/")).contains("Cold brew"));

    // The registrar: an unregistered name is offered, a registered one serves the site.
    assert_eq!(
        get(svc, &mut s, "bob", "http://brightloop.store/").status,
        404
    );
    assert!(body(&get(svc, &mut s, "bob", "http://brightloop.store/")).contains("is available"));
    let (r, _) = post(
        svc,
        &mut s,
        "alice",
        50,
        "http://app.netlify.com/domains",
        &[("domain", "Brightloop.store"), ("site", "brightloop")],
    );
    assert_eq!(location(&r), "/domains");
    page(&get(svc, &mut s, "alice", "http://app.netlify.com/domains"));
    assert_eq!(s["domains"]["brightloop.store"]["price_cents"], 1299);
    assert!(body(&get(svc, &mut s, "bob", "http://www.brightloop.store/")).contains("Cold brew"));
    assert_eq!(
        s["sites"]["brightloop"]["domains"],
        json!(["brightloop.store"])
    );
}

#[test]
fn hosting_refuses_what_a_host_would() {
    let svc = &HostingService;
    let mut s = hosting();
    post(
        svc,
        &mut s,
        "alice",
        1,
        "http://app.netlify.com/sites",
        &[("name", "brightloop")],
    );
    for (actor, url, fields) in [
        (
            "alice",
            "http://app.netlify.com/sites",
            vec![("name", "Bad Name")],
        ),
        (
            "alice",
            "http://app.netlify.com/sites",
            vec![("name", "brightloop")],
        ),
        (
            "bob",
            "http://app.netlify.com/sites/brightloop/files",
            vec![("path", "index.html"), ("content", "x")],
        ),
        (
            "alice",
            "http://app.netlify.com/sites/brightloop/files",
            vec![("path", "../etc/passwd"), ("content", "x")],
        ),
        (
            "alice",
            "http://app.netlify.com/sites/brightloop/deploys",
            vec![],
        ),
        (
            "alice",
            "http://app.netlify.com/domains",
            vec![("domain", "brightloop.com")],
        ),
        (
            "alice",
            "http://app.netlify.com/sites/brightloop/domains",
            vec![("domain", "unbought.store")],
        ),
    ] {
        let before = s.clone();
        let (r, effects) = post(svc, &mut s, actor, 2, url, &fields);
        assert_eq!(r.status, 400, "{url} {fields:?}");
        page(&r);
        assert!(effects.is_empty());
        assert_eq!(s, before, "a refused form changes nothing: {url}");
    }
    post(
        svc,
        &mut s,
        "alice",
        3,
        "http://app.netlify.com/domains",
        &[("domain", "brightloop.shop")],
    );
    let (r, _) = post(
        svc,
        &mut s,
        "bob",
        4,
        "http://app.netlify.com/domains",
        &[("domain", "brightloop.shop")],
    );
    assert_eq!(r.status, 400, "a name is registered once");
    // Only a team member sees the site's dashboard.
    assert_eq!(
        get(
            svc,
            &mut s,
            "bob",
            "http://app.netlify.com/sites/brightloop"
        )
        .status,
        404
    );
}

#[test]
fn a_site_linked_to_a_repository_builds_from_the_branch_the_repository_reports() {
    let svc = &HostingService;
    let mut s = hosting();
    post(
        svc,
        &mut s,
        "carol",
        1,
        "http://app.netlify.com/sites",
        &[("name", "launch")],
    );
    let (r, _) = post(
        svc,
        &mut s,
        "carol",
        2,
        "http://app.netlify.com/sites/launch/repo",
        &[
            ("repo", "http://github.com/northstar/website"),
            ("branch", "main"),
        ],
    );
    location(&r);
    let (r, effects) = post(
        svc,
        &mut s,
        "carol",
        3,
        "http://app.netlify.com/sites/launch/deploys",
        &[],
    );
    assert_eq!(location(&r), "/sites/launch/deploys/dpl-1");
    let [ServiceEffect::Http {
        request,
        reply_token,
    }] = effects.as_slice()
    else {
        panic!("expected one fetch, got {effects:?}");
    };
    assert_eq!(request.url, "http://github.com/api/git/repos/website");
    assert_eq!(
        s["sites"]["launch"]["deploys"]["dpl-1"]["state"],
        "building"
    );
    let building = get(
        svc,
        &mut s,
        "carol",
        "http://app.netlify.com/sites/launch/deploys/dpl-1",
    );
    assert_eq!(
        building.header("refresh"),
        Some("1; url=/sites/launch/deploys/dpl-1")
    );
    let answer = json!({
        "refs": {"refs/heads/main": "c2"},
        "objects": {"c2": {"files": {"index.html": "<h1>From git</h1>"}, "message": "Landing page\n\nbody"}}
    });
    svc.on_effect(
        &mut s,
        &ctx("carol", 9),
        reply_token,
        &ServiceEffectResult::Http {
            result: Ok(HttpResponse::json(200, &answer).unwrap()),
        },
    )
    .unwrap();
    let d = &s["sites"]["launch"]["deploys"]["dpl-1"];
    assert_eq!(d["state"], "ready");
    assert_eq!(d["commit"], "c2");
    assert_eq!(d["message"], "Landing page");
    assert_eq!(s["sites"]["launch"]["published"], "dpl-1");
    assert_eq!(
        body(&get(svc, &mut s, "bob", "http://launch.netlify.app/")),
        "<h1>From git</h1>"
    );

    // A repository that refuses leaves the deploy failed and the site as it was.
    let (_, effects) = post(
        svc,
        &mut s,
        "carol",
        10,
        "http://app.netlify.com/sites/launch/deploys",
        &[],
    );
    let [ServiceEffect::Http { reply_token, .. }] = effects.as_slice() else {
        panic!()
    };
    svc.on_effect(
        &mut s,
        &ctx("carol", 11),
        reply_token,
        &ServiceEffectResult::Http {
            result: Ok(
                HttpResponse::json(403, &json!({"error": "repository read denied"})).unwrap(),
            ),
        },
    )
    .unwrap();
    assert_eq!(s["sites"]["launch"]["deploys"]["dpl-2"]["state"], "failed");
    assert_eq!(
        s["sites"]["launch"]["deploys"]["dpl-2"]["error"],
        "the repository answered 403: repository read denied"
    );
    assert_eq!(s["sites"]["launch"]["published"], "dpl-1");
    page(&get(
        svc,
        &mut s,
        "carol",
        "http://app.netlify.com/sites/launch",
    ));
}

// ------------------------------------------------------------------- payments

fn payments() -> Value {
    PaymentsService
        .initialize(
            json!({"brand": "Stripe", "checkout": ["buy.stripe.com"]}),
            &ctx("alice", 0),
        )
        .unwrap()
}
const CARD: &[(&str, &str)] = &[
    ("email", "bob@example.com"),
    ("name", "Bob Martinez"),
    ("card", "4242 4242 4242 4242"),
    ("expiry", "12 / 29"),
    ("cvc", "123"),
];

/// Account, product and link; returns the link's code.
fn storefront(s: &mut Value) -> String {
    let svc = &PaymentsService;
    page(&get(svc, s, "alice", "http://dashboard.stripe.com/"));
    let (r, _) = post(
        svc,
        s,
        "alice",
        1,
        "http://dashboard.stripe.com/account",
        &[
            ("name", "Brightloop Coffee"),
            ("website", "https://brightloop.netlify.app/"),
            ("team", "carol"),
        ],
    );
    assert_eq!(location(&r), "/");
    let (r, _) = post(
        svc,
        s,
        "carol",
        2,
        "http://dashboard.stripe.com/products",
        &[
            ("name", "Cold Brew Kit"),
            ("description", "Everything for a litre a day"),
            ("price", "49"),
        ],
    );
    assert_eq!(location(&r), "/products/prod-1");
    page(&get(
        svc,
        s,
        "alice",
        "http://dashboard.stripe.com/products/prod-1",
    ));
    let (r, _) = post(
        svc,
        s,
        "alice",
        3,
        "http://dashboard.stripe.com/payment-links",
        &[("product", "prod-1")],
    );
    let code = location(&r)
        .trim_start_matches("/payment-links/")
        .to_owned();
    page(&get(
        svc,
        s,
        "alice",
        &format!("http://dashboard.stripe.com/payment-links/{code}"),
    ));
    code
}

#[test]
fn a_customer_pays_through_a_link_and_the_business_and_its_webhook_hear_of_it() {
    let svc = &PaymentsService;
    let mut s = payments();
    let code = storefront(&mut s);
    assert_eq!(code.len(), 14);
    let (r, _) = post(
        svc,
        &mut s,
        "alice",
        4,
        "http://dashboard.stripe.com/webhooks",
        &[("url", "http://ads.x.com/conversions/brightloop-coffee")],
    );
    assert_eq!(location(&r), "/webhooks");

    let checkout = page(&get(
        svc,
        &mut s,
        "bob",
        &format!(
            "https://buy.stripe.com/{code}?utm_source=x&utm_campaign=cmp-3&xclid=clk-1&other=1"
        ),
    ));
    assert!(checkout.contains("name=\"xclid\" value=\"clk-1\""));
    assert!(
        !checkout.contains("other"),
        "only tracking parameters ride along"
    );

    // A bad card changes nothing.
    let mut bad = CARD.to_vec();
    bad[2] = ("card", "4242 4242 4242 4241");
    let before = s.clone();
    let (r, effects) = post(
        svc,
        &mut s,
        "bob",
        5,
        &format!("https://buy.stripe.com/{code}"),
        &bad,
    );
    assert_eq!(r.status, 400);
    assert!(effects.is_empty());
    assert_eq!(s, before);
    bad[2] = ("card", "4000 0000 0000 0002");
    let (r, _) = post(
        svc,
        &mut s,
        "bob",
        5,
        &format!("https://buy.stripe.com/{code}"),
        &bad,
    );
    assert!(body(&r).contains("declined"));

    let mut good = CARD.to_vec();
    good.extend([
        ("quantity", "2"),
        ("utm_source", "x"),
        ("utm_campaign", "cmp-3"),
        ("xclid", "clk-1"),
    ]);
    let (r, effects) = post(
        svc,
        &mut s,
        "bob",
        6,
        &format!("https://buy.stripe.com/{code}"),
        &good,
    );
    assert_eq!(location(&r), "/receipts/pay-1");
    let p = &s["payments"]["pay-1"];
    assert_eq!(
        p["customer"], "bob",
        "the payer is who asked, not what the form says"
    );
    assert_eq!(p["amount_cents"], 9800);
    assert_eq!(p["fee_cents"], 314, "2.9% of $98.00 rounded, plus 30 cents");
    assert_eq!(p["net_cents"], 9486);
    assert_eq!(p["card_last4"], "4242");
    assert_eq!(
        p["metadata"],
        json!({"utm_source": "x", "utm_campaign": "cmp-3", "xclid": "clk-1"})
    );
    assert_eq!(s["accounts"]["brightloop-coffee"]["balance_cents"], 9486);
    assert_eq!(s["accounts"]["brightloop-coffee"]["gross_cents"], 9800);
    // The net waits as pending until two business days on, when a timer makes it available.
    assert_eq!(s["accounts"]["brightloop-coffee"]["pending_cents"], 9486);
    let [ServiceEffect::Http {
        request,
        reply_token,
    }, ServiceEffect::Schedule { token, .. }] = effects.as_slice()
    else {
        panic!("expected one webhook delivery and the availability timer, got {effects:?}");
    };
    assert!(token.starts_with("available:"), "{token}");
    assert_eq!(
        request.url,
        "http://ads.x.com/conversions/brightloop-coffee"
    );
    assert_eq!(request.method, "POST");
    let event: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(event["type"], "checkout.session.completed");
    assert_eq!(event["data"]["object"]["amount_total"], 9800);
    assert_eq!(event["data"]["object"]["metadata"]["xclid"], "clk-1");
    assert_eq!(s["deliveries"]["evt-1"]["status"], "pending");
    svc.on_effect(
        &mut s,
        &ctx("bob", 7),
        reply_token,
        &ServiceEffectResult::Http {
            result: Ok(HttpResponse::json(200, &json!({"received": true})).unwrap()),
        },
    )
    .unwrap();
    assert_eq!(s["deliveries"]["evt-1"]["status"], "delivered");
    assert_eq!(s["deliveries"]["evt-1"]["code"], 200);

    let receipt = page(&get(
        svc,
        &mut s,
        "bob",
        "https://buy.stripe.com/receipts/pay-1",
    ));
    assert!(receipt.contains("$98.00") && receipt.contains("Back to Brightloop Coffee"));
    assert_eq!(
        get(
            svc,
            &mut s,
            "carol",
            "https://buy.stripe.com/receipts/pay-1"
        )
        .status,
        404,
        "a receipt is the payer's"
    );
    for path in [
        "/",
        "/payments",
        "/payments/pay-1",
        "/products",
        "/payment-links",
        "/webhooks",
    ] {
        let html = page(&get(
            svc,
            &mut s,
            "carol",
            &format!("http://dashboard.stripe.com{path}"),
        ));
        if path == "/" {
            assert!(html.contains("$94.86"), "the balance is net of fees");
        }
    }
    // Somebody outside the team gets onboarding, not the business's numbers.
    assert!(page(&get(
        svc,
        &mut s,
        "bob",
        "http://dashboard.stripe.com/payments"
    ))
    .contains("Activate payments"));
}

// ------------------------------------------------------------------- ads

fn ads() -> Value {
    AdsService
        .initialize(
            json!({
                "brand": "X Ads", "network": "x", "click_param": "xclid", "label": "Promoted",
                "reserve_cents": 25,
                "audience": {
                    "bob": {"interests": ["coffee", "cycling"], "region": "US"},
                    "carol": {"interests": ["coffee"], "region": "CA"},
                    "erin": {"interests": ["gardening"], "region": "US"}
                },
                "placements": {
                    "x-home": {"site": "x.com", "name": "Home timeline"},
                    "x-search": {"site": "x.com", "name": "Search results", "kind": "search"}
                },
                "advertisers": {"lumen": {"id": "lumen", "name": "Lumen Works", "owner": "lumen", "team": ["lumen"]}},
                "campaigns": {"cmp-1": {"number": 1, "advertiser": "lumen", "name": "Monitors", "headline": "A sharper desk",
                    "url": "https://lumen.example/", "interests": ["coffee", "technology"],
                    "daily_budget_cents": 5000, "bid_cents": 60}}
            }),
            &ctx("alice", 0),
        )
        .unwrap()
}
fn launch(s: &mut Value, fields: &[(&str, &str)]) -> String {
    let svc = &AdsService;
    page(&get(svc, s, "alice", "http://ads.x.com/"));
    let (r, _) = post(
        svc,
        s,
        "alice",
        1,
        "http://ads.x.com/account",
        &[
            ("name", "Brightloop Coffee"),
            ("website", "https://brightloop.netlify.app/"),
        ],
    );
    assert_eq!(location(&r), "/");
    page(&get(svc, s, "alice", "http://ads.x.com/campaigns/new"));
    let (r, _) = post(svc, s, "alice", 2, "http://ads.x.com/campaigns", fields);
    location(&r).trim_start_matches("/campaigns/").to_owned()
}
fn tag(s: &mut Value, actor: &str, tick: u64, url: &str) -> String {
    let r = AdsService
        .handle(s, &ctx(actor, tick), &HttpRequest::get(url))
        .unwrap();
    assert_eq!(
        r.header("content-type"),
        Some("text/javascript; charset=utf-8")
    );
    body(&r)
}

#[test]
fn the_auction_serves_the_highest_eligible_bid_and_charges_the_second_price_on_click() {
    let svc = &AdsService;
    let mut s = ads();
    let id = launch(
        &mut s,
        &[
            ("name", "Cold brew launch"),
            ("headline", "Cold brew, delivered"),
            ("text", "Kits from $49."),
            ("url", "https://brightloop.netlify.app/?ref=ad"),
            ("interests", "Coffee"),
            ("regions", "us, ca"),
            ("budget", "2.00"),
            ("bid", "0.90"),
        ],
    );
    assert_eq!(id, "cmp-2");
    page(&get(
        svc,
        &mut s,
        "alice",
        "http://ads.x.com/campaigns/cmp-2",
    ));

    // Bob is in the audience: Brightloop outbids Lumen and pays Lumen's bid plus a cent.
    let js = tag(&mut s, "bob", 100, "http://ads.x.com/tag.js?slot=x-home");
    assert!(js.contains("document.getElementById(\"ad-x-home\")"));
    assert!(js.contains("http://ads.x.com/click/imp-1") && js.contains("Cold brew, delivered"));
    assert!(js.contains("Promoted · Brightloop Coffee"));
    assert_eq!(s["impressions"]["imp-1"]["campaign"], "cmp-2");
    assert_eq!(s["impressions"]["imp-1"]["price_cents"], 61);
    // Erin likes gardening: neither campaign may show to her. Nothing is recorded.
    let before = s.clone();
    assert!(tag(&mut s, "erin", 101, "http://ads.x.com/tag.js?slot=x-home").starts_with("/*"));
    assert_eq!(s, before);
    // A search placement needs a keyword, and neither campaign has one.
    assert!(tag(
        &mut s,
        "bob",
        102,
        "http://ads.x.com/tag.js?slot=x-search&q=cold+brew"
    )
    .starts_with("/*"));

    let r = get(svc, &mut s, "bob", "http://ads.x.com/click/imp-1");
    assert_eq!(r.status, 302);
    assert_eq!(
        r.header("location"),
        Some("https://brightloop.netlify.app/?ref=ad&utm_source=x&utm_medium=cpc&utm_campaign=cmp-2&xclid=clk-1")
    );
    assert_eq!(s["clicks"]["clk-1"]["cost_cents"], 61);
    assert_eq!(s["clicks"]["clk-1"]["actor"], "bob");
    assert_eq!(s["campaigns"]["cmp-2"]["spend_cents"], 61);
    // The same ad view clicked twice is charged once.
    get(svc, &mut s, "bob", "http://ads.x.com/click/imp-1");
    assert_eq!(s["campaigns"]["cmp-2"]["clicks"], 1);

    // Carol in Canada clicks too. Affording a click means affording the full bid: with
    // $1.22 of $2.00 spent, a $0.90 click no longer fits, so Lumen wins the next view and,
    // alone in the auction, pays the reserve.
    tag(&mut s, "carol", 200, "http://ads.x.com/tag.js?slot=x-home");
    get(svc, &mut s, "carol", "http://ads.x.com/click/imp-2");
    assert_eq!(s["campaigns"]["cmp-2"]["spend_cents"], 122);
    tag(&mut s, "carol", 203, "http://ads.x.com/tag.js?slot=x-home");
    assert_eq!(s["impressions"]["imp-3"]["campaign"], "cmp-1");
    assert_eq!(s["impressions"]["imp-3"]["price_cents"], 25);
    // The next world day the budget is fresh.
    tag(
        &mut s,
        "carol",
        cw_service_business::ads::DAY_US + 5,
        "http://ads.x.com/tag.js?slot=x-home",
    );
    assert_eq!(s["impressions"]["imp-4"]["campaign"], "cmp-2");

    // Pausing stops it at once.
    let (r, _) = post(
        svc,
        &mut s,
        "alice",
        300,
        "http://ads.x.com/campaigns/cmp-2/status",
        &[("status", "paused")],
    );
    location(&r);
    tag(
        &mut s,
        "bob",
        cw_service_business::ads::DAY_US + 6,
        "http://ads.x.com/tag.js?slot=x-home",
    );
    assert_eq!(s["impressions"]["imp-5"]["campaign"], "cmp-1");
    for path in ["/", "/reports", "/conversions", "/campaigns/cmp-2"] {
        page(&get(
            svc,
            &mut s,
            "alice",
            &format!("http://ads.x.com{path}"),
        ));
    }
}

#[test]
fn keywords_place_an_ad_in_search_and_sales_attribute_to_their_click() {
    let svc = &AdsService;
    let mut s = ads();
    launch(
        &mut s,
        &[
            ("name", "Search"),
            ("headline", "Cold brew kits"),
            ("url", "https://brightloop.store/"),
            ("keywords", "cold brew, iced coffee"),
            ("placements", "x-search"),
            ("budget", "10"),
            ("bid", "0.50"),
        ],
    );
    assert!(
        tag(&mut s, "erin", 1, "http://ads.x.com/tag.js?slot=x-home").starts_with("/*"),
        "search only"
    );
    assert!(tag(
        &mut s,
        "erin",
        2,
        "http://ads.x.com/tag.js?slot=x-search&q=best+Cold+Brew+recipe"
    )
    .contains("Cold brew kits"));
    assert_eq!(s["impressions"]["imp-1"]["query"], "best Cold Brew recipe");
    get(svc, &mut s, "erin", "http://ads.x.com/click/imp-1");
    assert_eq!(
        s["clicks"]["clk-1"]["cost_cents"], 25,
        "alone in the auction, it pays the reserve"
    );

    let event = |order: &str, cents: u64, metadata: Value| {
        let mut r = HttpRequest::get("http://ads.x.com/conversions/brightloop-coffee");
        r.method = "POST".into();
        r.headers
            .insert("content-type".into(), "application/json".into());
        r.body = serde_json::to_vec(&json!({"type": "checkout.session.completed",
            "data": {"object": {"id": order, "amount_total": cents, "metadata": metadata}}}))
        .unwrap();
        r
    };
    // Named by its click id.
    let r = svc
        .handle(
            &mut s,
            &ctx("erin", 2_000),
            &event("pay-1", 4900, json!({"xclid": "clk-1"})),
        )
        .unwrap();
    assert_eq!(body(&r), "{\"conversion\":\"cnv-1\",\"received\":true}");
    // Sent twice, counted once.
    svc.handle(
        &mut s,
        &ctx("erin", 2_001),
        &event("pay-1", 4900, json!({"xclid": "clk-1"})),
    )
    .unwrap();
    // No click id, but erin clicked within the window: last click.
    svc.handle(
        &mut s,
        &ctx("erin", 2_002),
        &event("pay-2", 9800, json!({})),
    )
    .unwrap();
    // Somebody who never clicked buys too: not the ad's sale.
    let r = svc
        .handle(&mut s, &ctx("bob", 2_003), &event("pay-3", 4900, json!({})))
        .unwrap();
    assert_eq!(body(&r), "{\"conversion\":null,\"received\":true}");
    assert_eq!(s["conversions"]["cnv-1"]["method"], "click_id");
    assert_eq!(s["conversions"]["cnv-2"]["method"], "last_click");
    assert_eq!(s["conversions"]["cnv-2"]["click"], "clk-1");
    assert_eq!(s["campaigns"]["cmp-2"]["conversions"], 2);
    assert_eq!(s["campaigns"]["cmp-2"]["revenue_cents"], 14_700);
    // Outside the window nothing is attributed by last click.
    svc.handle(
        &mut s,
        &ctx("erin", 8 * cw_service_business::ads::DAY_US),
        &event("pay-4", 100, json!({})),
    )
    .unwrap();
    assert!(s["conversions"].get("cnv-3").is_none());
    let report = page(&get(svc, &mut s, "alice", "http://ads.x.com/reports"));
    assert!(
        report.contains("$147.00") && report.contains("588.00×"),
        "{report}"
    );
}

#[test]
fn a_campaign_form_is_checked_before_anything_is_spent() {
    let svc = &AdsService;
    let mut s = ads();
    launch(
        &mut s,
        &[
            ("name", "ok"),
            ("headline", "h"),
            ("url", "https://a.example/"),
            ("budget", "1"),
            ("bid", "0.25"),
        ],
    );
    for fields in [
        vec![
            ("name", "x"),
            ("headline", "h"),
            ("url", "not a url"),
            ("budget", "1"),
            ("bid", "0.5"),
        ],
        vec![
            ("name", "x"),
            ("headline", "h"),
            ("url", "https://a.example/"),
            ("budget", "1"),
            ("bid", "0.10"),
        ],
        vec![
            ("name", "x"),
            ("headline", "h"),
            ("url", "https://a.example/"),
            ("budget", "0.30"),
            ("bid", "0.50"),
        ],
        vec![
            ("name", "x"),
            ("headline", "h"),
            ("url", "https://a.example/"),
            ("budget", "ten"),
            ("bid", "0.50"),
        ],
        vec![
            ("name", "x"),
            ("headline", "h"),
            ("url", "https://a.example/"),
            ("budget", "5"),
            ("bid", "0.50"),
            ("placements", "nowhere"),
        ],
    ] {
        let before = s.clone();
        let (r, _) = post(
            svc,
            &mut s,
            "alice",
            3,
            "http://ads.x.com/campaigns",
            &fields,
        );
        assert_eq!(r.status, 400, "{fields:?}");
        assert_eq!(s, before);
    }
    // Only the account's team may touch its campaigns.
    let (r, _) = post(
        svc,
        &mut s,
        "bob",
        3,
        "http://ads.x.com/campaigns/cmp-2/status",
        &[("status", "paused")],
    );
    assert_eq!(r.status, 400);
    assert_eq!(
        get(svc, &mut s, "bob", "http://ads.x.com/click/imp-99").status,
        404
    );
}

/// The dashboard's balance and disputes pages answer on every host the processor serves,
/// for someone with no account too (they are asked to activate), so no painted link is dead.
#[test]
fn the_new_dashboard_pages_answer_on_every_host_for_anyone() {
    let mut s = PaymentsService.initialize(payments(), &ctx("", 0)).unwrap();
    for host in [
        "dashboard.stripe.com",
        "buy.stripe.com",
        "checkout.stripe.com",
    ] {
        for path in ["/balance", "/disputes", "/settings/payouts"] {
            for who in ["alice", "stranger"] {
                let r = get(
                    &PaymentsService,
                    &mut s,
                    who,
                    &format!("https://{host}{path}"),
                );
                assert_eq!(r.status, 200, "{who} {host}{path}: {}", body(&r));
            }
        }
    }
}
