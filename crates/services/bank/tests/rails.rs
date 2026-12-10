//! A bank on the rails, with the operator and the card network played by hand: an ACH
//! credit waits for its cut-off as a hold, settles, and a received debit the account cannot
//! cover is returned R01 with a fee; a wire leaves at once and is final; a card is held,
//! cleared and disputed; and a month's statement downloads as CSV and as text.
use cw_finance_rails::{time, AchDelivery, AchEntry, AuthRequest, Clearing, Dispute};
use cw_protocol::{HttpRequest, HttpResponse, ServiceDefinition};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_bank::BankService;
use serde_json::{json, Value};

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
        {"id": "fed", "kind": "clearing", "node": "fed", "domains": ["fed.example"]},
        {"id": "net", "kind": "cardnet", "node": "net", "domains": ["net.example"]}
    ]))
    .unwrap()
}
fn seed() -> Value {
    json!({"brand": "Northwind", "routing_number": "125000105", "bin": "414720",
        "accounts": {
            "biz": {"id": "biz", "owner": "omar", "kind": "checking", "name": "Operating", "holder": "HALYARD ROBOTICS", "number": "5500402210", "balance_cents": 1_000_000, "ach_origination": true},
            "low": {"id": "low", "owner": "casey", "kind": "checking", "name": "Low", "number": "5500000001", "balance_cents": 5_000},
            "cc": {"id": "cc", "owner": "casey", "kind": "credit", "name": "Card", "balance_cents": 0, "limit_cents": 100_000}},
        "cards": {"card-1": {"id": "card-1", "pan": "4147 2000 0000 3311", "account": "cc", "holder": "CASEY", "expiry": "09/29", "cvc": "321"}}})
}
fn post(
    state: &mut Value,
    c: &ServiceContext,
    path: &str,
    body: Value,
) -> (HttpResponse, Vec<ServiceEffect>) {
    let mut r = HttpRequest::get(format!("http://nw.example{path}"));
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(&body).unwrap();
    let t = BankService.handle_with_effects(state, c, &r).unwrap();
    (t.response, t.effects)
}
fn timer(state: &mut Value, token: &str, tick: u64) -> Vec<ServiceEffect> {
    BankService
        .on_effect(
            state,
            &ctx("omar", "nw", tick),
            token,
            &ServiceEffectResult::Timer { data: Value::Null },
        )
        .unwrap()
}

