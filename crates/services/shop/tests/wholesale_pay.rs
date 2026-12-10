//! Paying on alibaba.com. The site asks for a payment and waits for the rails: these tests
//! stand in for the kernel and deliver what the bank, the wallet and the card network would
//! answer, in their own shapes (`cw-finance-rails` for the network's messages; a bank's wire
//! records and feed as `cw-service-bank` writes them). The same flows run against the real
//! bank, operator and network in `crates/computerworld-pro/tests/wholesale_trade_world.rs`.
use cw_finance_rails::{AuthRequest, AuthResult, Clearing};
use cw_protocol::{HttpRequest, HttpResponse};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_shop::{ShopService, ShopState};
use serde_json::{json, Value};

const HOST: &str = "http://www.alibaba.com";
const DAY: u64 = 86_400_000_000;
const MINUTE: u64 = 60_000_000;

fn ctx(actor: &str, source: &str, tick: u64) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: source.into(),
        tick,
        seed: 1,
        instance: "alibaba".into(),
    }
}
/// The site as the internet ships it (with its rails), `lin` running Corvane's store and
/// `omar` buying.
fn load() -> Value {
    let seed: Value =
        serde_json::from_str(cw_service_common::reference::reference_site_json("alibaba")).unwrap();
    let mut state = seed["initial_state"].clone();
    cw_internet::merge(
        &mut state,
        &json!({
            "suppliers": {"corvane": {"members": ["lin"],
                "payout": {"routing": "125000105", "number": "5500409901", "name": "Corvane Motion"}}},
            "accounts": {
                "omar": {"name": "Omar Haddad", "company": "Halyard Robotics", "country": "US",
                         "postcode": "94607", "terms_limit_cents": 500000, "terms_days": 30},
                "lin": {"name": "Lin Wei"}
            },
            "coupons": {"ship20": {"collected": ["omar"], "min_cents": 1000}}
        }),
    );
    ShopService
        .initialize(state, &ctx("omar", "omar-pc", 0))
        .expect("the seed loads")
}
fn form(url: &str, body: &[(&str, &str)]) -> HttpRequest {
    let mut r = HttpRequest::get(url);
    r.method = "POST".into();
    r.headers.insert(
        "content-type".into(),
        "application/x-www-form-urlencoded".into(),
    );
    r.body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(body)
        .finish()
        .into_bytes();
    r
}
/// A form post: the status, the page, and what the site asked the world to do.
fn post(
    state: &mut Value,
    actor: &str,
    tick: u64,
    path: &str,
    body: &[(&str, &str)],
) -> (u16, String, Vec<ServiceEffect>) {
    let t = ShopService
        .handle_with_effects(
            state,
            &ctx(actor, &format!("{actor}-pc"), tick),
            &form(&format!("{HOST}{path}"), body),
        )
        .unwrap();
    let body = String::from_utf8(t.response.body).unwrap();
    if t.response.status == 200 && body.starts_with("<!DOCTYPE html>") {
        cw_service_common::html::validate_strict(&body).unwrap_or_else(|e| panic!("{e}"));
    }
    (t.response.status, body, t.effects)
}
fn get(state: &mut Value, actor: &str, tick: u64, path: &str) -> (u16, String) {
    let r = ShopService
        .handle(
            state,
            &ctx(actor, &format!("{actor}-pc"), tick),
            &HttpRequest::get(format!("{HOST}{path}")),
        )
        .unwrap();
    let body = String::from_utf8(r.body).unwrap();
    if r.status == 200 && body.starts_with("<!DOCTYPE html>") {
        cw_service_common::html::validate_strict(&body).unwrap_or_else(|e| panic!("{e}"));
    }
    (r.status, body)
}
fn text(body: &str, id: &str) -> String {
    let doc = cw_web::html::parse(body);
    let node = *doc.by_id(id).first().unwrap_or_else(|| panic!("no #{id}"));
    cw_web::paint::semantics::collapse(&doc.text_content(node))
}
fn has(body: &str, id: &str) -> bool {
    !cw_web::html::parse(body).by_id(id).is_empty()
}
fn attr(body: &str, id: &str, name: &str) -> String {
    let doc = cw_web::html::parse(body);
    let node = *doc.by_id(id).first().unwrap_or_else(|| panic!("no #{id}"));
    doc.attr(node, name).unwrap_or_default().to_owned()
}
fn site(state: &Value) -> ShopState {
    serde_json::from_value(state.clone()).unwrap()
}
/// What another service answered, delivered as the kernel delivers it.
fn reply(
    state: &mut Value,
    tick: u64,
    token: &str,
    status: u16,
    body: &Value,
) -> Vec<ServiceEffect> {
    let result = ServiceEffectResult::Http {
        result: Ok(HttpResponse::json(status, body).unwrap()),
    };
    ShopService
        .on_effect(
            state,
            &ctx("service:alibaba", "alibaba", tick),
            token,
            &result,
        )
        .unwrap()
}
fn timer(state: &mut Value, tick: u64, token: &str) -> Vec<ServiceEffect> {
    ShopService
        .on_effect(
            state,
            &ctx("omar", "alibaba", tick),
            token,
            &ServiceEffectResult::Timer { data: Value::Null },
        )
        .unwrap()
}
/// A message of the card network to its acquirer, from the network's node or another.
fn network(
    state: &mut Value,
    source: &str,
    tick: u64,
    path: &str,
    body: &Value,
) -> (u16, Vec<ServiceEffect>) {
    let mut r = HttpRequest::get(format!("http://alibaba.com{path}"));
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(body).unwrap();
    let t = ShopService
        .handle_with_effects(state, &ctx("omar", source, tick), &r)
        .unwrap();
    (t.response.status, t.effects)
}
fn requests(effects: &[ServiceEffect]) -> Vec<(bool, String, String, Value, String)> {
    effects
        .iter()
        .filter_map(|e| match e {
            ServiceEffect::Http {
                request,
                reply_token,
            } => Some((false, request, reply_token)),
            ServiceEffect::HttpAsService {
                request,
                reply_token,
            } => Some((true, request, reply_token)),
            _ => None,
        })
        .map(|(as_service, r, token)| {
            (
                as_service,
                r.method.clone(),
                r.url.clone(),
                serde_json::from_slice(&r.body).unwrap_or(Value::Null),
                token.clone(),
            )
        })
        .collect()
}
/// Omar orders 50 linear actuators from Corvane: $22.90 each, $1,145.00.
fn order(state: &mut Value, tick: u64) -> String {
    let (status, _, _) = post(
        state,
        "omar",
        tick,
        "/api/orders",
        &[("product", "linear-actuator"), ("qty", "50")],
    );
    assert_eq!(status, 200);
    let s = site(state);
    let o = s.orders.values().last().unwrap();
    assert_eq!((o.status.as_str(), o.total_cents), ("Unpaid", 114_500));
    o.id.clone()
}
/// A wire as the receiving bank lists it for the account's owner.
fn wire_in(imad: &str, amount: u64, memo: &str) -> Value {
    json!({"id": "wire-9", "direction": "in", "account": "alibaba-client-funds", "status": "received",
           "created": 5, "wire": {"reference": "1250WIRE-1", "imad": imad, "amount_cents": amount,
           "sender_routing": "125000105", "sender_account": "5500402210", "sender_name": "HALYARD ROBOTICS",
           "receiver_routing": "321080408", "receiver_account": "7700003003",
           "receiver_name": "Alibaba.com", "memo": memo}})
}

#[test]
fn the_seed_names_the_rails_and_the_checkout_offers_each_way_to_pay() {
    let mut state = load();
    let s = site(&state);
    assert_eq!(s.rails.host, "alibaba.com");
    assert_eq!(s.rails.bank.host, "pinecrest.example");
    assert_eq!(s.rails.wallet.host, "paypal.com");
    assert_eq!(s.rails.cardnet.host, "keystone-network.example");
    let id = order(&mut state, DAY);
    // The order's page sends the buyer to the checkout; nothing is paid by pressing it.
    let (_, page) = get(&mut state, "omar", DAY, &format!("/order/{id}"));
    assert_eq!(text(&page, "status"), "Unpaid");
    assert_eq!(text(&page, "step"), "Waiting for payment");
    assert_eq!(attr(&page, "pay", "action"), "/payment/checkout");
    assert_eq!(attr(&page, "pay", "method"), "get");
    let (status, checkout) = get(
        &mut state,
        "omar",
        DAY,
        &format!("/payment/checkout?order={id}"),
    );
    assert_eq!(status, 200);
    assert_eq!(text(&checkout, "bill"), format!("Payment, order {id}"));
    assert_eq!(text(&checkout, "bill-amount"), "Amount due: $1145.00");
    for id in [
        "pay-wire",
        "pay-card",
        "pay-wallet",
        "pay-later",
        "coupon-ship20",
    ] {
        assert!(has(&checkout, id), "#{id}");
    }
    assert_eq!(
        text(&checkout, "card-terms"),
        "$1145.00 · $1179.24 with the $34.24 transaction fee"
    );
    // Somebody else's order has no checkout, and neither has a paid one.
    let (_, other) = get(
        &mut state,
        "lin",
        DAY,
        &format!("/payment/checkout?order={id}"),
    );
    assert_eq!(text(&other, "empty"), "Unknown order.");
    assert_eq!(site(&state).orders[&id].status, "Unpaid");
}

