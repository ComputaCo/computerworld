//! A card in a device wallet, with the card network played by hand: the cardholder asks
//! from the Cards page, the bank asks the network for a token and lists the wallet once
//! the network answers; a payment by that token is approved without a security code, and
//! refused once the card is out of the wallet.
use cw_finance_rails::AuthRequest;
use cw_protocol::{HttpRequest, HttpResponse, ServiceDefinition};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_bank::BankService;
use cw_service_common::html;
use cw_web::dom::Document;
use serde_json::{json, Value};

const PAN: &str = "4147200000003311";

fn ctx(actor: &str, source: &str, tick: u64) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: source.into(),
        tick,
        seed: 1,
        instance: "nw".into(),
    }
}
fn world() -> Vec<ServiceDefinition> {
    serde_json::from_value(json!([
        {"id": "net", "kind": "cardnet", "node": "net", "domains": ["net.example"]}
    ]))
    .unwrap()
}
fn seed() -> Value {
    json!({"brand": "Northwind", "bin": "414720",
        "accounts": {
            "biz": {"id": "biz", "owner": "omar", "kind": "checking", "name": "Operating", "balance_cents": 1_000_000},
            "cc": {"id": "cc", "owner": "casey", "kind": "credit", "name": "Rewards Card", "balance_cents": 0, "limit_cents": 100_000, "users": ["robin"]},
            "old": {"id": "old", "owner": "casey", "kind": "credit", "name": "Old Card", "balance_cents": 0, "limit_cents": 100_000}},
        "cards": {
            "card-1": {"id": "card-1", "pan": "4147 2000 0000 3311", "account": "cc", "holder": "CASEY", "expiry": "09/29", "cvc": "321"},
            "card-2": {"id": "card-2", "pan": "4147 2000 0000 4459", "account": "old", "holder": "CASEY", "expiry": "01/27", "cvc": "654", "status": "frozen"}}})
}
fn bank() -> Value {
    BankService
        .initialize_in(seed(), &ctx("", "", 0), &world())
        .unwrap()
}
fn send(
    state: &mut Value,
    c: &ServiceContext,
    path: &str,
    wallet: &str,
    form: bool,
) -> (HttpResponse, Vec<ServiceEffect>) {
    let mut r = HttpRequest::get(format!("http://nw.example{path}"));
    r.method = "POST".into();
    if form {
        r.headers.insert(
            "content-type".into(),
            "application/x-www-form-urlencoded".into(),
        );
        r.body = format!("wallet={wallet}").into_bytes();
    } else {
        r.headers
            .insert("content-type".into(), "application/json".into());
        r.body = serde_json::to_vec(&json!({"wallet": wallet})).unwrap();
    }
    let t = BankService.handle_with_effects(state, c, &r).unwrap();
    (t.response, t.effects)
}
fn error(r: &HttpResponse) -> String {
    serde_json::from_slice::<Value>(&r.body).unwrap()["error"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}
fn page(state: &mut Value, actor: &str, path: &str) -> (Document, String) {
    let r = BankService
        .handle(
            state,
            &ctx(actor, "laptop", 1),
            &HttpRequest::get(format!("http://nw.example{path}")),
        )
        .unwrap();
    assert_eq!(r.status, 200, "{path}");
    parsed(&r)
}
fn parsed(r: &HttpResponse) -> (Document, String) {
    let body = String::from_utf8(r.body.clone()).unwrap();
    html::validate_strict(&body).unwrap_or_else(|e| panic!("strict validation: {e:?}"));
    (cw_web::html::parse(&body), body)
}
fn text(doc: &Document, id: &str) -> String {
    let node = *doc
        .by_id(id)
        .first()
        .unwrap_or_else(|| panic!("no element #{id}"));
    doc.text_content(node)
}
fn has(doc: &Document, id: &str) -> bool {
    !doc.by_id(id).is_empty()
}
fn answer(state: &mut Value, token: &str, status: u16, body: Value) {
    let effects = BankService
        .on_effect(
            state,
            &ctx("", "net", 3),
            token,
            &ServiceEffectResult::Http {
                result: Ok(HttpResponse::json(status, &body).unwrap()),
            },
        )
        .unwrap();
    assert!(effects.is_empty(), "{effects:?}");
}
fn authorize(state: &mut Value, source: &str, r: &AuthRequest) -> (u16, Value) {
    let mut q = HttpRequest::get("http://nw.example/network/authorize");
    q.method = "POST".into();
    q.body = serde_json::to_vec(r).unwrap();
    let t = BankService
        .handle_with_effects(state, &ctx("x", source, 5), &q)
        .unwrap();
    (
        t.response.status,
        serde_json::from_slice(&t.response.body).unwrap(),
    )
}

#[test]
fn the_cards_page_lists_each_card_and_its_wallets_and_never_the_number() {
    let mut s = bank();
    let before = s.clone();
    let (doc, body) = page(&mut s, "casey", "/cards");
    assert_eq!(s, before, "reading the page changes nothing");
    assert_eq!(text(&doc, "lead"), "Cards");
    assert_eq!(text(&doc, "card-card-1-name"), "Rewards Card");
    assert_eq!(text(&doc, "card-card-1-number"), "Card ending 3311");
    assert_eq!(text(&doc, "card-card-1-expiry"), "Expires 09/29");
    assert_eq!(text(&doc, "card-card-1-status"), "Status: active");
    assert_eq!(text(&doc, "card-card-1-wallets"), "In no wallet");
    assert_eq!(
        text(&doc, "add-apple-card-1-go"),
        "Add card ending 3311 to Apple Pay"
    );
    assert_eq!(
        text(&doc, "add-google-card-1-go"),
        "Add card ending 3311 to Google Pay"
    );
    let form = doc.by_id("add-apple-card-1")[0];
    assert_eq!(doc.tag(form), Some("form"));
    assert_eq!(doc.attr(form, "action"), Some("/api/cards/card-1/wallets"));
    // A frozen card is listed, and is not offered to a wallet.
    assert_eq!(text(&doc, "card-card-2-status"), "Status: frozen");
    assert!(!has(&doc, "add-apple-card-2"));
    for secret in [PAN, "4147 2000 0000 3311", "414720000000", "4147 2000"] {
        assert!(!body.contains(secret), "the page prints {secret}");
    }
    // An authorized user of the account sees the card; somebody else sees none.
    let (doc, _) = page(&mut s, "robin", "/cards");
    assert!(has(&doc, "add-apple-card-1"));
    assert!(!has(&doc, "card-card-2-name"));
    let (doc, _) = page(&mut s, "omar", "/cards");
    assert_eq!(
        text(&doc, "cards-none"),
        "No cards are issued in your name."
    );
    // The transfer desk links the page for a cardholder, in both skins.
    for skin in ["northwind", "paypal"] {
        let mut seed = seed();
        seed["skin"] = json!(skin);
        let mut s = BankService
            .initialize_in(seed, &ctx("", "", 0), &world())
            .unwrap();
        let (doc, body) = page(&mut s, "casey", "/transfers");
        assert_eq!(doc.attr(doc.by_id("cards-link")[0], "href"), Some("/cards"));
        assert!(body.contains(&format!("skin-{skin}")));
        let (doc, body) = page(&mut s, "casey", "/cards");
        assert!(has(&doc, "add-google-card-1") && body.contains(&format!("skin-{skin}")));
        let (doc, _) = page(&mut s, "omar", "/transfers");
        assert!(!has(&doc, "cards-link"));
    }
}

#[test]
fn a_cardholder_adds_a_card_to_a_wallet_through_the_network_and_removes_it() {
    let mut s = bank();
    let casey = ctx("casey", "casey-phone", 2);
    // Every refusal leaves the state alone and sends nothing.
    let before = s.clone();
    let refusals = [
        (
            "casey",
            "/api/cards/card-9/wallets",
            "apple",
            403,
            "card unavailable",
        ),
        (
            "omar",
            "/api/cards/card-1/wallets",
            "apple",
            403,
            "card unavailable",
        ),
        (
            "casey",
            "/api/cards/card-1/wallets",
            "samsung",
            400,
            "choose a wallet: apple or google",
        ),
        (
            "casey",
            "/api/cards/card-1/wallets",
            "",
            400,
            "choose a wallet: apple or google",
        ),
        (
            "casey",
            "/api/cards/card-2/wallets",
            "apple",
            400,
            "a frozen card cannot be added to Apple Pay",
        ),
        (
            "casey",
            "/api/cards/card-1/wallets/remove",
            "apple",
            400,
            "this card is not in Apple Pay",
        ),
        (
            "omar",
            "/api/cards/card-1/wallets/remove",
            "apple",
            403,
            "card unavailable",
        ),
    ];
    for (actor, path, wallet, status, why) in refusals {
        let (r, effects) = send(&mut s, &ctx(actor, "laptop", 2), path, wallet, false);
        assert_eq!((r.status, error(&r).as_str()), (status, why), "{path}");
        assert!(effects.is_empty(), "{path}");
    }
    assert_eq!(s, before);
    // A bank on no card network has no one to ask for a token.
    let mut alone = BankService.initialize(seed(), &ctx("", "", 0)).unwrap();
    let (r, effects) = send(
        &mut alone,
        &casey,
        "/api/cards/card-1/wallets",
        "apple",
        false,
    );
    assert_eq!(r.status, 400);
    assert!(error(&r).contains("not on a card network"), "{}", error(&r));
    assert!(effects.is_empty());
    let (doc, _) = page(&mut alone, "casey", "/cards");
    assert!(!has(&doc, "add-apple-card-1"));

    // The form asks the network for a token; the card is in the wallet once it answers.
    let (r, effects) = send(&mut s, &casey, "/api/cards/card-1/wallets", "apple", true);
    assert_eq!(r.status, 200);
    let (doc, _) = parsed(&r);
    assert!(text(&doc, "cards-note").starts_with("Card ending 3311 is being added to Apple Pay."));
    let [ServiceEffect::Http {
        request,
        reply_token,
    }] = effects.as_slice()
    else {
        panic!("{effects:?}")
    };
    assert_eq!(request.method, "POST");
    assert_eq!(request.url, "http://net.example/tokens");
    assert_eq!(
        serde_json::from_slice::<Value>(&request.body).unwrap(),
        json!({"pan": PAN, "expiry": "09/29", "wallet": "apple", "holder": "casey", "card": "card-1"})
    );
    assert_eq!(reply_token, "token:card-1:apple");
    assert!(s["cards"]["card-1"].get("wallets").is_none());
    answer(
        &mut s,
        reply_token,
        200,
        json!({"token": "tok-1", "last4": "3311"}),
    );
    assert_eq!(s["cards"]["card-1"]["wallets"], json!({"apple": "tok-1"}));
    // A network that refuses leaves the card out of the wallet.
    let (r, effects) = send(&mut s, &casey, "/api/cards/card-1/wallets", "google", false);
    assert_eq!(
        serde_json::from_slice::<Value>(&r.body).unwrap(),
        json!({"card": "card-1", "wallet": "google", "status": "requested"})
    );
    let [ServiceEffect::Http { reply_token, .. }] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    answer(&mut s, reply_token, 400, json!({"error": "no"}));
    assert_eq!(s["cards"]["card-1"]["wallets"], json!({"apple": "tok-1"}));
    let (r, effects) = send(&mut s, &casey, "/api/cards/card-1/wallets", "apple", false);
    assert_eq!(r.status, 409, "{}", error(&r));
    assert!(effects.is_empty());

    let (doc, _) = page(&mut s, "casey", "/cards");
    assert_eq!(text(&doc, "card-card-1-wallets"), "In Apple Pay");
    assert_eq!(
        text(&doc, "remove-apple-card-1-go"),
        "Remove card ending 3311 from Apple Pay"
    );
    assert!(!has(&doc, "add-apple-card-1") && has(&doc, "add-google-card-1"));

    // The issuer takes the token in place of the security code, for that wallet only.
    let tokenized = AuthRequest {
        network_ref: "nw1".into(),
        pan: PAN.into(),
        expiry: "09/29".into(),
        amount_cents: 12_000,
        merchant: "Alibaba.com".into(),
        wallet: "apple".into(),
        ..Default::default()
    };
    assert_eq!(authorize(&mut s, "casey-phone", &tokenized).0, 403);
    let (_, a) = authorize(&mut s, "net", &tokenized);
    assert_eq!(
        (a["approved"].clone(), a["code"].clone()),
        (json!(true), json!("00"))
    );
    assert_eq!(s["accounts"]["cc"]["available_cents"], 88_000);
    let other = AuthRequest {
        network_ref: "nw2".into(),
        wallet: "google".into(),
        ..tokenized.clone()
    };
    assert_eq!(authorize(&mut s, "net", &other).1["code"], "62");
    let typed = AuthRequest {
        network_ref: "nw3".into(),
        wallet: String::new(),
        ..tokenized.clone()
    };
    assert_eq!(authorize(&mut s, "net", &typed).1["code"], "N7");
    let expired = AuthRequest {
        network_ref: "nw4".into(),
        expiry: "01/27".into(),
        ..tokenized.clone()
    };
    assert_eq!(authorize(&mut s, "net", &expired).1["code"], "54");
    let over = AuthRequest {
        network_ref: "nw5".into(),
        amount_cents: 90_000,
        ..tokenized.clone()
    };
    assert_eq!(authorize(&mut s, "net", &over).1["code"], "51");

    // Removing tells the network, and the token pays nothing afterwards.
    let (r, effects) = send(
        &mut s,
        &casey,
        "/api/cards/card-1/wallets/remove",
        "apple",
        true,
    );
    let (doc, _) = parsed(&r);
    assert_eq!(
        text(&doc, "cards-note"),
        "Card ending 3311 was removed from Apple Pay."
    );
    assert_eq!(text(&doc, "card-card-1-wallets"), "In no wallet");
    let [ServiceEffect::Http { request, .. }] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    assert_eq!(request.url, "http://net.example/tokens/tok-1/remove");
    assert!(s["cards"]["card-1"].get("wallets").is_none());
    let again = AuthRequest {
        network_ref: "nw6".into(),
        ..tokenized
    };
    assert_eq!(authorize(&mut s, "net", &again).1["code"], "62");
}