#[test]
fn ach_waits_for_its_cutoff_settles_and_returns() {
    let mut s = BankService
        .initialize_in(seed(), &ctx("", "", 0), &world())
        .unwrap();
    assert_eq!(s["operator"]["host"], "fed.example");
    // Thursday 09:00: a $2,500 credit waits for the 10:00 cut-off as a hold.
    let (r, effects) = post(
        &mut s,
        &ctx("omar", "omar-win", 0),
        "/api/ach",
        json!({"account": "biz", "routing": "321080408", "account_number": "6600015521", "name": "Bob", "amount": "2,500", "memo": "INV-9"}),
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(s["accounts"]["biz"]["available_cents"], 750_000);
    assert_eq!(s["accounts"]["biz"]["balance_cents"], 1_000_000);
    let [ServiceEffect::Schedule {
        delay_us, token, ..
    }] = effects.as_slice()
    else {
        panic!("{effects:?}")
    };
    assert_eq!(*delay_us, time::tick_at(0, 600));
    // A typo in the routing number is refused at the form.
    let (r, _) = post(
        &mut s,
        &ctx("omar", "omar-win", 0),
        "/api/ach",
        json!({"account": "biz", "routing": "321080409", "account_number": "1", "name": "X", "amount": "1"}),
    );
    assert_eq!(r.status, 400);
    let effects = timer(&mut s, token, time::tick_at(0, 600));
    let [ServiceEffect::Http { request, .. }] = effects.as_slice() else {
        panic!()
    };
    assert_eq!(request.url, "http://fed.example/ach/files");
    let file: Value = serde_json::from_slice(&request.body).unwrap();
    let trace = file["entries"][0]["trace"].as_str().unwrap().to_owned();
    assert_eq!(&trace[..8], "12500010");
    assert_eq!(file["entries"][0]["company_name"], "HALYARD ROBOTICS");
    // Only the operator's node may deliver; Friday 08:30 it settles.
    let d = AchDelivery {
        window: "w".into(),
        settlement_date: "2026-09-18".into(),
        settled: vec![trace.clone()],
        ..Default::default()
    };
    let (r, _) = post(
        &mut s,
        &ctx("omar", "omar-win", 1),
        "/network/ach",
        serde_json::to_value(&d).unwrap(),
    );
    assert_eq!(r.status, 403);
    let friday = time::tick_at(1, 510);
    post(
        &mut s,
        &ctx("omar", "fed", friday),
        "/network/ach",
        serde_json::to_value(&d).unwrap(),
    );
    assert_eq!(s["accounts"]["biz"]["balance_cents"], 750_000);
    assert_eq!(s["accounts"]["biz"]["available_cents"], 750_000);
    assert_eq!(s["ach"]["ach-1"]["status"], "settled");
    // A received $100 debit against a $50 account comes back R01, with a fee.
    let debit = AchEntry {
        trace: "321080400000001".into(),
        direction: "debit".into(),
        amount_cents: 10_000,
        company_name: "GYM".into(),
        description: "DUES".into(),
        origin_routing: "321080408".into(),
        origin_account: "9".into(),
        receiver_routing: "125000105".into(),
        receiver_account: "5500000001".into(),
        receiver_name: "Casey".into(),
        ..Default::default()
    };
    let d = AchDelivery {
        receive: vec![debit],
        ..Default::default()
    };
    let (r, effects) = post(
        &mut s,
        &ctx("omar", "fed", friday),
        "/network/ach",
        serde_json::to_value(&d).unwrap(),
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&r.body).unwrap()["returned"],
        1
    );
    assert_eq!(s["accounts"]["low"]["balance_cents"], 5_000 - 3_500);
    let ret = s["ach"]
        .as_object()
        .unwrap()
        .values()
        .find(|r| r["side"] == "return")
        .unwrap()
        .clone();
    assert_eq!(ret["entry"]["return_code"], "R01");
    assert_eq!(ret["entry"]["receiver_routing"], "321080408");
    assert!(matches!(
        effects.as_slice(),
        [ServiceEffect::Schedule { .. }]
    ));
    // The return of our own credit puts the money back.
    let back = AchEntry {
        trace: "321080400000002".into(),
        direction: "credit".into(),
        amount_cents: 250_000,
        return_of: trace,
        return_code: "R03".into(),
        ..Default::default()
    };
    post(
        &mut s,
        &ctx("omar", "fed", friday + 1),
        "/network/ach",
        serde_json::to_value(AchDelivery {
            receive: vec![back],
            ..Default::default()
        })
        .unwrap(),
    );
    assert_eq!(s["accounts"]["biz"]["balance_cents"], 1_000_000);
    assert_eq!(s["ach"]["ach-1"]["status"], "returned");
    assert_eq!(
        s["ach"]["ach-1"]["return_reason"],
        "No account / unable to locate account"
    );
    // The statement for September downloads.
    let csv = BankService
        .handle(
            &mut s,
            &ctx("omar", "m", friday),
            &HttpRequest::get("http://nw.example/statements/biz/2026-09.csv"),
        )
        .unwrap();
    assert_eq!(csv.header("content-type"), Some("text/csv; charset=utf-8"));
    let text = String::from_utf8(csv.body).unwrap();
    assert!(text.starts_with("Date,Description"), "{text}");
    assert!(text.contains("ACH RETURN R03 BOB"), "{text}");
    let txt = BankService
        .handle(
            &mut s,
            &ctx("omar", "m", friday),
            &HttpRequest::get("http://nw.example/statements/biz/2026-09.txt"),
        )
        .unwrap();
    assert!(String::from_utf8(txt.body)
        .unwrap()
        .contains("Account number  ****2210"));
}