#[test]
fn a_wire_is_matched_by_its_memo_and_only_then_is_the_order_paid() {
    let mut state = load();
    let id = order(&mut state, DAY);
    let (status, page, effects) = post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", id.as_str()), ("method", "wire")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&page, "lead"), "Payment PAY-1");
    assert_eq!(text(&page, "pay-status"), "Waiting for your wire transfer");
    assert_eq!(text(&page, "wire-routing"), "321080408");
    assert_eq!(text(&page, "wire-account"), "7700003003");
    assert_eq!(text(&page, "wire-amount"), "$1145.00");
    assert_eq!(text(&page, "wire-memo"), "PAY-1");
    // Nothing is paid yet; a timer will read the account.
    assert_eq!(site(&state).orders[&id].status, "Unpaid");
    assert!(matches!(
        effects.as_slice(),
        [ServiceEffect::Schedule { token, delay_us, .. }] if token == "pay:poll" && *delay_us == 5 * MINUTE
    ));
    let (_, page) = get(&mut state, "omar", DAY, &format!("/order/{id}"));
    assert_eq!(text(&page, "step"), "Payment processing");

    // The timer reads the client-funds account as the site itself.
    let read = timer(&mut state, DAY + 5 * MINUTE, "pay:poll");
    let asked = requests(&read);
    assert_eq!(asked.len(), 1);
    assert!(asked[0].0, "the site reads its own account as itself");
    assert_eq!(asked[0].2, "http://pinecrest.example/api/wires");
    assert!(read
        .iter()
        .any(|e| matches!(e, ServiceEffect::Schedule { token, .. } if token == "pay:poll")));
    // A wire that names another memo is not this payment's; one that is short leaves it open.
    let tick = DAY + 6 * MINUTE;
    reply(
        &mut state,
        tick,
        "pay:wires",
        200,
        &json!([wire_in("20260918MMQFMP9N000001", 50_000, "invoice 77")]),
    );
    assert_eq!(site(&state).orders[&id].status, "Unpaid");
    assert_eq!(site(&state).rails.unmatched.len(), 1);
    reply(
        &mut state,
        tick,
        "pay:wires",
        200,
        &json!([
            wire_in("20260918MMQFMP9N000001", 50_000, "invoice 77"),
            wire_in("20260918MMQFMP9N000002", 100_000, "pay-1 actuators")
        ]),
    );
    let s = site(&state);
    assert_eq!(s.payments["pay-1"].received_cents, 100_000);
    assert_eq!(s.orders[&id].status, "Unpaid");
    let (_, page) = get(&mut state, "omar", tick, "/payment/pay-1");
    assert_eq!(
        text(&page, "pay-status"),
        "Part received: $1000.00 of $1145.00. Send the remaining $145.00."
    );
    assert_eq!(text(&page, "wire-amount"), "$145.00");
    // The buyer names the wire that carried no memo: it is counted, and the order is paid.
    let (status, page, _) = post(
        &mut state,
        "omar",
        tick,
        "/api/payments/pay-1/claim",
        &[("reference", "20260918mmqfmp9n000001")],
    );
    assert_eq!(status, 200);
    assert!(text(&page, "pay-status").starts_with("Paid Sep 18, 2026"));
    let s = site(&state);
    assert_eq!(s.payments["pay-1"].status, "paid");
    assert_eq!(s.payments["pay-1"].received_cents, 150_000);
    assert_eq!(s.payments["pay-1"].sender_account, "5500402210");
    let o = &s.orders[&id];
    assert_eq!(
        (o.status.as_str(), o.paid_with.as_str()),
        ("To be shipped", "wire")
    );
    assert_eq!(
        o.events.last().unwrap().what,
        "Paid $1145.00 by wire transfer; to be shipped by Sep 28, 2026"
    );
    // The same wire read again changes nothing.
    reply(
        &mut state,
        tick + MINUTE,
        "pay:wires",
        200,
        &json!([wire_in(
            "20260918MMQFMP9N000002",
            100_000,
            "pay-1 actuators"
        )]),
    );
    assert_eq!(site(&state).payments["pay-1"].received_cents, 150_000);
    // The transactions page lists it.
    let (_, page) = get(
        &mut state,
        "omar",
        tick,
        "/buyer/wallet/transactionLocalization.html",
    );
    assert_eq!(text(&page, "tx-0-method"), "Wire transfer (T/T)");
    assert_eq!(text(&page, "tx-0-amount"), "-$1145.00");
    assert_eq!(text(&page, "tx-0-ref"), format!("Payment, order {id}"));
}

#[test]
fn a_card_is_authorized_by_its_issuer_over_the_network_and_a_decline_leaves_the_order_unpaid() {
    let mut state = load();
    let id = order(&mut state, DAY);
    // No card number, no payment.
    let (status, body, _) = post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", id.as_str()), ("method", "card")],
    );
    assert_eq!(status, 400, "{body}");
    let card = [
        ("order", id.as_str()),
        ("method", "card"),
        ("card", "4519 0700 9900 1124"),
        ("expiry", "11/29"),
        ("cvc", "604"),
        ("name", "Omar Haddad"),
    ];
    let (status, page, effects) = post(&mut state, "omar", DAY, "/api/payments", &card);
    assert_eq!(status, 200);
    assert_eq!(text(&page, "pay-status"), "The card is being authorized");
    let asked = requests(&effects);
    assert_eq!(asked.len(), 1);
    let (as_service, method, url, body, token) = &asked[0];
    assert!(!as_service);
    assert_eq!(
        (method.as_str(), url.as_str()),
        ("POST", "http://keystone-network.example/authorize")
    );
    assert_eq!(token, "pay:auth:pay-1");
    let ask: AuthRequest = serde_json::from_value(body.clone()).unwrap();
    assert_eq!(ask.pan, "4519070099001124");
    assert_eq!(ask.amount_cents, 117_924, "the amount and the 2.99% fee");
    assert_eq!(
        (ask.acquirer.as_str(), ask.acquirer_ref.as_str()),
        ("alibaba.com", "pay-1")
    );
    // The card number is nowhere in the site's state.
    let stored = serde_json::to_string(&state).unwrap();
    assert!(!stored.contains("4519070099001124") && !stored.contains("4519 0700"));
    assert_eq!(site(&state).payments["pay-1"].last4, "1124");
    reply(
        &mut state,
        DAY,
        "pay:auth:pay-1",
        200,
        &json!({"network_ref": "nw0000000001"}),
    );
    // Only the network's node may answer.
    let answer = AuthResult {
        network_ref: "nw0000000001".into(),
        acquirer_ref: "pay-1".into(),
        approved: false,
        code: "51".into(),
        message: "Insufficient funds".into(),
        ..AuthResult::default()
    };
    let (status, _) = network(
        &mut state,
        "omar-pc",
        DAY,
        "/network/authorization",
        &json!(answer),
    );
    assert_eq!(status, 403);
    assert_eq!(site(&state).payments["pay-1"].status, "processing");
    let (status, effects) = network(
        &mut state,
        "keystone",
        DAY,
        "/network/authorization",
        &json!(answer),
    );
    assert_eq!(status, 200);
    assert!(effects.is_empty());
    let s = site(&state);
    assert_eq!(s.payments["pay-1"].status, "failed");
    assert_eq!(s.orders[&id].status, "Unpaid");
    let (_, page) = get(&mut state, "omar", DAY, "/payment/pay-1");
    assert_eq!(
        text(&page, "pay-status"),
        "Payment failed: Insufficient funds (51)"
    );
    assert_eq!(
        attr(&page, "retry", "href"),
        format!("/payment/checkout?order={id}")
    );

    // A second try is approved: the site captures it and the order is paid.
    let (_, _, effects) = post(&mut state, "omar", DAY + MINUTE, "/api/payments", &card);
    assert_eq!(requests(&effects)[0].4, "pay:auth:pay-2");
    let answer = AuthResult {
        network_ref: "nw0000000002".into(),
        acquirer_ref: "pay-2".into(),
        approved: true,
        code: "00".into(),
        auth_code: "A1B2C3".into(),
        ..AuthResult::default()
    };
    let (status, effects) = network(
        &mut state,
        "keystone",
        DAY + MINUTE,
        "/network/authorization",
        &json!(answer),
    );
    assert_eq!(status, 200);
    let asked = requests(&effects);
    assert_eq!(asked[0].2, "http://keystone-network.example/capture");
    assert_eq!(
        asked[0].3,
        json!({"network_ref": "nw0000000002", "amount_cents": 117_924, "item": "pay-2"})
    );
    let s = site(&state);
    assert_eq!(s.payments["pay-2"].status, "paid");
    assert_eq!(s.orders[&id].status, "To be shipped");
    assert_eq!(
        s.orders[&id].events.last().unwrap().what,
        "Paid $1145.00 with a card ending 1124; to be shipped by Sep 28, 2026"
    );
    // The network's settlement names the day.
    let cleared = Clearing {
        network_ref: "nw0000000002".into(),
        kind: "sale".into(),
        amount_cents: 117_924,
        acquirer_ref: "pay-2".into(),
        settlement_date: "2026-09-21".into(),
        ..Clearing::default()
    };
    network(
        &mut state,
        "keystone",
        2 * DAY,
        "/network/settlement",
        &json!([cleared]),
    );
    assert_eq!(site(&state).payments["pay-2"].settled_on, "2026-09-21");
    let (_, page) = get(&mut state, "omar", 2 * DAY, "/payment/pay-2");
    assert_eq!(
        text(&page, "pay-reference"),
        "Card ending 1124 · authorization A1B2C3 · network reference nw0000000002"
    );
}

