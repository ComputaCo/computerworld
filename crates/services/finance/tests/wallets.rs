//! Device wallets on the card network, with the issuer and the acquirer played by hand: an
//! issuer mints a token for its cardholder's card, an acquirer registers what its buyer is
//! about to pay, the buyer confirms on the payment sheet, and the network authorizes the
//! card behind the token as it would a typed one.
use cw_finance_rails::AuthRequest;
use cw_protocol::{HttpRequest, HttpResponse, ServiceDefinition};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_common::html;
use cw_service_finance::CardnetService;
use cw_web::dom::Document;
use serde_json::{json, Value};

const PAN: &str = "4147200000003311";

fn ctx(actor: &str, source: &str, tick: u64) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: source.into(),
        tick,
        seed: 1,
        instance: "net".into(),
    }
}
fn def(id: &str, kind: &str, domain: &str, state: Value) -> ServiceDefinition {
    serde_json::from_value(
        json!({"id": id, "kind": kind, "node": id, "domains": [domain], "initial_state": state}),
    )
    .unwrap()
}
/// Two issuers (`nw`, `pc`), one acquirer (`pay`), and the network.
fn network() -> Value {
    let world = vec![
        def(
            "nw",
            "bank",
            "nw.example",
            json!({"brand": "Northwind", "bin": "414720"}),
        ),
        def(
            "pc",
            "bank",
            "pc.example",
            json!({"brand": "Pinecrest", "bin": "451907"}),
        ),
        def("pay", "payments", "pay.example", json!({"brand": "Pay"})),
        def("net", "cardnet", "net.example", json!({})),
    ];
    CardnetService
        .initialize_in(json!({}), &ctx("", "", 0), &world)
        .unwrap()
}
fn post(
    state: &mut Value,
    c: &ServiceContext,
    path: &str,
    body: Value,
) -> (HttpResponse, Vec<ServiceEffect>) {
    let mut r = HttpRequest::get(format!("http://net.example{path}"));
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(&body).unwrap();
    let t = CardnetService.handle_with_effects(state, c, &r).unwrap();
    (t.response, t.effects)
}
/// The sheet's form, as a browser sends it.
fn press(
    state: &mut Value,
    actor: &str,
    fields: &[(&str, &str)],
    tick: u64,
) -> (HttpResponse, Vec<ServiceEffect>) {
    let mut r = HttpRequest::get("http://net.example/wallet/pay");
    r.method = "POST".into();
    r.headers.insert(
        "content-type".into(),
        "application/x-www-form-urlencoded".into(),
    );
    r.body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish()
        .into_bytes();
    let t = CardnetService
        .handle_with_effects(state, &ctx(actor, "phone", tick), &r)
        .unwrap();
    (t.response, t.effects)
}
fn json_of(r: &HttpResponse) -> Value {
    serde_json::from_slice(&r.body).unwrap_or(Value::Null)
}
fn parsed(r: &HttpResponse) -> (Document, String) {
    let body = String::from_utf8(r.body.clone()).unwrap();
    html::validate_strict(&body).unwrap_or_else(|e| panic!("strict validation: {e:?}"));
    (cw_web::html::parse(&body), body)
}
fn sheet(state: &mut Value, actor: &str, query: &str) -> (Document, String) {
    let before = state.clone();
    let r = CardnetService
        .handle(
            state,
            &ctx(actor, "phone", 4),
            &HttpRequest::get(format!("http://net.example/wallet/pay?{query}")),
        )
        .unwrap();
    assert_eq!(r.status, 200, "{query}");
    assert_eq!(*state, before, "reading the sheet changes nothing");
    parsed(&r)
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
fn card(wallet: &str, holder: &str) -> Value {
    json!({"pan": PAN, "expiry": "09/29", "wallet": wallet, "holder": holder, "card": "card-1"})
}
fn intent(acquirer_ref: &str, wallet: &str, amount: i64) -> Value {
    json!({"acquirer_ref": acquirer_ref, "wallet": wallet, "amount_cents": amount, "merchant": "Alibaba.com"})
}
/// Casey's card in Apple Pay (`tok-1`) and Google Pay (`tok-2`), and an open Apple Pay
/// intent `pay.example|ord-7` for $120.00.
fn ready() -> Value {
    let mut s = network();
    let nw = ctx("", "nw", 1);
    assert_eq!(
        json_of(&post(&mut s, &nw, "/tokens", card("apple", "casey")).0),
        json!({"token": "tok-1", "last4": "3311"})
    );
    assert_eq!(
        json_of(&post(&mut s, &nw, "/tokens", card("google", "casey")).0)["token"],
        "tok-2"
    );
    let (r, effects) = post(
        &mut s,
        &ctx("", "pay", 2),
        "/wallet/intents",
        intent("ord-7", "apple", 12_000),
    );
    assert_eq!(json_of(&r), json!({"intent": "pay.example|ord-7"}));
    assert!(effects.is_empty());
    s
}
const ORD7: &str = "acquirer=pay.example&ref=ord-7";

#[test]
fn only_an_issuer_mints_tokens_and_only_an_acquirer_registers_intents() {
    let mut s = network();
    let before = s.clone();
    // An acquirer, a person's computer and nobody at all cannot mint a token.
    for source in ["pay", "casey-phone", ""] {
        let (r, effects) = post(
            &mut s,
            &ctx("casey", source, 1),
            "/tokens",
            card("apple", "casey"),
        );
        assert_eq!(r.status, 403, "{source}");
        assert!(effects.is_empty());
    }
    // An issuer, a person's computer and nobody at all cannot register an intent.
    for source in ["nw", "casey-phone", ""] {
        let (r, _) = post(
            &mut s,
            &ctx("casey", source, 1),
            "/wallet/intents",
            intent("ord-1", "apple", 500),
        );
        assert_eq!(r.status, 403, "{source}");
    }
    // What an issuer may not mint: another issuer's card, an unknown wallet, nobody's card.
    let nw = ctx("", "nw", 1);
    for body in [
        json!({"pan": "4519070000000009", "expiry": "09/29", "wallet": "apple", "holder": "casey", "card": "c"}),
        json!({"pan": "4147200000003312", "expiry": "09/29", "wallet": "apple", "holder": "casey", "card": "c"}),
        card("samsung", "casey"),
        card("apple", ""),
    ] {
        assert_eq!(
            post(&mut s, &nw, "/tokens", body.clone()).0.status,
            400,
            "{body}"
        );
    }
    for body in [
        intent("", "apple", 500),
        intent("ord-1", "samsung", 500),
        intent("ord-1", "apple", 0),
    ] {
        let r = post(&mut s, &ctx("", "pay", 1), "/wallet/intents", body.clone()).0;
        assert_eq!(r.status, 400, "{body}");
    }
    assert_eq!(s, before, "a refusal keeps nothing");

    let (r, _) = post(&mut s, &nw, "/tokens", card("apple", "casey"));
    assert_eq!(json_of(&r), json!({"token": "tok-1", "last4": "3311"}));
    assert_eq!(
        s["tokens"]["tok-1"],
        json!({"id": "tok-1", "wallet": "apple", "holder": "casey", "bin": "414720", "pan": PAN,
               "expiry": "09/29", "last4": "3311", "card": "card-1", "status": "active"})
    );
    // Asking again for the same card and wallet answers the same token.
    assert_eq!(
        json_of(&post(&mut s, &nw, "/tokens", card("apple", "casey")).0)["token"],
        "tok-1"
    );
    assert_eq!(
        json_of(&post(&mut s, &nw, "/tokens", card("google", "casey")).0)["token"],
        "tok-2"
    );
    // Only the issuer that minted a token removes it.
    for source in ["pc", "pay", "casey-phone"] {
        let r = post(
            &mut s,
            &ctx("", source, 2),
            "/tokens/tok-1/remove",
            json!({}),
        )
        .0;
        assert!(r.status == 400 || r.status == 403, "{source}: {}", r.status);
        assert_eq!(s["tokens"]["tok-1"]["status"], "active", "{source}");
    }
    assert_eq!(
        post(&mut s, &nw, "/tokens/tok-1/remove", json!({}))
            .0
            .status,
        200
    );
    assert_eq!(s["tokens"]["tok-1"]["status"], "removed");
    // A removed token is not handed out again: the card gets a new one.
    assert_eq!(
        json_of(&post(&mut s, &nw, "/tokens", card("apple", "casey")).0)["token"],
        "tok-3"
    );

    // A second post for the same reference replaces an open intent.
    let pay = ctx("", "pay", 3);
    post(
        &mut s,
        &pay,
        "/wallet/intents",
        intent("ord-1", "apple", 500),
    );
    let (r, _) = post(
        &mut s,
        &pay,
        "/wallet/intents",
        intent("ord-1", "google", 700),
    );
    assert_eq!(json_of(&r), json!({"intent": "pay.example|ord-1"}));
    assert_eq!(
        s["intents"]["pay.example|ord-1"],
        json!({"acquirer": "pay.example", "acquirer_ref": "ord-1", "wallet": "google",
               "amount_cents": 700, "merchant": "Alibaba.com", "created": 3, "status": "open"})
    );
}

#[test]
fn the_sheet_offers_the_buyer_their_cards_in_that_wallet_and_nothing_to_type() {
    let mut s = ready();
    let (doc, body) = sheet(
        &mut s,
        "casey",
        &format!("{ORD7}&return=http%3A%2F%2Falibaba.com%2Forder%2F7"),
    );
    assert_eq!(text(&doc, "lead"), "Apple Pay");
    assert_eq!(text(&doc, "sheet-merchant"), "Paying Alibaba.com");
    assert_eq!(text(&doc, "sheet-amount"), "$120.00");
    assert_eq!(
        text(&doc, "sheet-tok-1-go"),
        "Pay $120.00 with Apple Pay, card ending 3311"
    );
    let form = doc.by_id("sheet-tok-1")[0];
    assert_eq!(doc.tag(form), Some("form"));
    assert_eq!(doc.attr(form, "action"), Some("/wallet/pay"));
    assert_eq!(doc.attr(form, "method"), Some("post"));
    // Hidden fields only, and one button: the Google Pay token is not offered here.
    let inputs: Vec<(String, String)> = doc
        .descendants(form)
        .filter(|n| doc.is(*n, "input"))
        .map(|n| {
            assert_eq!(doc.attr(n, "type"), Some("hidden"));
            (
                doc.attr(n, "name").unwrap().to_owned(),
                doc.attr(n, "value").unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        inputs,
        [
            ("acquirer", "pay.example"),
            ("ref", "ord-7"),
            ("token", "tok-1"),
            ("return", "http://alibaba.com/order/7")
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
    );
    assert!(!has(&doc, "sheet-tok-2") && !has(&doc, "sheet-none") && !has(&doc, "sheet-missing"));
    assert!(
        !body.contains(PAN) && !body.contains("414720"),
        "the sheet prints the card"
    );

    // Somebody with no card in this wallet is told where one is added.
    for actor in ["dana", ""] {
        let (doc, _) = sheet(&mut s, actor, ORD7);
        assert_eq!(text(&doc, "lead"), "Apple Pay");
        assert_eq!(text(&doc, "sheet-amount"), "$120.00");
        assert_eq!(
            text(&doc, "sheet-none"),
            "You have no card in Apple Pay. Add one on the Cards page of the bank that issued \
             your card, then come back to this page."
        );
        let bank = doc.by_id("sheet-bank-414720")[0];
        assert_eq!(doc.attr(bank, "href"), Some("http://nw.example/cards"));
        assert_eq!(doc.text_content(bank), "Northwind Cards");
        assert!(has(&doc, "sheet-bank-451907") && !has(&doc, "sheet-tok-1"));
    }
    // No open intent: another acquirer's reference, an unknown one, or none named.
    for query in [
        "acquirer=other.example&ref=ord-7",
        "acquirer=pay.example&ref=ord-8",
        "",
    ] {
        let (doc, _) = sheet(&mut s, "casey", query);
        assert_eq!(text(&doc, "lead"), "Wallet payment");
        assert!(
            has(&doc, "sheet-missing") && !has(&doc, "sheet-tok-1"),
            "{query}"
        );
    }
    // A Google Pay intent offers the Google Pay token.
    post(
        &mut s,
        &ctx("", "pay", 3),
        "/wallet/intents",
        intent("ord-9", "google", 250),
    );
    let (doc, _) = sheet(&mut s, "casey", "acquirer=pay.example&ref=ord-9");
    assert_eq!(text(&doc, "lead"), "Google Pay");
    assert_eq!(
        text(&doc, "sheet-tok-2-go"),
        "Pay $2.50 with Google Pay, card ending 3311"
    );
    assert!(!has(&doc, "sheet-tok-1"));
}

#[test]
fn a_confirmed_intent_is_authorized_with_the_card_behind_the_token() {
    let mut s = ready();
    let fields = |token: &'static str| {
        [
            ("acquirer", "pay.example"),
            ("ref", "ord-7"),
            ("token", token),
            ("return", "http://alibaba.com/order/7"),
        ]
    };
    // Somebody else's token, a token of another wallet, and no token: refused, nothing sent.
    let before = s.clone();
    for (actor, token) in [
        ("mallory", "tok-1"),
        ("", "tok-1"),
        ("casey", "tok-2"),
        ("casey", "tok-9"),
        ("casey", ""),
    ] {
        let (r, effects) = press(&mut s, actor, &fields(token), 5);
        assert_eq!(r.status, 400, "{actor} {token}");
        let (doc, body) = parsed(&r);
        assert!(has(&doc, "error-message"), "{actor} {token}");
        assert!(!body.contains(PAN));
        assert!(effects.is_empty(), "{actor} {token}");
    }
    assert_eq!(s, before);

    let (r, effects) = press(&mut s, "casey", &fields("tok-1"), 6);
    assert_eq!(r.status, 200);
    let (doc, _) = parsed(&r);
    assert_eq!(text(&doc, "lead"), "Apple Pay");
    assert_eq!(text(&doc, "sheet-merchant"), "Paying Alibaba.com");
    assert_eq!(text(&doc, "sheet-amount"), "$120.00");
    assert_eq!(
        text(&doc, "sheet-done"),
        "Confirmed with Apple Pay. The merchant will show the result."
    );
    let back = doc.by_id("sheet-return")[0];
    assert_eq!(doc.attr(back, "href"), Some("http://alibaba.com/order/7"));
    assert_eq!(doc.text_content(back), "Return to the merchant");
    assert_eq!(s["intents"]["pay.example|ord-7"]["status"], "confirmed");

    // The issuer is asked exactly as for a typed card, with the wallet named and no code.
    let [ServiceEffect::Http {
        request,
        reply_token,
    }] = effects.as_slice()
    else {
        panic!("{effects:?}")
    };
    assert_eq!(request.url, "http://nw.example/network/authorize");
    let forward: AuthRequest = serde_json::from_slice(&request.body).unwrap();
    let network_ref = forward.network_ref.clone();
    assert_eq!(*reply_token, format!("auth:{network_ref}"));
    assert_eq!(
        forward,
        AuthRequest {
            network_ref: network_ref.clone(),
            pan: PAN.into(),
            expiry: "09/29".into(),
            amount_cents: 12_000,
            merchant: "Alibaba.com".into(),
            acquirer: "pay.example".into(),
            acquirer_ref: "ord-7".into(),
            wallet: "apple".into(),
            ..Default::default()
        }
    );
    assert_eq!(s["authorizations"][&network_ref]["wallet"], "apple");
    assert_eq!(s["authorizations"][&network_ref]["status"], "pending");

    // The issuer's answer reaches the acquirer where every authorization's does.
    let answer =
        json!({"approved": true, "code": "00", "auth_code": "123456", "issuer": "Northwind"});
    let relayed = CardnetService
        .on_effect(
            &mut s,
            &ctx("", "net", 7),
            reply_token,
            &ServiceEffectResult::Http {
                result: Ok(HttpResponse::json(200, &answer).unwrap()),
            },
        )
        .unwrap();
    let [ServiceEffect::Http { request, .. }] = relayed.as_slice() else {
        panic!("{relayed:?}")
    };
    assert_eq!(request.url, "http://pay.example/network/authorization");
    let told: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(told["acquirer_ref"], "ord-7");
    assert_eq!(told["network_ref"], network_ref.as_str());
    assert_eq!(told["approved"], true);
    assert!(!String::from_utf8_lossy(&request.body).contains(PAN));

    // A second confirmation, and a second intent for a confirmed reference, are refused.
    let before = s.clone();
    let (r, effects) = press(&mut s, "casey", &fields("tok-1"), 8);
    assert_eq!(r.status, 400);
    assert!(effects.is_empty());
    let r = post(
        &mut s,
        &ctx("", "pay", 8),
        "/wallet/intents",
        intent("ord-7", "apple", 12_000),
    )
    .0;
    assert_eq!(r.status, 400);
    assert_eq!(s, before);
    let (doc, _) = sheet(&mut s, "casey", ORD7);
    assert!(has(&doc, "sheet-missing"));

    // The capture goes by the network's reference, as for a typed card.
    let (r, _) = post(
        &mut s,
        &ctx("", "pay", 9),
        "/capture",
        json!({"network_ref": network_ref, "amount_cents": 12_000, "item": "ord-7"}),
    );
    assert_eq!(r.status, 200, "{}", json_of(&r));
    assert_eq!(s["authorizations"][&network_ref]["captured_cents"], 12_000);
}

#[test]
fn a_removed_token_pays_nothing_and_an_acquirer_cannot_claim_a_wallet_itself() {
    let mut s = ready();
    post(&mut s, &ctx("", "nw", 3), "/tokens/tok-1/remove", json!({}));
    let (doc, _) = sheet(&mut s, "casey", ORD7);
    assert!(has(&doc, "sheet-none") && !has(&doc, "sheet-tok-1"));
    let (r, effects) = press(
        &mut s,
        "casey",
        &[
            ("acquirer", "pay.example"),
            ("ref", "ord-7"),
            ("token", "tok-1"),
        ],
        5,
    );
    assert_eq!(r.status, 400);
    assert!(effects.is_empty());
    assert_eq!(s["intents"]["pay.example|ord-7"]["status"], "open");

    // A way back that is not a plain web address is not offered as a link.
    post(
        &mut s,
        &ctx("", "pay", 5),
        "/wallet/intents",
        intent("ord-9", "google", 250),
    );
    let (r, effects) = press(
        &mut s,
        "casey",
        &[
            ("acquirer", "pay.example"),
            ("ref", "ord-9"),
            ("token", "tok-2"),
            ("return", "javascript:alert(1)"),
        ],
        6,
    );
    assert_eq!(r.status, 200);
    assert_eq!(effects.len(), 1);
    let (doc, _) = parsed(&r);
    assert_eq!(
        text(&doc, "sheet-done"),
        "Confirmed with Google Pay. The merchant will show the result."
    );
    assert!(!has(&doc, "sheet-return"));

    // An acquirer that holds a card number cannot have the issuer skip its security code.
    let typed = AuthRequest {
        pan: PAN.into(),
        expiry: "09/29".into(),
        amount_cents: 100,
        merchant: "Shop".into(),
        acquirer: "pay.example".into(),
        acquirer_ref: "ord-10".into(),
        wallet: "apple".into(),
        ..Default::default()
    };
    let (r, effects) = post(
        &mut s,
        &ctx("", "pay", 7),
        "/authorize",
        serde_json::to_value(&typed).unwrap(),
    );
    assert_eq!(r.status, 200);
    let [ServiceEffect::Http { request, .. }] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    let forward: AuthRequest = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(forward.wallet, "");
}

/// Every link, button and form of the sheet is followed against the network's own router,
/// for a buyer with a card in the wallet and for one without.
#[test]
fn the_sheet_has_no_dead_control() {
    let mut out = String::new();
    for actor in ["casey", "dana"] {
        let state = ready();
        let mut call = |method: &str, path: &str| {
            let mut r = HttpRequest::get(format!("http://net.example{path}"));
            if method.eq_ignore_ascii_case("POST") {
                r.method = "POST".into();
                r.headers.insert(
                    "content-type".into(),
                    "application/x-www-form-urlencoded".into(),
                );
            }
            let mut scratch = state.clone();
            let response = CardnetService
                .handle(&mut scratch, &ctx(actor, "phone", 4), &r)
                .unwrap_or_else(|e| panic!("{method} {path}: {e}"));
            (
                response.status,
                String::from_utf8_lossy(&response.body).into_owned(),
            )
        };
        let sheet = format!("/wallet/pay?{ORD7}&return=http%3A%2F%2Falibaba.com%2Forder%2F7");
        let seeds = ["/", sheet.as_str(), "/wallet/pay"];
        for fault in cw_service_common::audit::Sweep::new(&seeds, &mut call).run() {
            out.push_str(&format!("{actor}: {fault}\n"));
        }
    }
    assert!(out.is_empty(), "{out}");
}