#[test]
fn a_wire_is_immediate_and_final_and_a_card_is_held_cleared_and_disputed() {
    let mut s = BankService
        .initialize_in(seed(), &ctx("", "", 0), &world())
        .unwrap();
    let (r, effects) = post(
        &mut s,
        &ctx("omar", "omar-win", 0),
        "/api/wires",
        json!({"account": "biz", "routing": "321080408", "account_number": "7700", "name": "Pearl River", "amount": "1000", "memo": "PO 12"}),
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(
        s["accounts"]["biz"]["balance_cents"],
        1_000_000 - 100_000 - 2_500
    );
    assert!(matches!(effects.as_slice(), [ServiceEffect::Http { .. }]));
    // A Saturday wire waits for Monday 09:00.
    let saturday = time::tick_at(2, 600);
    let (_, effects) = post(
        &mut s,
        &ctx("omar", "omar-win", saturday),
        "/api/wires",
        json!({"account": "biz", "routing": "321080408", "account_number": "7700", "name": "Pearl River", "amount": "10"}),
    );
    let [ServiceEffect::Schedule { delay_us, .. }] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    assert_eq!(saturday + delay_us, time::tick_at(4, 540));

    let auth = AuthRequest {
        network_ref: "nw1".into(),
        pan: "4147200000003311".into(),
        expiry: "09/29".into(),
        cvc: "321".into(),
        amount_cents: 42_000,
        merchant: "Halyard".into(),
        ..Default::default()
    };
    let (r, _) = post(
        &mut s,
        &ctx("x", "net", 5),
        "/network/authorize",
        serde_json::to_value(&auth).unwrap(),
    );
    let a: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(a["approved"], true);
    assert_eq!(s["accounts"]["cc"]["available_cents"], 58_000);
    let mut over = auth.clone();
    over.network_ref = "nw2".into();
    over.amount_cents = 60_000;
    let (r, _) = post(
        &mut s,
        &ctx("x", "net", 6),
        "/network/authorize",
        serde_json::to_value(&over).unwrap(),
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&r.body).unwrap()["code"],
        "51"
    );
    let mut wrong = auth.clone();
    wrong.cvc = "999".into();
    let (r, _) = post(
        &mut s,
        &ctx("x", "net", 6),
        "/network/authorize",
        serde_json::to_value(&wrong).unwrap(),
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&r.body).unwrap()["code"],
        "N7"
    );
    let clr = vec![Clearing {
        network_ref: "nw1".into(),
        kind: "sale".into(),
        amount_cents: 42_000,
        ..Default::default()
    }];
    post(
        &mut s,
        &ctx("x", "net", 10),
        "/network/clear",
        serde_json::to_value(&clr).unwrap(),
    );
    assert_eq!(s["accounts"]["cc"]["balance_cents"], -42_000);
    assert_eq!(s["accounts"]["cc"]["available_cents"], 58_000);
    let tx = s["authorizations"]["auth-1"]["tx"]
        .as_str()
        .unwrap()
        .to_owned();
    // Casey disputes it: provisional credit now; the merchant's evidence wins, so it reverses.
    let (r, effects) = post(
        &mut s,
        &ctx("casey", "casey-pc", 20),
        "/api/disputes",
        json!({"tx": tx, "reason": "13.1"}),
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(s["accounts"]["cc"]["balance_cents"], 0);
    let [ServiceEffect::Http { request, .. }] = effects.as_slice() else {
        panic!()
    };
    assert_eq!(request.url, "http://net.example/disputes");
    let ruling = Dispute {
        id: "cbk-1".into(),
        issuer_ref: "cb-1".into(),
        outcome: "won".into(),
        ..Default::default()
    };
    post(
        &mut s,
        &ctx("x", "net", 30),
        "/network/disputes",
        serde_json::to_value(&ruling).unwrap(),
    );
    assert_eq!(s["disputes"]["cb-1"]["status"], "lost");
    assert_eq!(s["accounts"]["cc"]["balance_cents"], -42_000);
    // The dispute form is on a posted card purchase, and the move-money page renders.
    for path in [format!("/accounts/cc/transactions/{tx}"), "/moves".into()] {
        let page = BankService
            .handle(
                &mut s,
                &ctx("casey", "m", 40),
                &HttpRequest::get(format!("http://nw.example{path}")),
            )
            .unwrap();
        let html = String::from_utf8(page.body).unwrap();
        cw_service_common::html::validate_strict(&html).unwrap_or_else(|e| panic!("{path}: {e:?}"));
        if path.starts_with("/accounts") {
            assert!(html.contains("id=\"dispute-reason\""));
        }
    }
}