#[test]
fn a_wallet_payment_is_read_from_the_wallets_feed() {
    let mut state = load();
    let id = order(&mut state, DAY);
    let (_, page, _) = post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", id.as_str()), ("method", "paypal")],
    );
    assert_eq!(text(&page, "pay-status"), "Waiting for your PayPal payment");
    // $1,145.00 and 2.99%.
    assert_eq!(
        attr(&page, "wallet-go", "href"),
        "http://paypal.com/send?to=alibaba-merchant&amount=1179.24&memo=PAY-1&merchant=Alibaba.com&return=http%3A%2F%2Fwww.alibaba.com%2Fpayment%2Fpay-1"
    );
    // "Check now" reads the wallet as the site itself.
    let (_, _, effects) = post(&mut state, "omar", DAY, "/api/payments/pay-1/check", &[]);
    let asked = requests(&effects);
    assert!(asked[0].0);
    assert_eq!(asked[0].2, "http://paypal.com/api/feed/alibaba-merchant");
    reply(
        &mut state,
        DAY + MINUTE,
        "pay:feed",
        200,
        &json!({"account": "alibaba-merchant", "transactions": [
            {"id": "tx-50", "kind": "send", "amount_cents": -500, "memo": "PAY-1", "reference": "P2P-1"},
            {"id": "tx-51", "kind": "send", "amount_cents": 117_924, "memo": "PAY-1",
             "reference": "P2P-2", "description": "RECEIVED FROM OMAR HADDAD", "counterparty": "pp-omar"}
        ]}),
    );
    let s = site(&state);
    let p = &s.payments["pay-1"];
    assert_eq!((p.status.as_str(), p.reference.as_str()), ("paid", "P2P-2"));
    assert_eq!(
        (p.sender_name.as_str(), p.sender_account.as_str()),
        ("OMAR HADDAD", "pp-omar")
    );
    assert_eq!(s.orders[&id].status, "To be shipped");
    assert_eq!(s.orders[&id].paid_with, "paypal");
}

#[test]
fn pay_later_is_granted_within_the_limit_and_repaid_through_the_rails() {
    let mut state = load();
    let id = order(&mut state, DAY);
    let (status, page, effects) = post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", id.as_str()), ("method", "terms")],
    );
    assert_eq!(status, 200);
    assert!(effects.is_empty(), "no money of the buyer's moves yet");
    assert_eq!(text(&page, "pay-reference"), "Pay Later: due Oct 18, 2026");
    let s = site(&state);
    assert_eq!(s.orders[&id].status, "To be shipped");
    assert_eq!(s.orders[&id].paid_with, "terms");
    assert_eq!(s.owed("omar"), 114_500);
    // A second order that would pass the $5,000 limit is refused.
    let (_, _, _) = post(
        &mut state,
        "omar",
        DAY,
        "/api/orders",
        &[("product", "linear-actuator"), ("qty", "200")],
    );
    let big = site(&state).orders.values().last().unwrap().id.clone();
    let (status, body, _) = post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", big.as_str()), ("method", "terms")],
    );
    assert_eq!(status, 400);
    assert!(body.contains("payment terms limit of $5000.00"), "{body}");
    // Repaying is a payment like any other: by wire here.
    let (_, order_page) = get(&mut state, "omar", 2 * DAY, &format!("/order/{id}"));
    assert_eq!(attr(&order_page, "repay", "action"), "/payment/checkout");
    let (_, checkout) = get(
        &mut state,
        "omar",
        2 * DAY,
        &format!("/payment/checkout?order={id}&for=repay"),
    );
    assert_eq!(
        text(&checkout, "bill"),
        format!("Pay Later repayment, order {id}")
    );
    assert!(!has(&checkout, "pay-later"));
    post(
        &mut state,
        "omar",
        2 * DAY,
        "/api/payments",
        &[("order", id.as_str()), ("for", "repay"), ("method", "wire")],
    );
    assert_eq!(site(&state).owed("omar"), 114_500);
    reply(
        &mut state,
        2 * DAY + MINUTE,
        "pay:wires",
        200,
        &json!([wire_in("20260919MMQFMP9N000004", 114_500, "PAY-2")]),
    );
    let s = site(&state);
    assert!(s.orders[&id].repaid);
    assert_eq!(s.owed("omar"), 0);
    assert_eq!(
        s.orders[&id].events.last().unwrap().what,
        "Repaid $1145.00 by wire transfer"
    );
}

#[test]
fn a_coupon_comes_off_before_the_first_payment_and_a_payment_can_be_cancelled_or_expire() {
    let mut state = load();
    let id = order(&mut state, DAY);
    let (status, page, _) = post(
        &mut state,
        "omar",
        DAY,
        &format!("/api/orders/{id}/coupon"),
        &[("coupon", "ship20")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&page, "bill-amount"), "Amount due: $1125.00");
    assert!(!has(&page, "coupon-ship20"));
    let (status, body, _) = post(
        &mut state,
        "omar",
        DAY,
        &format!("/api/orders/{id}/coupon"),
        &[("coupon", "ship20")],
    );
    assert_eq!(status, 400, "{body}");
    post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", id.as_str()), ("method", "wire")],
    );
    // Choosing another way replaces a payment nobody sent.
    let (_, page, _) = post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", id.as_str()), ("method", "paypal")],
    );
    assert_eq!(text(&page, "lead"), "Payment PAY-2");
    let s = site(&state);
    assert_eq!(s.payments["pay-1"].status, "cancelled");
    let (status, _, _) = post(&mut state, "omar", DAY, "/api/payments/pay-2/cancel", &[]);
    assert_eq!(status, 200);
    assert_eq!(site(&state).payments["pay-2"].status, "cancelled");
    // Somebody else cannot see or cancel a payment.
    let (status, _) = get(&mut state, "lin", DAY, "/payment/pay-2");
    assert_eq!(status, 404);
    // A wire nobody sends is given up after ten days; the order stays unpaid.
    post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", id.as_str()), ("method", "wire")],
    );
    timer(&mut state, 12 * DAY, "pay:poll");
    let s = site(&state);
    assert_eq!(s.payments["pay-3"].status, "expired");
    assert_eq!(s.orders[&id].status, "Unpaid");
    assert!(!s.rails.polling);
}

#[test]
fn a_store_drafts_an_order_in_two_parts_and_each_part_is_paid_in_its_turn() {
    let mut state = load();
    // Only a store drafts; the terms are checked.
    let draft = [
        ("buyer", "omar"),
        ("product", "linear-actuator"),
        ("qty", "100"),
        ("price", "21.00"),
        ("incoterm", "fob"),
        ("ship_method", "sea"),
        ("ship_days", "20"),
        ("shipping", "150"),
        ("deposit_percent", "30"),
        ("balance_due", "after-delivery"),
        ("requirements", "IP54, 300mm stroke"),
        ("destination", "Oakland, US"),
    ];
    let (status, _, _) = post(&mut state, "omar", DAY, "/api/seller/orders", &draft);
    assert_eq!(status, 400);
    let (status, page, _) = post(&mut state, "lin", DAY, "/api/seller/orders", &draft);
    assert_eq!(status, 200);
    assert_eq!(text(&page, "status"), "To be confirmed");
    assert_eq!(text(&page, "step"), "Waiting for the buyer to confirm");
    let s = site(&state);
    let o = s.orders.values().last().unwrap().clone();
    let id = o.id.clone();
    assert_eq!(o.trade.incoterm, "FOB");
    assert_eq!(o.trade.ship_method, "Sea freight");
    assert_eq!(o.grand_cents(), 225_000);
    assert_eq!((o.initial_cents(), o.balance_cents()), (67_500, 157_500));
    // Nothing is payable on a draft, and its stock is not held.
    assert!(s.installment(&o).is_none());
    assert_eq!(s.products["linear-actuator"].stock, 2100);
    // The buyer asks for a change, the store revises, the buyer confirms.
    let (_, page) = get(&mut state, "omar", DAY, &format!("/order/{id}"));
    assert_eq!(text(&page, "step"), "Waiting for the buyer to confirm");
    assert!(has(&page, "confirm") && has(&page, "decline") && has(&page, "change"));
    post(
        &mut state,
        "omar",
        DAY,
        &format!("/api/orders/{id}/change"),
        &[("text", "Please quote 120 pieces.")],
    );
    assert_eq!(
        site(&state).orders[&id].trade.change_request,
        "Please quote 120 pieces."
    );
    let mut revised = draft.to_vec();
    revised[2] = ("qty", "120");
    let (status, _, _) = post(
        &mut state,
        "lin",
        DAY,
        &format!("/api/seller/orders/{id}"),
        &revised,
    );
    assert_eq!(status, 200);
    let (status, _, _) = post(
        &mut state,
        "lin",
        DAY,
        &format!("/api/orders/{id}/confirm"),
        &[],
    );
    assert_eq!(status, 400, "the store does not confirm for the buyer");
    let (status, page, _) = post(
        &mut state,
        "omar",
        DAY,
        &format!("/api/orders/{id}/confirm"),
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&page, "status"), "Unpaid");
    assert_eq!(text(&page, "step"), "Waiting for the initial payment");
    let s = site(&state);
    assert_eq!(s.products["linear-actuator"].stock, 1980);
    let o = s.orders[&id].clone();
    assert_eq!(o.grand_cents(), 267_000);
    assert_eq!(s.installment(&o), Some(("initial", 80_100)));
    // Pay Later does not cover an order paid in two parts.
    let (status, _, _) = post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", id.as_str()), ("method", "terms")],
    );
    assert_eq!(status, 400);
    // The initial payment arrives by wire.
    post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", id.as_str()), ("method", "wire")],
    );
    reply(
        &mut state,
        DAY + MINUTE,
        "pay:wires",
        200,
        &json!([wire_in(
            "20260918MMQFMP9N000007",
            80_100,
            &format!("order {id}")
        )]),
    );
    let s = site(&state);
    let o = s.orders[&id].clone();
    assert_eq!(o.status, "To be shipped");
    assert_eq!(
        o.events.last().unwrap().what,
        "Initial payment of $801.00 by wire transfer; to be shipped by Oct 8, 2026"
    );
    assert_eq!(s.paid_for(&id), 80_100);
    // The balance is due after delivery: nothing is payable until the buyer has the goods.
    assert!(s.balance_open(&o));
    assert!(s.installment(&o).is_none());
    let (_, checkout) = get(
        &mut state,
        "omar",
        2 * DAY,
        &format!("/payment/checkout?order={id}"),
    );
    assert_eq!(
        text(&checkout, "empty"),
        "Nothing is payable on this order now."
    );
    // A buyer declines another draft and it closes.
    post(&mut state, "lin", 2 * DAY, "/api/seller/orders", &draft);
    let other = site(&state).orders.values().last().unwrap().id.clone();
    let (_, page, _) = post(
        &mut state,
        "omar",
        2 * DAY,
        &format!("/api/orders/{other}/decline"),
        &[],
    );
    assert_eq!(text(&page, "status"), "Closed");
}

/// Pays an order's bill by wire: the payment is asked for and the bank's list delivered.
fn wire_paid(state: &mut Value, tick: u64, id: &str, amount: u64, imad: &str) -> String {
    let (status, page, _) = post(
        state,
        "omar",
        tick,
        "/api/payments",
        &[("order", id), ("method", "wire")],
    );
    assert_eq!(status, 200, "{page}");
    let code = text(&page, "wire-memo");
    reply(
        state,
        tick + MINUTE,
        "pay:wires",
        200,
        &json!([wire_in(imad, amount, &code)]),
    );
    code.to_ascii_lowercase()
}

#[test]
fn a_refund_goes_back_the_way_the_money_came_and_a_completed_order_pays_the_store_by_ach() {
    let mut state = load();
    // A wire-paid order is disputed and the store agrees: the money is wired back to the
    // account it came from, out of the client-funds account, by the site itself.
    let id = order(&mut state, DAY);
    let pay = wire_paid(&mut state, DAY, &id, 114_500, "20260918MMQFMP9N000011");
    assert_eq!(site(&state).orders[&id].status, "To be shipped");
    let (status, page, _) = post(
        &mut state,
        "omar",
        DAY + 3 * 3_600_000_000,
        &format!("/api/orders/{id}/dispute"),
        &[
            ("kind", "Other"),
            ("reason", "We no longer need them."),
            ("refund", "1145.00"),
        ],
    );
    assert_eq!(status, 200, "{page}");
    let (status, page, effects) = post(
        &mut state,
        "lin",
        DAY + 4 * 3_600_000_000,
        &format!("/api/orders/{id}/refund"),
        &[],
    );
    assert_eq!(status, 200, "{page}");
    let asked = requests(&effects);
    let wire: Vec<_> = asked
        .iter()
        .filter(|r| r.2.ends_with("/api/wires"))
        .collect();
    assert_eq!(wire.len(), 1, "{asked:?}");
    let (as_service, method, url, body, token) = wire[0];
    assert!(*as_service);
    assert_eq!(
        (method.as_str(), url.as_str()),
        ("POST", "http://pinecrest.example/api/wires")
    );
    assert_eq!(body["account"], "alibaba-client-funds");
    assert_eq!(body["routing"], "125000105");
    assert_eq!(body["account_number"], "5500402210");
    assert_eq!(body["name"], "HALYARD ROBOTICS");
    assert_eq!(body["amount_cents"], 114_500);
    let s = site(&state);
    assert_eq!(s.orders[&id].status, "Closed");
    assert_eq!(s.payments[&pay].refunded_cents, 114_500);
    assert_eq!(s.payments[&pay].refunds[0].status, "processing");
    assert_eq!(s.refundable(&id), 0);
    // The bank took the wire: the refund is sent. Had it refused, the money would be owed again.
    reply(
        &mut state,
        DAY + 5 * 3_600_000_000,
        token,
        200,
        &json!({"id": "wire-3", "wire": {"reference": "3210WIRE-3"}}),
    );
    let s = site(&state);
    assert_eq!(s.payments[&pay].refunds[0].status, "done");
    assert_eq!(s.payments[&pay].refunds[0].reference, "3210WIRE-3");
    let (_, page) = get(&mut state, "omar", 2 * DAY, &format!("/payment/{pay}"));
    assert!(
        text(&page, "leg-0").contains("$1145.00 sent back · Sent"),
        "{}",
        text(&page, "leg-0")
    );
    let (_, page) = get(
        &mut state,
        "omar",
        2 * DAY,
        "/buyer/wallet/transactionLocalization.html?show=refund",
    );
    assert_eq!(text(&page, "tx-0-amount"), "+$1145.00");

    // A second order runs to the end: shipped, delivered, received. The store is paid what
    // the buyer paid less the site's 3%, by ACH to the account it named.
    let id = order(&mut state, 3 * DAY);
    wire_paid(&mut state, 3 * DAY, &id, 114_500, "20260920MMQFMP9N000012");
    let (status, page, _) = post(
        &mut state,
        "lin",
        4 * DAY,
        &format!("/api/orders/{id}/ship"),
        &[
            ("tracking", "KX-778"),
            ("carrier", "Kestrel Express"),
            ("method", "Express"),
        ],
    );
    assert_eq!(status, 200, "{page}");
    // The clock's work, written as a world would: the parcel is at the door.
    cw_internet::merge(
        &mut state,
        &json!({"orders": {id.clone(): {"trade": {"shipment": {
            "delivered": 9 * DAY, "customs": {"status": "Cleared", "cleared": 8 * DAY}}}}}}),
    );
    let (status, page, effects) = post(
        &mut state,
        "omar",
        9 * DAY + MINUTE,
        &format!("/api/orders/{id}/receive"),
        &[],
    );
    assert_eq!(status, 200, "{page}");
    let asked = requests(&effects);
    let ach: Vec<_> = asked.iter().filter(|r| r.2.ends_with("/api/ach")).collect();
    assert_eq!(ach.len(), 1, "{asked:?}");
    let (as_service, _, url, body, token) = ach[0];
    assert!(*as_service);
    assert_eq!(url, "http://pinecrest.example/api/ach");
    assert_eq!(body["direction"], "credit");
    assert_eq!(body["routing"], "125000105");
    assert_eq!(body["account_number"], "5500409901");
    assert_eq!(body["amount_cents"], 111_065);
    assert_eq!(body["memo"], format!("Order {id}"));
    let s = site(&state);
    let o = &s.orders[&id];
    assert_eq!(o.status, "Completed");
    assert_eq!(
        (
            o.trade.payout.status.as_str(),
            o.trade.payout.amount_cents,
            o.trade.payout.fee_cents
        ),
        ("Sent", 111_065, 3_435)
    );
    reply(
        &mut state,
        9 * DAY + 2 * MINUTE,
        token,
        200,
        &json!({"id": "ach-1", "entry": {"trace": "321080400000001"}}),
    );
    assert_eq!(
        site(&state).orders[&id].trade.payout.reference,
        "321080400000001"
    );
}

/// Goods made to a quotation have no listing: buying them again is an order the buyer
/// submits and the store confirms, and their review is kept on the store.
#[test]
fn an_order_with_no_listing_is_bought_again_through_the_store_and_reviewed_on_the_store() {
    let mut state = load();
    cw_internet::merge(
        &mut state,
        &json!({"orders": {"40001": {
            "id": "40001", "buyer": "omar", "supplier": "corvane", "status": "Completed",
            "tick": DAY, "total_cents": 50_000, "paid": DAY, "paid_with": "wire",
            "items": [{"product": "", "title": "Actuator bracket to drawing", "qty": 100, "price_cents": 500}],
            "trade": {"incoterm": "CIF", "ship_method": "Air freight", "ship_days": 10,
                      "deposit_percent": 100, "received": 20 * DAY}}}}),
    );
    let (status, page, _) = post(
        &mut state,
        "omar",
        21 * DAY,
        "/api/orders/40001/reorder",
        &[],
    );
    assert_eq!(status, 200, "{page}");
    assert_eq!(text(&page, "status"), "To be confirmed");
    assert_eq!(text(&page, "step"), "Waiting for the supplier to confirm");
    assert!(has(&page, "draft-wait") && !has(&page, "confirm"));
    let s = site(&state);
    let again = s
        .orders
        .values()
        .find(|o| o.reorder_of == "40001")
        .unwrap()
        .clone();
    assert_eq!(again.items[0].price_cents, 500);
    assert_eq!(
        (
            again.trade.incoterm.as_str(),
            again.trade.drafted_by.as_str()
        ),
        ("CIF", "omar")
    );
    assert!(
        s.installment(&again).is_none(),
        "nothing is payable before the store confirms"
    );
    // The buyer wrote it, so the buyer does not confirm it; the store does.
    let confirm = format!("/api/orders/{}/confirm", again.id);
    let (status, refusal, _) = post(&mut state, "omar", 21 * DAY, &confirm, &[]);
    assert_eq!(status, 400);
    assert!(
        refusal.contains("the other side answers this draft"),
        "{refusal}"
    );
    let (_, page) = get(&mut state, "lin", 21 * DAY, &format!("/order/{}", again.id));
    assert!(has(&page, "confirm") && has(&page, "decline") && has(&page, "revise"));
    let (status, page, _) = post(&mut state, "lin", 21 * DAY, &confirm, &[]);
    assert_eq!(status, 200, "{page}");
    assert_eq!(text(&page, "status"), "Unpaid");
    assert_eq!(
        site(&state).orders[&again.id].events.last().unwrap().what,
        "Order confirmed by the supplier"
    );

    // The review of the first order has no listing to land on.
    let (status, page, _) = post(
        &mut state,
        "omar",
        22 * DAY,
        "/api/orders/40001/review",
        &[
            ("stars", "4"),
            ("service_stars", "5"),
            ("shipping_stars", "3"),
            ("title", "Brackets fit"),
        ],
    );
    assert_eq!(status, 200, "{page}");
    let s = site(&state);
    assert!(s.orders["40001"].reviewed);
    let store = &s.suppliers["corvane"];
    assert_eq!(store.reviews.len(), 1);
    assert_eq!(
        (store.reviews[0].order.as_str(), store.reviews[0].stars),
        ("40001", 4)
    );
    assert_eq!((store.rating_sum, store.rating_count), (239, 51));
    let (_, page) = get(&mut state, "omar", 22 * DAY, "/order/40001");
    assert!(
        text(&page, "reviewed").contains("Brackets fit"),
        "{}",
        text(&page, "reviewed")
    );
    // The store answers it from its reviews page.
    let (_, page) = get(&mut state, "lin", 22 * DAY, "/seller/reviews");
    assert!(has(&page, "rvp-store-rv1"));
    let (status, _, _) = post(
        &mut state,
        "lin",
        22 * DAY,
        "/api/seller/reviews/store/rv1",
        &[("text", "Thank you.")],
    );
    assert_eq!(status, 200);
    assert_eq!(
        site(&state).suppliers["corvane"].reviews[0].reply,
        "Thank you."
    );
}