#[test]
fn a_payroll_file_is_one_offset_line_that_posts_when_its_entries_settle() {
    let mut s = BankService
        .initialize_in(seed(), &ctx("", "", 0), &world())
        .unwrap();
    let file = json!({"account": "biz", "description": "payroll", "entries": [
        {"routing": "125000105", "account_number": "5500000001", "name": "Casey", "amount_cents": 150_000},
        {"routing": "321080408", "account_number": "6600015521", "name": "Bob", "amount_cents": 90_000}]});
    let (r, effects) = post(&mut s, &ctx("omar", "omar-win", 0), "/api/ach/batch", file);
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let lines: Vec<&Value> = s["transactions"]
        .as_object()
        .unwrap()
        .values()
        .filter(|t| t["account"] == "biz")
        .collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["amount_cents"], -240_000);
    assert_eq!(lines[0]["merchant"], "ACH BATCH PAYROLL (2 ENTRIES)");
    assert_eq!(s["accounts"]["biz"]["available_cents"], 760_000);
    let [ServiceEffect::Schedule { token, .. }] = effects.as_slice() else {
        panic!()
    };
    let effects = timer(&mut s, token, time::tick_at(0, 600));
    let [ServiceEffect::Http { request, .. }] = effects.as_slice() else {
        panic!()
    };
    let file: Value = serde_json::from_slice(&request.body).unwrap();
    let traces: Vec<String> = file["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["trace"].as_str().unwrap().to_owned())
        .collect();
    let d = AchDelivery {
        settled: traces,
        ..Default::default()
    };
    post(
        &mut s,
        &ctx("x", "fed", time::tick_at(1, 510)),
        "/network/ach",
        serde_json::to_value(&d).unwrap(),
    );
    assert_eq!(s["accounts"]["biz"]["balance_cents"], 760_000);
    assert_eq!(s["accounts"]["biz"]["available_cents"], 760_000);
    // The batch reads as the person's own account only for its users.
    let (r, _) = post(
        &mut s,
        &ctx("mallory", "m", 0),
        "/api/ach/batch",
        json!({"account": "biz", "entries": [{"routing": "125000105", "account_number": "1234", "name": "M", "amount_cents": 1}]}),
    );
    assert_eq!(r.status, 403);
}

#[test]
fn a_service_originates_under_its_agreement_and_nothing_more() {
    let mut seed = seed();
    seed["originators"] = json!({"service:tube": {"account": "biz", "entry_limit_cents": 500_000}});
    let mut s = BankService
        .initialize_in(seed, &ctx("", "", 0), &world())
        .unwrap();
    let credit = |account: &str, amount: &str, direction: &str| {
        json!({"account": account, "direction": direction, "routing": "321080408",
               "account_number": "88004417", "name": "Lantern Media LLC", "amount": amount,
               "description": "PAYOUT"})
    };
    let tube = ctx("service:tube", "tube", 0);
    // Within the agreement: a credit from the named account, as its owner would send it.
    let (r, effects) = post(&mut s, &tube, "/api/ach", credit("biz", "1,234.50", ""));
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let id = serde_json::from_slice::<Value>(&r.body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(s["ach"][&id]["entry"]["company_name"], "HALYARD ROBOTICS");
    assert_eq!(s["accounts"]["biz"]["available_cents"], 1_000_000 - 123_450);
    assert!(matches!(
        effects.as_slice(),
        [ServiceEffect::Schedule { .. }]
    ));
    // The account defaults to the agreement's; another account, a debit, or an entry
    // over the limit is refused.
    let (r, _) = post(&mut s, &tube, "/api/ach", credit("", "1", ""));
    assert_eq!(r.status, 200);
    for (body, why) in [
        (credit("low", "1", ""), "another account"),
        (credit("biz", "1", "debit"), "a debit"),
        (credit("biz", "5,000.01", ""), "over the limit"),
    ] {
        let (r, _) = post(&mut s, &tube, "/api/ach", body);
        assert_eq!(r.status, 400, "{why}: {}", String::from_utf8_lossy(&r.body));
    }
    // No other route, and no other service.
    let (r, _) = post(
        &mut s,
        &tube,
        "/api/transfers",
        json!({"from": "biz", "to": "low", "amount_cents": 1}),
    );
    assert_eq!(r.status, 403);
    let (r, _) = post(
        &mut s,
        &ctx("service:other", "o", 0),
        "/api/ach",
        credit("biz", "1", ""),
    );
    assert_eq!(r.status, 403);
    let mut get = HttpRequest::get("http://nw.example/api/ach");
    get.method = "GET".into();
    let listed = BankService
        .handle_with_effects(&mut s, &tube, &get)
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&listed.response.body)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

fn with_agreement(agreement: Value) -> Value {
    let mut seed = seed();
    seed["originators"] = json!({ "service:alibaba": agreement });
    BankService
        .initialize_in(seed, &ctx("", "", 0), &world())
        .unwrap()
}
fn get(state: &mut Value, c: &ServiceContext, path: &str) -> (u16, Value) {
    let r = BankService
        .handle_with_effects(
            state,
            c,
            &HttpRequest::get(format!("http://nw.example{path}")),
        )
        .unwrap();
    assert!(r.effects.is_empty(), "a read has no effects");
    (
        r.response.status,
        serde_json::from_slice(&r.response.body).unwrap(),
    )
}
fn wire_out(account: Option<&str>, amount: &str) -> Value {
    let mut body = json!({"routing": "321080408", "account_number": "7700",
                          "name": "Pearl River Tooling", "amount": amount, "memo": "REFUND 88"});
    if let Some(account) = account {
        body["account"] = json!(account);
    }
    body
}

#[test]
fn an_agreement_without_the_new_terms_is_ach_only_as_before() {
    let mut s = with_agreement(json!({"account": "biz"}));
    assert!(
        s["originators"]["service:alibaba"].get("wires").is_none()
            && s["originators"]["service:alibaba"].get("reads").is_none()
            && s["originators"]["service:alibaba"].get("sends").is_none(),
        "a term nobody granted is not written"
    );
    let shop = ctx("service:alibaba", "alibaba", 0);
    let before = s.clone();
    for path in [
        "/api/feed/biz",
        "/api/wires",
        "/api/accounts/biz",
        "/api/accounts",
        "/send",
        "/moves",
    ] {
        let (status, body) = get(&mut s, &shop, path);
        assert_eq!(status, 403, "{path}: {body}");
    }
    for (path, body) in [
        ("/api/wires", wire_out(Some("biz"), "10")),
        (
            "/api/send",
            json!({"to": "5500000001", "amount_cents": 100}),
        ),
    ] {
        let (r, effects) = post(&mut s, &shop, path, body);
        assert_eq!(r.status, 403, "{path}");
        assert!(effects.is_empty());
    }
    assert_eq!(before, s, "a refused service changes nothing");
    // ACH is what the agreement always covered.
    let (r, effects) = post(
        &mut s,
        &shop,
        "/api/ach",
        json!({"routing": "321080408", "account_number": "88004417", "name": "Supplier",
               "amount": "10"}),
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert!(matches!(
        effects.as_slice(),
        [ServiceEffect::Schedule { .. }]
    ));
    let (status, listed) = get(&mut s, &shop, "/api/ach");
    assert_eq!((status, listed.as_array().unwrap().len()), (200, 1));
}

#[test]
fn a_service_reads_its_account_when_the_agreement_says_so() {
    let mut s = with_agreement(json!({"account": "biz", "reads": true}));
    let shop = ctx("service:alibaba", "alibaba", 0);
    // The same feed the account's owner reads.
    let (status, feed) = get(&mut s, &shop, "/api/feed/biz");
    assert_eq!(status, 200, "{feed}");
    let (_, owners) = get(&mut s, &ctx("omar", "omar-win", 0), "/api/feed/biz");
    assert_eq!(feed, owners);
    assert_eq!(feed["account"], "biz");
    assert_eq!(feed["balance_cents"], 1_000_000);
    let (status, account) = get(&mut s, &shop, "/api/accounts/biz");
    assert_eq!(status, 200);
    assert_eq!(account["number"], "5500402210");
    let (status, wires) = get(&mut s, &shop, "/api/wires");
    assert_eq!((status, wires), (200, json!([])));
    // Only that account, and reading is not paying.
    for path in ["/api/feed/low", "/api/accounts/low", "/api/accounts"] {
        let (status, body) = get(&mut s, &shop, path);
        assert_eq!(status, 403, "{path}: {body}");
    }
    let before = s.clone();
    for (path, body) in [
        ("/api/wires", wire_out(None, "10")),
        (
            "/api/send",
            json!({"to": "5500000001", "amount_cents": 100}),
        ),
    ] {
        let (r, _) = post(&mut s, &shop, path, body);
        assert_eq!(r.status, 403, "{path}");
    }
    assert_eq!(before, s);
}

#[test]
fn a_service_wires_and_pays_customers_under_its_agreement() {
    let mut s = with_agreement(json!({"account": "biz", "wires": true,
                                      "entry_limit_cents": 500_000}));
    let shop = ctx("service:alibaba", "alibaba", 0);
    // A wire leaves as the account's owner would send it, and its effect comes back.
    let (r, effects) = post(&mut s, &shop, "/api/wires", wire_out(None, "1,000"));
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let record: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(record["direction"], "out");
    assert_eq!(record["account"], "biz");
    assert_eq!(record["status"], "sent");
    assert_eq!(record["wire"]["sender_name"], "HALYARD ROBOTICS");
    assert_eq!(record["wire"]["memo"], "REFUND 88");
    let [ServiceEffect::Http { request, .. }] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    assert_eq!(request.url, "http://fed.example/wires");
    assert_eq!(
        s["accounts"]["biz"]["balance_cents"],
        1_000_000 - 100_000 - 2_500
    );
    // Naming the agreement's account is allowed; another account, or a wire over the
    // limit per entry, is refused and moves nothing.
    let (r, _) = post(&mut s, &shop, "/api/wires", wire_out(Some("biz"), "1"));
    assert_eq!(r.status, 200);
    let before = s.clone();
    for (body, why) in [
        (wire_out(Some("low"), "1"), "another account"),
        (wire_out(None, "5,000.01"), "over the limit"),
    ] {
        let (r, effects) = post(&mut s, &shop, "/api/wires", body);
        assert_eq!(r.status, 400, "{why}: {}", String::from_utf8_lossy(&r.body));
        assert!(effects.is_empty());
    }
    assert_eq!(before, s);
    // It sees its own wires and not a customer's.
    post(
        &mut s,
        &ctx("casey", "casey-pc", 0),
        "/api/wires",
        json!({"account": "low", "routing": "321080408", "account_number": "1", "name": "X",
               "amount": "1"}),
    );
    assert_eq!(s["wires"].as_object().unwrap().len(), 3);
    let (status, wires) = get(&mut s, &shop, "/api/wires");
    assert_eq!(status, 200);
    let wires = wires.as_array().unwrap();
    assert_eq!(wires.len(), 2);
    assert!(wires.iter().all(|w| w["account"] == "biz"));
    // A wire that came in is listed whole: who sent it, from where, and what for.
    let incoming = cw_finance_rails::Wire {
        reference: "3210WIRE-9".into(),
        imad: "20260917FED000009".into(),
        amount_cents: 480_000,
        sender_routing: "321080408".into(),
        sender_account: "88004417".into(),
        sender_name: "LANTERN MEDIA LLC".into(),
        receiver_routing: "125000105".into(),
        receiver_account: "5500402210".into(),
        receiver_name: "Halyard Robotics".into(),
        memo: "ORDER 88".into(),
        ..Default::default()
    };
    let (r, _) = post(
        &mut s,
        &ctx("x", "fed", 1),
        "/network/wire",
        serde_json::to_value(&incoming).unwrap(),
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let (_, wires) = get(&mut s, &shop, "/api/wires");
    let (_, owners) = get(&mut s, &ctx("omar", "omar-win", 1), "/api/wires");
    assert_eq!(wires, owners, "the service reads what the owner reads");
    let got = wires
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["direction"] == "in")
        .expect("the incoming wire is listed");
    assert_eq!(got["status"], "received", "{got}");
    assert_eq!(got["wire"]["sender_routing"], "321080408");
    assert_eq!(got["wire"]["sender_account"], "88004417");
    assert_eq!(got["wire"]["sender_name"], "LANTERN MEDIA LLC");
    assert_eq!(got["wire"]["memo"], "ORDER 88");
    assert_eq!(got["wire"]["imad"], "20260917FED000009");
    // Wires cover paying a customer of this bank too: both legs, one reference.
    let low = s["accounts"]["low"]["balance_cents"].as_i64().unwrap();
    let biz = s["accounts"]["biz"]["balance_cents"].as_i64().unwrap();
    let (r, effects) = post(
        &mut s,
        &shop,
        "/api/send",
        json!({"to": "5500000001", "amount": "12.34", "memo": "Refund order 88"}),
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert!(effects.is_empty(), "no network carries an on-us payment");
    assert_eq!(
        serde_json::from_slice::<Value>(&r.body).unwrap(),
        json!({"reference": "P2P-1", "from": "biz", "to": "low", "amount_cents": 1_234,
               "memo": "Refund order 88"})
    );
    assert_eq!(s["accounts"]["low"]["balance_cents"], low + 1_234);
    assert_eq!(s["accounts"]["biz"]["balance_cents"], biz - 1_234);
    let (_, feed) = get(&mut s, &shop, "/api/feed/biz");
    let line = feed["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "send")
        .unwrap();
    assert_eq!(line["description"], "SENT TO CASEY");
    assert_eq!(line["reference"], "P2P-1");
    assert_eq!(line["amount_cents"], -1_234);
    assert_eq!(line["counterparty"], "5500000001");
    assert!(
        feed["transactions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["counterparty"].is_string()),
        "every line carries the field, empty when there is no other customer"
    );
    let (_, theirs) = get(&mut s, &ctx("casey", "casey-pc", 0), "/api/feed/low");
    assert!(theirs["transactions"].as_array().unwrap().iter().any(|t| {
        t["description"] == "RECEIVED FROM HALYARD ROBOTICS"
            && t["reference"] == "P2P-1"
            && t["counterparty"] == "5500402210"
    }));
    let before = s.clone();
    for (body, why) in [
        (
            json!({"account": "low", "to": "5500402210", "amount_cents": 1}),
            "another account",
        ),
        (
            json!({"to": "5500000001", "amount_cents": 500_001}),
            "over the limit",
        ),
        (json!({"to": "biz", "amount_cents": 1}), "itself"),
        (json!({"to": "0000", "amount_cents": 1}), "nobody"),
    ] {
        let (r, _) = post(&mut s, &shop, "/api/send", body);
        assert_eq!(r.status, 400, "{why}: {}", String::from_utf8_lossy(&r.body));
    }
    assert_eq!(before, s);
}

#[test]
fn a_service_that_may_only_pay_customers_neither_wires_nor_reads() {
    let mut s = with_agreement(json!({"account": "biz", "sends": true}));
    let shop = ctx("service:alibaba", "alibaba", 0);
    let (r, _) = post(
        &mut s,
        &shop,
        "/api/send",
        json!({"account": "biz", "to": "low", "amount_cents": 2_500}),
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(s["accounts"]["low"]["balance_cents"], 7_500);
    assert_eq!(s["accounts"]["biz"]["balance_cents"], 997_500);
    let (r, effects) = post(&mut s, &shop, "/api/wires", wire_out(None, "10"));
    assert_eq!(r.status, 403);
    assert!(effects.is_empty());
    for path in ["/api/feed/biz", "/api/wires", "/api/accounts/biz"] {
        let (status, body) = get(&mut s, &shop, path);
        assert_eq!(status, 403, "{path}: {body}");
    }
}

/// A customer says a posted debit was not authorized: the money is back at once and the
/// entry goes back to its originator as R10; once, and only within sixty days.
#[test]
fn a_customer_returns_a_debit_they_did_not_authorize() {
    let mut s = BankService
        .initialize_in(seed(), &ctx("omar", "m", 0), &world())
        .unwrap();
    let day = time::US_PER_DAY;
    let before = s["accounts"]["biz"]["balance_cents"].as_i64().unwrap();
    let debit = AchEntry {
        trace: "321080400000050".into(),
        direction: "debit".into(),
        sec: "CCD".into(),
        amount_cents: 117_500,
        company_name: "ALIBABA.COM CLIENT FUNDS".into(),
        description: "ALIBABA".into(),
        origin_routing: "321080408".into(),
        origin_account: "7700003003".into(),
        receiver_routing: "125000105".into(),
        receiver_account: "5500402210".into(),
        receiver_name: "Halyard Robotics".into(),
        addenda: "PAY-1".into(),
        ..Default::default()
    };
    post(
        &mut s,
        &ctx("omar", "fed", day),
        "/network/ach",
        serde_json::to_value(AchDelivery {
            receive: vec![debit],
            ..Default::default()
        })
        .unwrap(),
    );
    assert_eq!(s["accounts"]["biz"]["balance_cents"], before - 117_500);
    let tx = s["ach"]
        .as_object()
        .unwrap()
        .values()
        .find(|r| r["side"] == "received")
        .unwrap()["tx"]
        .as_str()
        .unwrap()
        .to_owned();
    // Somebody else cannot; the owner can, twenty days on.
    let (refused, _) = post(
        &mut s,
        &ctx("casey", "m", 20 * day),
        "/api/ach/dispute",
        json!({"tx": tx}),
    );
    assert_eq!(refused.status, 403);
    let (ok, effects) = post(
        &mut s,
        &ctx("omar", "m", 20 * day),
        "/api/ach/dispute",
        json!({"tx": tx}),
    );
    assert_eq!(ok.status, 200, "{}", String::from_utf8_lossy(&ok.body));
    assert!(
        matches!(effects.as_slice(), [ServiceEffect::Schedule { .. }]),
        "the return waits for the cut-off"
    );
    assert_eq!(s["accounts"]["biz"]["balance_cents"], before);
    let ret = s["ach"]
        .as_object()
        .unwrap()
        .values()
        .find(|r| r["side"] == "return")
        .unwrap()
        .clone();
    assert_eq!(ret["entry"]["return_code"], "R10");
    assert_eq!(ret["entry"]["return_of"], "321080400000050");
    assert_eq!(ret["entry"]["receiver_routing"], "321080408");
    let (again, _) = post(
        &mut s,
        &ctx("omar", "m", 21 * day),
        "/api/ach/dispute",
        json!({"tx": tx}),
    );
    assert_eq!(again.status, 400);
    // After sixty days it is too late.
    let mut late = BankService
        .initialize_in(seed(), &ctx("omar", "m", 0), &world())
        .unwrap();
    let debit = AchEntry {
        trace: "321080400000051".into(),
        direction: "debit".into(),
        amount_cents: 1_000,
        company_name: "ACME".into(),
        receiver_routing: "125000105".into(),
        receiver_account: "5500402210".into(),
        origin_routing: "321080408".into(),
        ..Default::default()
    };
    post(
        &mut late,
        &ctx("omar", "fed", day),
        "/network/ach",
        serde_json::to_value(AchDelivery {
            receive: vec![debit],
            ..Default::default()
        })
        .unwrap(),
    );
    let tx = late["ach"]
        .as_object()
        .unwrap()
        .values()
        .find(|r| r["side"] == "received")
        .unwrap()["tx"]
        .as_str()
        .unwrap()
        .to_owned();
    let (too_late, _) = post(
        &mut late,
        &ctx("omar", "m", 70 * day),
        "/api/ach/dispute",
        json!({"tx": tx}),
    );
    assert_eq!(too_late.status, 400);
}