const HOUR: u64 = 3_600_000_000;

/// Pays an order's bill with a typed card or a device wallet: the network approves it.
fn network_paid(state: &mut Value, tick: u64, id: &str, method: &str) -> String {
    let mut fields = vec![("order", id), ("method", method)];
    if method == "card" {
        fields.extend([
            ("card", "4519 0700 9900 1124"),
            ("expiry", "11/29"),
            ("cvc", "604"),
        ]);
    }
    let (status, page, _) = post(state, "omar", tick, "/api/payments", &fields);
    assert_eq!(status, 200, "{page}");
    let pay = text(&page, "lead")
        .replace("Payment ", "")
        .to_ascii_lowercase();
    let answer = AuthResult {
        network_ref: format!("nw-{pay}"),
        acquirer_ref: pay.clone(),
        approved: true,
        code: "00".into(),
        auth_code: "OK1234".into(),
        ..AuthResult::default()
    };
    let (status, _) = network(
        state,
        "keystone",
        tick,
        "/network/authorization",
        &json!(answer),
    );
    assert_eq!(status, 200);
    assert_eq!(site(state).payments[&pay].status, "paid");
    pay
}

#[test]
fn an_online_bank_payment_is_a_debit_that_counts_once_it_settled_and_was_not_sent_back() {
    let mut state = load();
    let id = order(&mut state, DAY);
    // The checkout offers it with its fee: 2.99%, at most $30.00.
    let (_, checkout) = get(
        &mut state,
        "omar",
        DAY,
        &format!("/payment/checkout?order={id}"),
    );
    assert!(text(&checkout, "ach-terms")
        .ends_with("$1145.00 · $1175.00 with the $30.00 transaction fee"));
    let (status, refusal, _) = post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[
            ("order", id.as_str()),
            ("method", "ach"),
            ("routing", "12345"),
            ("account_number", "5500402210"),
            ("holder", "Halyard Robotics"),
        ],
    );
    assert_eq!(status, 400);
    assert!(
        refusal.contains("a valid 9-digit routing number is required"),
        "{refusal}"
    );
    let bank = [
        ("order", id.as_str()),
        ("method", "ach"),
        ("routing", "125000105"),
        ("account_number", "5500402210"),
        ("holder", "Halyard Robotics"),
    ];
    let (status, page, effects) = post(&mut state, "omar", DAY, "/api/payments", &bank);
    assert_eq!(status, 200);
    assert_eq!(text(&page, "pay-status"), "The bank debit is on its way");
    // The site collects as itself, from its own bank, under its agreement.
    let asked = requests(&effects);
    let (as_service, method, url, body, token) = &asked[0];
    assert!(*as_service);
    assert_eq!(
        (method.as_str(), url.as_str()),
        ("POST", "http://pinecrest.example/api/ach")
    );
    assert_eq!(token, "pay:ach:pay-1");
    assert_eq!(
        body,
        &json!({"account": "alibaba-client-funds", "direction": "debit", "routing": "125000105",
                "account_number": "5500402210", "name": "Halyard Robotics", "amount_cents": 117_500,
                "description": "ALIBABA", "memo": "PAY-1"})
    );
    reply(
        &mut state,
        DAY,
        token,
        200,
        &json!({"id": "ach-7", "status": "scheduled", "entry": {"trace": "321080400000007"}}),
    );
    assert_eq!(site(&state).orders[&id].status, "Unpaid");
    // The timer reads the site's entries. Sent is not settled.
    let read = timer(&mut state, DAY + 5 * MINUTE, "pay:poll");
    assert!(requests(&read)
        .iter()
        .any(|r| r.0 && r.2 == "http://pinecrest.example/api/ach" && r.1 == "GET"));
    let entry = |status: &str, settled: u64| {
        json!([{"id": "ach-7", "side": "originated", "status": status, "settled": settled,
                "entry": {"trace": "321080400000007"}}])
    };
    reply(&mut state, DAY + HOUR, "pay:achs", 200, &entry("sent", 0));
    assert_eq!(site(&state).payments["pay-1"].funds_at, 0);
    // Settled the next morning: the money counts three days later, when a return would have come.
    reply(
        &mut state,
        2 * DAY,
        "pay:achs",
        200,
        &entry("settled", 2 * DAY),
    );
    let s = site(&state);
    assert_eq!(s.payments["pay-1"].funds_at, 5 * DAY);
    assert_eq!(s.orders[&id].status, "Unpaid");
    let (_, page) = get(&mut state, "omar", 2 * DAY, "/payment/pay-1");
    assert_eq!(
        text(&page, "pay-status"),
        "The bank debit settled; the payment counts on Sep 22, 2026"
    );
    reply(
        &mut state,
        5 * DAY + MINUTE,
        "pay:achs",
        200,
        &entry("settled", 2 * DAY),
    );
    let s = site(&state);
    assert_eq!(s.payments["pay-1"].status, "paid");
    assert_eq!(
        (
            s.orders[&id].status.as_str(),
            s.orders[&id].paid_with.as_str()
        ),
        ("To be shipped", "ach")
    );
    assert!(s.orders[&id]
        .events
        .last()
        .unwrap()
        .what
        .starts_with("Paid $1145.00 by online bank payment"));

    // A debit the payer's bank sends back fails, in the bank's words, and nothing is paid.
    let second = order(&mut state, 6 * DAY);
    let mut again = bank;
    again[0] = ("order", second.as_str());
    let (_, _, effects) = post(&mut state, "omar", 6 * DAY, "/api/payments", &again);
    reply(
        &mut state,
        6 * DAY,
        &requests(&effects)[0].4,
        200,
        &json!({"id": "ach-8", "entry": {"trace": "321080400000008"}}),
    );
    reply(
        &mut state,
        8 * DAY,
        "pay:achs",
        200,
        &json!([{"id": "ach-8", "side": "originated", "status": "returned", "return_code": "R01",
                 "return_reason": "Insufficient funds", "entry": {"trace": "321080400000008"}}]),
    );
    let s = site(&state);
    assert_eq!(s.payments["pay-2"].status, "failed");
    assert_eq!(s.orders[&second].status, "Unpaid");
    let (_, page) = get(&mut state, "omar", 8 * DAY, "/payment/pay-2");
    assert_eq!(
        text(&page, "pay-status"),
        "Payment failed: The bank returned the debit: R01 Insufficient funds"
    );
    // A bank that refuses the entry outright fails it at once.
    let (_, _, effects) = post(&mut state, "omar", 8 * DAY, "/api/payments", &again);
    reply(
        &mut state,
        8 * DAY,
        &requests(&effects)[0].4,
        400,
        &json!({"error": "the agreement covers credits only"}),
    );
    assert_eq!(
        site(&state).payments["pay-3"].decline,
        "The bank did not take the debit: the agreement covers credits only"
    );
}

#[test]
fn a_device_wallet_pays_with_a_token_the_site_never_sees_and_a_payment_has_a_limit() {
    let mut state = load();
    let id = order(&mut state, DAY);
    let (status, page, effects) = post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", id.as_str()), ("method", "applepay")],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "pay-status"),
        "Waiting for you to confirm in Apple Pay"
    );
    assert_eq!(
        attr(&page, "sheet-go", "href"),
        "http://keystone-network.example/wallet/pay?acquirer=alibaba.com&ref=pay-1&return=http%3A%2F%2Fwww.alibaba.com%2Fpayment%2Fpay-1"
    );
    // The network is told what is to be confirmed; no card is in the request or the state.
    let asked = requests(&effects);
    assert_eq!(asked[0].2, "http://keystone-network.example/wallet/intents");
    assert_eq!(
        asked[0].3,
        json!({"acquirer_ref": "pay-1", "wallet": "apple", "amount_cents": 117_924, "merchant": "Alibaba.com"})
    );
    assert_eq!(site(&state).orders[&id].status, "Unpaid");
    // The buyer confirms on the network's sheet; the issuer's answer comes as for a card.
    let answer = AuthResult {
        network_ref: "nw0000000009".into(),
        acquirer_ref: "pay-1".into(),
        approved: true,
        code: "00".into(),
        auth_code: "TOK001".into(),
        ..AuthResult::default()
    };
    let (_, effects) = network(
        &mut state,
        "keystone",
        DAY + MINUTE,
        "/network/authorization",
        &json!(answer),
    );
    assert_eq!(
        requests(&effects)[0].2,
        "http://keystone-network.example/capture"
    );
    let s = site(&state);
    assert_eq!(s.payments["pay-1"].status, "paid");
    assert_eq!(s.orders[&id].paid_with, "applepay");
    assert!(s.orders[&id]
        .events
        .last()
        .unwrap()
        .what
        .starts_with("Paid $1145.00 with Apple Pay"));
    let (_, page) = get(&mut state, "omar", DAY + MINUTE, "/payment/pay-1");
    assert_eq!(
        text(&page, "pay-reference"),
        "Apple Pay · authorization TOK001 · network reference nw0000000009"
    );
    // Google Pay the same way; one not confirmed can be given up.
    let other = order(&mut state, 2 * DAY);
    let (_, page, effects) = post(
        &mut state,
        "omar",
        2 * DAY,
        "/api/payments",
        &[("order", other.as_str()), ("method", "googlepay")],
    );
    assert_eq!(
        text(&page, "pay-status"),
        "Waiting for you to confirm in Google Pay"
    );
    assert_eq!(requests(&effects)[0].3["wallet"], "google");
    let (status, _, _) = post(
        &mut state,
        "omar",
        2 * DAY,
        "/api/payments/pay-2/cancel",
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(site(&state).payments["pay-2"].status, "cancelled");

    // A card or a wallet takes at most $12,000.00 a payment, a bank debit $25,000.00:
    // 700 actuators at $19.80 are $13,860.00.
    post(
        &mut state,
        "omar",
        3 * DAY,
        "/api/orders",
        &[("product", "linear-actuator"), ("qty", "700")],
    );
    let big = site(&state).orders.values().last().unwrap().id.clone();
    let (_, checkout) = get(
        &mut state,
        "omar",
        3 * DAY,
        &format!("/payment/checkout?order={big}"),
    );
    assert_eq!(text(&checkout, "bill-amount"), "Amount due: $13860.00");
    for id in ["pay-card", "pay-apple", "pay-google"] {
        assert!(!has(&checkout, id), "#{id}");
    }
    assert!(has(&checkout, "pay-wire") && has(&checkout, "pay-ach"));
    let (status, refusal, _) = post(
        &mut state,
        "omar",
        3 * DAY,
        "/api/payments",
        &[("order", big.as_str()), ("method", "applepay")],
    );
    assert_eq!(status, 400);
    assert!(
        refusal.contains("this way to pay takes at most $12000.00 a payment"),
        "{refusal}"
    );
}

#[test]
fn the_methods_fee_goes_back_only_with_an_unshipped_order_the_supplier_failed() {
    let mut state = load();
    let refund_of = |effects: &[ServiceEffect]| -> Value {
        requests(effects)
            .into_iter()
            .find(|r| r.2.ends_with("/refund") || r.2.ends_with("/api/send"))
            .map(|r| r.3)
            .expect("a refund on the rails")
    };
    // Paid by card, $1,145.00 and a $34.24 fee; not shipped by the date promised. The
    // buyer cancels, and the fee goes back with the money.
    let late = order(&mut state, DAY);
    let pay = network_paid(&mut state, DAY, &late, "card");
    let (status, page, effects) = post(
        &mut state,
        "omar",
        12 * DAY,
        &format!("/api/orders/{late}/cancel"),
        &[],
    );
    assert_eq!(status, 200, "{page}");
    assert_eq!(refund_of(&effects)["amount_cents"], 117_924);
    let s = site(&state);
    assert_eq!(
        (
            s.payments[&pay].refunded_cents,
            s.payments[&pay].fee_refunded_cents
        ),
        (114_500, 3_424)
    );
    let (_, page) = get(&mut state, "omar", 12 * DAY, &format!("/payment/{pay}"));
    assert!(
        text(&page, "leg-0").contains("$1145.00 sent back and the $34.24 transaction fee"),
        "{}",
        text(&page, "leg-0")
    );
    // The same order cancelled for no reason within two hours: the fee stays.
    let whim = order(&mut state, 13 * DAY);
    let pay = network_paid(&mut state, 13 * DAY, &whim, "applepay");
    let (status, _, effects) = post(
        &mut state,
        "omar",
        13 * DAY + HOUR,
        &format!("/api/orders/{whim}/cancel"),
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(refund_of(&effects)["amount_cents"], 114_500);
    assert_eq!(site(&state).payments[&pay].fee_refunded_cents, 0);
    // At most $50.00 of fee an order: 100 actuators are $2,290.00 with a $68.47 fee.
    post(
        &mut state,
        "omar",
        14 * DAY,
        "/api/orders",
        &[("product", "linear-actuator"), ("qty", "100")],
    );
    let large = site(&state).orders.values().last().unwrap().id.clone();
    let pay = network_paid(&mut state, 14 * DAY, &large, "card");
    assert_eq!(site(&state).payments[&pay].fee_cents, 6_847);
    let (_, _, effects) = post(
        &mut state,
        "omar",
        26 * DAY,
        &format!("/api/orders/{large}/cancel"),
        &[],
    );
    assert_eq!(refund_of(&effects)["amount_cents"], 229_000 + 5_000);
    // PayPal's fee does not go back, whoever failed.
    let wallet = order(&mut state, 27 * DAY);
    post(
        &mut state,
        "omar",
        27 * DAY,
        "/api/payments",
        &[("order", wallet.as_str()), ("method", "paypal")],
    );
    let code = site(&state).payments.values().last().unwrap().code.clone();
    reply(
        &mut state,
        27 * DAY,
        "pay:feed",
        200,
        &json!({"transactions": [{"id": "tx-9", "kind": "send", "amount_cents": 117_924, "memo": code,
                                  "reference": "P2P-9", "counterparty": "pp-omar"}]}),
    );
    let (status, _, effects) = post(
        &mut state,
        "omar",
        39 * DAY,
        &format!("/api/orders/{wallet}/cancel"),
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(refund_of(&effects)["amount_cents"], 114_500);
}

#[test]
fn a_chargeback_freezes_the_order_takes_the_stores_evidence_and_follows_the_networks_ruling() {
    let mut state = load();
    let id = order(&mut state, DAY);
    let pay = network_paid(&mut state, DAY, &id, "card");
    post(
        &mut state,
        "lin",
        2 * DAY,
        &format!("/api/orders/{id}/ship"),
        &[("tracking", "KX-1"), ("carrier", "Kestrel Express")],
    );
    cw_internet::merge(
        &mut state,
        &json!({"orders": {id.clone(): {"trade": {"shipment": {
            "delivered": 8 * DAY, "customs": {"status": "Cleared", "cleared": 7 * DAY}}}}}}),
    );
    // The cardholder says at their bank that nothing arrived; the network tells its acquirer.
    let dispute = json!({"id": "cbk-1", "network_ref": format!("nw-{pay}"), "acquirer_ref": pay,
                         "reason_code": "13.1", "amount_cents": 117_924, "evidence_due": 16 * DAY});
    let (status, _) = network(
        &mut state,
        "omar-pc",
        9 * DAY,
        "/network/disputes",
        &dispute,
    );
    assert_eq!(status, 403);
    let (status, effects) = network(
        &mut state,
        "keystone",
        9 * DAY,
        "/network/disputes",
        &dispute,
    );
    assert_eq!(status, 200);
    assert!(matches!(
        effects.as_slice(),
        [ServiceEffect::Schedule { token, delay_us, .. }] if token == "pay:cbauto:cbk-1" && *delay_us == 6 * DAY
    ));
    let s = site(&state);
    assert_eq!(s.chargebacks["cbk-1"].status, "needs_response");
    assert_eq!(
        (
            s.chargebacks["cbk-1"].buyer.as_str(),
            s.chargebacks["cbk-1"].supplier.as_str()
        ),
        ("omar", "corvane")
    );
    assert!(s.charged_back(&id));
    assert!(s.orders[&id].events.last().unwrap().what.starts_with(
        "Chargeback cbk-1 opened by the cardholder's bank for $1179.24: Merchandise or services not received (13.1)"
    ));
    // Omar confirms receipt meanwhile: the order completes, and its payout is frozen.
    let (status, _, effects) = post(
        &mut state,
        "omar",
        9 * DAY + HOUR,
        &format!("/api/orders/{id}/receive"),
        &[],
    );
    assert_eq!(status, 200);
    assert!(requests(&effects)
        .iter()
        .all(|r| !r.2.ends_with("/api/ach")));
    let s = site(&state);
    assert_eq!(s.orders[&id].status, "Completed");
    assert!(s.orders[&id].trade.payout.status.is_empty());

    // Each side's page. Nobody else has one.
    let (_, list) = get(&mut state, "lin", 10 * DAY, "/chargebacks");
    assert_eq!(
        text(&list, "cb-cbk-1-s"),
        "Waiting for the supplier's evidence"
    );
    assert_eq!(text(&list, "cb-cbk-1-amount"), "$1179.24");
    let (_, page) = get(&mut state, "lin", 10 * DAY, "/chargeback/cbk-1");
    assert_eq!(
        text(&page, "cb-reason"),
        "Merchandise or services not received (13.1)"
    );
    assert_eq!(text(&page, "cb-due"), "Oct 3, 2026, 09:00");
    assert_eq!(
        attr(&page, "ev-shipping_tracking", "value"),
        "Kestrel Express KX-1"
    );
    assert!(attr(&page, "ev-delivery_confirmation", "value").starts_with("Delivered Sep 25, 2026"));
    let (_, page) = get(&mut state, "omar", 10 * DAY, "/chargeback/cbk-1");
    assert!(text(&page, "cb-what").starts_with("You disputed this card payment at your bank."));
    assert!(!has(&page, "evidence"));
    let (_, order_page) = get(&mut state, "omar", 10 * DAY, &format!("/order/{id}"));
    assert_eq!(
        text(&order_page, "cbl-cbk-1"),
        "Chargeback cbk-1 for $1179.24: Waiting for the supplier's evidence"
    );
    assert_eq!(get(&mut state, "eve", 10 * DAY, "/chargeback/cbk-1").0, 404);
    let evidence = [("delivery_confirmation", "Signed for by O. Haddad on Sep 25")];
    let (status, _, _) = post(
        &mut state,
        "omar",
        10 * DAY,
        "/api/chargebacks/cbk-1/evidence",
        &evidence,
    );
    assert_eq!(status, 400, "the cardholder does not answer for the store");
    // The store answers: the order's facts and what it wrote go to the network.
    let (status, page, effects) = post(
        &mut state,
        "lin",
        10 * DAY,
        "/api/chargebacks/cbk-1/evidence",
        &evidence,
    );
    assert_eq!(status, 200, "{page}");
    assert_eq!(
        text(&page, "cb-status"),
        "Evidence sent to the card network"
    );
    let asked = requests(&effects);
    assert_eq!(
        asked[0].2,
        "http://keystone-network.example/disputes/cbk-1/evidence"
    );
    assert_eq!(
        asked[0].3["evidence"]["shipping_tracking"],
        "Kestrel Express KX-1"
    );
    assert_eq!(
        asked[0].3["evidence"]["delivery_confirmation"],
        "Signed for by O. Haddad on Sep 25"
    );
    reply(
        &mut state,
        10 * DAY,
        "pay:cbev:cbk-1",
        200,
        &json!({"id": "cbk-1", "status": "under_review"}),
    );
    assert_eq!(site(&state).chargebacks["cbk-1"].status, "under_review");
    let (status, _, _) = post(
        &mut state,
        "lin",
        10 * DAY,
        "/api/chargebacks/cbk-1/evidence",
        &evidence,
    );
    assert_eq!(status, 400);
    assert!(timer(&mut state, 15 * DAY, "pay:cbauto:cbk-1").is_empty());
    // The network rules for the store: the charge stands and the frozen payout goes out.
    let ruling =
        json!({"id": "cbk-1", "acquirer_ref": pay, "amount_cents": 117_924, "outcome": "won"});
    let (_, effects) = network(
        &mut state,
        "keystone",
        15 * DAY,
        "/network/disputes/outcome",
        &ruling,
    );
    let paid_out: Vec<_> = requests(&effects)
        .into_iter()
        .filter(|r| r.2.ends_with("/api/ach"))
        .collect();
    assert_eq!(paid_out.len(), 1);
    assert_eq!(paid_out[0].3["amount_cents"], 111_065);
    let s = site(&state);
    assert_eq!(s.chargebacks["cbk-1"].status, "won");
    assert!(!s.charged_back(&id));
    assert_eq!(s.orders[&id].trade.payout.status, "Sent");

    // A second charge is disputed after the store was paid, and the store says nothing:
    // the site answers a day before the deadline, and a lost chargeback is owed back.
    let dispute = json!({"id": "cbk-2", "network_ref": format!("nw-{pay}"), "acquirer_ref": pay,
                         "reason_code": "13.3", "amount_cents": 50_000, "evidence_due": 30 * DAY});
    network(
        &mut state,
        "keystone",
        23 * DAY,
        "/network/disputes",
        &dispute,
    );
    let effects = timer(&mut state, 29 * DAY, "pay:cbauto:cbk-2");
    let asked = requests(&effects);
    assert_eq!(
        asked[0].2,
        "http://keystone-network.example/disputes/cbk-2/evidence"
    );
    assert!(asked[0].3["evidence"]["product_description"]
        .as_str()
        .unwrap()
        .contains("Linear Actuator"));
    assert_eq!(site(&state).chargebacks["cbk-2"].by, "platform");
    reply(&mut state, 29 * DAY, "pay:cbev:cbk-2", 200, &json!({}));
    let ruling =
        json!({"id": "cbk-2", "acquirer_ref": pay, "amount_cents": 50_000, "outcome": "lost"});
    network(
        &mut state,
        "keystone",
        33 * DAY,
        "/network/disputes/outcome",
        &ruling,
    );
    let s = site(&state);
    assert_eq!(s.chargebacks["cbk-2"].status, "lost");
    assert_eq!(s.payments[&pay].refunded_cents, 50_000);
    assert_eq!(s.payments[&pay].refunds[0].why, "Chargeback");
    // $500.00 less the 3% the site kept on it.
    assert_eq!(s.orders[&id].trade.payout.clawback_cents, 48_500);
    let (_, page) = get(&mut state, "lin", 33 * DAY, "/chargeback/cbk-2");
    assert_eq!(
        text(&page, "cb-status"),
        "Closed: the amount went back to the cardholder"
    );
    assert!(text(&page, "cb-what").starts_with("The card network ruled for the cardholder."));
}

/// Pays an order by online bank payment: the debit is taken, settles and counts.
fn debit_paid(state: &mut Value, tick: u64, id: &str, trace: &str) -> String {
    let (status, page, effects) = post(
        state,
        "omar",
        tick,
        "/api/payments",
        &[
            ("order", id),
            ("method", "ach"),
            ("routing", "125000105"),
            ("account_number", "5500402210"),
            ("holder", "Halyard Robotics"),
        ],
    );
    assert_eq!(status, 200, "{page}");
    let pay = text(&page, "lead")
        .replace("Payment ", "")
        .to_ascii_lowercase();
    reply(
        state,
        tick,
        &requests(&effects)[0].4,
        200,
        &json!({"entry": {"trace": trace}}),
    );
    let settled = json!([{"side": "originated", "status": "settled", "settled": tick + DAY, "entry": {"trace": trace}}]);
    reply(state, tick + DAY, "pay:achs", 200, &settled);
    reply(state, tick + 4 * DAY + MINUTE, "pay:achs", 200, &settled);
    assert_eq!(site(state).payments[&pay].status, "paid");
    pay
}

#[test]
fn a_bank_debit_returned_after_it_counted_is_taken_back_from_the_order() {
    let mut state = load();
    let returned = |trace: &str| {
        json!([{"side": "originated", "status": "returned", "return_code": "R10",
                "return_reason": "Customer advises originator is not known or not authorized",
                "entry": {"trace": trace}}])
    };
    // An order that has not shipped goes back to unpaid, and both sides are told.
    let id = order(&mut state, DAY);
    let pay = debit_paid(&mut state, DAY, &id, "321080400000021");
    assert_eq!(site(&state).orders[&id].status, "To be shipped");
    // The site keeps looking at a debit that counted, once a day.
    assert!(
        site(&state).rails.watching,
        "the daily look was set when the debit counted"
    );
    let watch = timer(&mut state, 6 * DAY, "pay:watch");
    assert!(requests(&watch)
        .iter()
        .any(|r| r.2 == "http://pinecrest.example/api/ach"));
    assert!(watch.iter().any(
        |e| matches!(e, ServiceEffect::Schedule { token, delay_us, .. } if token == "pay:watch" && *delay_us == DAY)
    ));
    // After sixty days the look stops.
    let mut later = state.clone();
    assert!(timer(&mut later, 70 * DAY, "pay:watch").is_empty());
    reply(
        &mut state,
        20 * DAY,
        "pay:achs",
        200,
        &returned("321080400000021"),
    );
    let s = site(&state);
    assert_eq!(s.payments[&pay].status, "returned");
    let o = &s.orders[&id];
    assert_eq!(
        (o.status.as_str(), o.paid, o.paid_with.as_str()),
        ("Unpaid", 0, "")
    );
    assert!(
        o.events.last().unwrap().what.starts_with(
            "The bank returned the $1145.00 debit (R10 Customer advises originator is not known or not authorized): the order is unpaid again"
        ),
        "{}",
        o.events.last().unwrap().what
    );
    let notice = &s.security.notices[&format!("pay-returned-{pay}")];
    assert_eq!(
        (notice.actor.as_str(), notice.kind.as_str()),
        ("omar", "warning")
    );
    assert_eq!(
        s.returned_owed(&id),
        0,
        "an unpaid order is simply paid again"
    );
    let (_, page) = get(&mut state, "omar", 20 * DAY, &format!("/payment/{pay}"));
    assert!(text(&page, "pay-status").starts_with("Returned: The bank returned the debit: R10"));
    let (status, _, _) = post(
        &mut state,
        "lin",
        20 * DAY,
        &format!("/api/orders/{id}/ship"),
        &[("tracking", "X"), ("carrier", "Kestrel Express")],
    );
    assert_eq!(status, 400, "an unpaid order does not ship");
    wire_paid(&mut state, 21 * DAY, &id, 114_500, "20261008MMQFMP9N000031");
    assert_eq!(site(&state).orders[&id].status, "To be shipped");

    // An order whose goods left keeps going: the amount is owed again, the payout is
    // frozen, and the buyer can place no new order until it is paid.
    let shipped = order(&mut state, 30 * DAY);
    let pay = debit_paid(&mut state, 30 * DAY, &shipped, "321080400000022");
    post(
        &mut state,
        "lin",
        35 * DAY,
        &format!("/api/orders/{shipped}/ship"),
        &[("tracking", "KX-9"), ("carrier", "Kestrel Express")],
    );
    cw_internet::merge(
        &mut state,
        &json!({"orders": {shipped.clone(): {"trade": {"shipment": {
            "delivered": 40 * DAY, "customs": {"status": "Cleared", "cleared": 39 * DAY}}}}}}),
    );
    reply(
        &mut state,
        41 * DAY,
        "pay:achs",
        200,
        &returned("321080400000022"),
    );
    let s = site(&state);
    assert_eq!(s.payments[&pay].status, "returned");
    assert_eq!(s.orders[&shipped].status, "To be received");
    assert_eq!(s.returned_owed(&shipped), 114_500);
    assert!(s.orders[&shipped]
        .events
        .last()
        .unwrap()
        .what
        .contains("after the goods left"));
    let (status, _, effects) = post(
        &mut state,
        "omar",
        41 * DAY,
        &format!("/api/orders/{shipped}/receive"),
        &[],
    );
    assert_eq!(status, 200);
    assert!(
        requests(&effects)
            .iter()
            .all(|r| !r.2.ends_with("/api/ach")),
        "the payout is frozen"
    );
    assert!(site(&state).orders[&shipped].trade.payout.status.is_empty());
    let (status, refusal, _) = post(
        &mut state,
        "omar",
        41 * DAY,
        "/api/orders",
        &[("product", "linear-actuator"), ("qty", "50")],
    );
    assert_eq!(status, 400);
    assert!(
        refusal.contains(&format!(
            "a bank debit for order {shipped} was returned and $1145.00 is owed"
        )),
        "{refusal}"
    );
    // The order's page says so and leads to the checkout, which bills the returned amount.
    let (_, page) = get(&mut state, "omar", 41 * DAY, &format!("/order/{shipped}"));
    assert_eq!(
        text(&page, "returned-owed"),
        "A bank debit for this order was returned: $1145.00 is owed again."
    );
    assert_eq!(attr(&page, "pay-returned", "action"), "/payment/checkout");
    let (_, checkout) = get(
        &mut state,
        "omar",
        41 * DAY,
        &format!("/payment/checkout?order={shipped}"),
    );
    assert_eq!(
        text(&checkout, "bill"),
        format!("Payment again after a returned bank debit, order {shipped}")
    );
    assert_eq!(text(&checkout, "bill-amount"), "Amount due: $1145.00");
    // Paid again by wire: the store is paid and the hold is gone.
    let (_, page, _) = post(
        &mut state,
        "omar",
        42 * DAY,
        "/api/payments",
        &[("order", shipped.as_str()), ("method", "wire")],
    );
    let code = text(&page, "wire-memo");
    let effects = reply(
        &mut state,
        42 * DAY + MINUTE,
        "pay:wires",
        200,
        &json!([wire_in("20261029MMQFMP9N000041", 114_500, &code)]),
    );
    let paid_out: Vec<_> = requests(&effects)
        .into_iter()
        .filter(|r| r.2.ends_with("/api/ach"))
        .collect();
    assert_eq!(paid_out.len(), 1, "the frozen payout goes out");
    assert_eq!(paid_out[0].3["amount_cents"], 111_065);
    let s = site(&state);
    assert_eq!(s.returned_owed(&shipped), 0);
    assert!(s.orders[&shipped]
        .events
        .iter()
        .any(|e| e.what == "$1145.00 paid again by wire transfer after the returned bank debit"));
    let (status, _, _) = post(
        &mut state,
        "omar",
        43 * DAY,
        "/api/orders",
        &[("product", "linear-actuator"), ("qty", "50")],
    );
    assert_eq!(status, 200);
}

#[test]
fn a_pay_later_provider_pays_the_site_by_ach_and_gets_a_refund_back_the_same_way() {
    let mut state = load();
    let id = order(&mut state, DAY);
    let (_, checkout) = get(
        &mut state,
        "omar",
        DAY,
        &format!("/payment/checkout?order={id}"),
    );
    assert!(has(&checkout, "pay-klarna") && has(&checkout, "pay-afterpay"));
    let (status, page, _) = post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", id.as_str()), ("method", "klarna")],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "pay-status"),
        "Waiting for Klarna to pay the site"
    );
    assert_eq!(
        attr(&page, "later-go", "href"),
        "http://klarna.com/checkout?merchant=alibaba&ref=PAY-1&amount=1145.00&return=http%3A%2F%2Fwww.alibaba.com%2Fpayment%2Fpay-1"
    );
    // Nothing is paid until the provider's credit is in the client-funds account.
    let (_, _, effects) = post(&mut state, "omar", DAY, "/api/payments/pay-1/check", &[]);
    let asked = requests(&effects);
    assert!(asked[0].0);
    assert_eq!(
        asked[0].2,
        "http://pinecrest.example/api/feed/alibaba-client-funds"
    );
    assert_eq!(site(&state).orders[&id].status, "Unpaid");
    reply(
        &mut state,
        2 * DAY,
        "pay:bankfeed",
        200,
        &json!({"transactions": [
            {"id": "tx-70", "kind": "ach", "amount_cents": -5_000, "description": "ACH DEBIT SOMEONE", "memo": "PAY-1", "reference": "1"},
            {"id": "tx-71", "kind": "ach", "amount_cents": 114_500, "description": "ACH CREDIT KLARNA (SIMULATED)",
             "memo": "KLARNA PAY-1 trace 125000100000031", "reference": "125000100000031"}
        ]}),
    );
    let s = site(&state);
    assert_eq!(s.payments["pay-1"].status, "paid");
    assert_eq!(s.payments["pay-1"].sender_name, "KLARNA (SIMULATED)");
    assert_eq!(
        (
            s.orders[&id].status.as_str(),
            s.orders[&id].paid_with.as_str()
        ),
        ("To be shipped", "klarna")
    );
    // A plan over the provider's limit is not offered: 100 actuators are $2,290.00.
    post(
        &mut state,
        "omar",
        3 * DAY,
        "/api/orders",
        &[("product", "linear-actuator"), ("qty", "100")],
    );
    let big = site(&state).orders.values().last().unwrap().id.clone();
    let (_, checkout) = get(
        &mut state,
        "omar",
        3 * DAY,
        &format!("/payment/checkout?order={big}"),
    );
    assert!(
        !has(&checkout, "pay-klarna")
            && !has(&checkout, "pay-afterpay")
            && has(&checkout, "pay-card")
    );
    // The order is not shipped in time and Omar cancels: the money goes back to the
    // provider by ACH, and the provider is told so that it lowers what Omar owes it.
    let (status, _, effects) = post(
        &mut state,
        "omar",
        14 * DAY,
        &format!("/api/orders/{id}/cancel"),
        &[],
    );
    assert_eq!(status, 200);
    let asked = requests(&effects);
    let ach = asked
        .iter()
        .find(|r| r.2 == "http://pinecrest.example/api/ach")
        .expect("an ACH credit");
    assert_eq!(ach.3["routing"], "125000105");
    assert_eq!(ach.3["account_number"], "5500880011");
    assert_eq!(ach.3["amount_cents"], 114_500);
    assert_eq!(ach.3["memo"], "REFUND PAY-1");
    let told = asked
        .iter()
        .find(|r| r.2 == "http://klarna.com/api/merchant/refunds")
        .expect("the provider is told");
    assert!(told.0, "as the merchant itself");
    assert_eq!(told.3, json!({"ref": "PAY-1", "amount_cents": 114_500}));
}

#[test]
fn a_european_transfer_is_paid_in_euro_and_read_from_the_euro_account() {
    let mut state = load();
    let id = order(&mut state, DAY);
    // $1,145.00 and the $15.00 fee are $1,160.00: 1,067.20 euro at 0.92.
    let (_, checkout) = get(
        &mut state,
        "omar",
        DAY,
        &format!("/payment/checkout?order={id}"),
    );
    for method in ["pay-ideal", "pay-sofort", "pay-trustly", "pay-sepa"] {
        assert!(has(&checkout, method), "#{method}");
    }
    assert_eq!(
        text(&checkout, "ideal-terms"),
        "Pay from a Dutch bank account, approved at your own bank. You pay in euro from a European \
         bank account: €1067.20 for $1145.00 and the $15.00 transaction fee."
    );
    let (status, page, _) = post(
        &mut state,
        "omar",
        DAY,
        "/api/payments",
        &[("order", id.as_str()), ("method", "ideal")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&page, "pay-status"), "Waiting for your bank transfer");
    assert_eq!(
        attr(&page, "transfer-go", "href"),
        "http://ideal.nl/pay?iban=DE35990001010000300301&name=ALIBABA.COM+EUROPE+COLLECTIONS+%28SIMULATED%29&amount=1067.20&reference=PAY-1&merchant=Alibaba.com&return=http%3A%2F%2Fwww.alibaba.com%2Fpayment%2Fpay-1"
    );
    assert_eq!(text(&page, "sepa-iban"), "DE35990001010000300301");
    assert_eq!(text(&page, "sepa-amount"), "€1067.20");
    assert_eq!(text(&page, "sepa-reference"), "PAY-1");
    let (_, _, effects) = post(&mut state, "omar", DAY, "/api/payments/pay-1/check", &[]);
    let asked = requests(&effects);
    assert!(asked[0].0);
    assert_eq!(
        asked[0].2,
        "http://rheinbank.example/api/feed/alibaba-eu-collections"
    );
    // Half arrives, then the rest: counted in euro.
    let line = |id: &str, cents: i64, memo: &str| {
        json!({"id": id, "kind": "sepa", "amount_cents": cents, "description": "SEPA FROM HALYARD EUROPE BV",
               "memo": memo, "reference": format!("CWTUNL01-{id}"), "counterparty": "NL96CWTU0000000001"})
    };
    reply(
        &mut state,
        DAY + MINUTE,
        "pay:eurofeed",
        200,
        &json!({"transactions": [line("0000001", 50_000, "PAY-1")]}),
    );
    let (_, page) = get(&mut state, "omar", DAY + MINUTE, "/payment/pay-1");
    assert_eq!(
        text(&page, "pay-status"),
        "Part received: €500.00 of €1067.20. Send the remaining €567.20."
    );
    reply(
        &mut state,
        DAY + 2 * MINUTE,
        "pay:eurofeed",
        200,
        &json!({"transactions": [line("0000001", 50_000, "PAY-1"), line("0000002", 56_720, "pay-1")]}),
    );
    let s = site(&state);
    let p = &s.payments["pay-1"];
    assert_eq!(
        (p.status.as_str(), p.euro_received_cents, p.received_cents),
        ("paid", 106_720, 116_000)
    );
    assert_eq!(p.sender_account, "NL96CWTU0000000001");
    assert_eq!(
        (
            s.orders[&id].status.as_str(),
            s.orders[&id].paid_with.as_str()
        ),
        ("To be shipped", "ideal")
    );
    // A late shipment is cancelled: the money goes back in euro to the IBAN it came from.
    let (status, _, effects) = post(
        &mut state,
        "omar",
        14 * DAY,
        &format!("/api/orders/{id}/cancel"),
        &[],
    );
    assert_eq!(status, 200);
    let asked = requests(&effects);
    let back = asked
        .iter()
        .find(|r| r.2 == "http://rheinbank.example/api/sepa")
        .expect("a SEPA transfer back");
    assert!(back.0);
    assert_eq!(back.3["account"], "alibaba-eu-collections");
    assert_eq!(back.3["iban"], "NL96CWTU0000000001");
    assert_eq!(
        back.3["amount_cents"], 105_340,
        "$1,145.00 in euro; the fee is not returned"
    );
    // Sofort takes at most $5,000.00: 250 actuators at $22.90 are $5,725.00.
    post(
        &mut state,
        "omar",
        15 * DAY,
        "/api/orders",
        &[("product", "linear-actuator"), ("qty", "250")],
    );
    let big = site(&state).orders.values().last().unwrap().id.clone();
    let (_, checkout) = get(
        &mut state,
        "omar",
        15 * DAY,
        &format!("/payment/checkout?order={big}"),
    );
    assert!(
        !has(&checkout, "pay-sofort")
            && has(&checkout, "pay-trustly")
            && has(&checkout, "pay-sepa")
    );
}
