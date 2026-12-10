//! A euro bank on the SEPA rail, with the operator played by hand: a transfer is checked at
//! the form, an ordinary one waits for the cut-off as a hold and settles on the operator's
//! delivery, an instant one is debited at once and put back when the operator refuses it,
//! an incoming one is credited or sent back with a reason, a payment a provider asks for is
//! approved exactly as asked, a service sends only what its agreement covers, and a dollar
//! bank is what it was.
use cw_finance_rails::{iban, time, SepaDelivery, SepaFile, SepaTransfer};
use cw_protocol::{HttpRequest, HttpResponse, ServiceDefinition};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_bank::{BankService, BankState};
use cw_service_common::{audit, html};
use cw_web::dom::Document;
use serde_json::{json, Value};

const HOST: &str = "http://tulp.example";

fn ctx(actor: &str, source: &str, tick: u64) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: source.into(),
        tick,
        seed: 1,
        instance: "tulp".into(),
    }
}
fn world() -> Vec<ServiceDefinition> {
    serde_json::from_value(json!([
        {"id": "fed", "kind": "clearing", "node": "fed", "domains": ["fed.example"]},
        {"id": "eu", "kind": "sepa", "node": "eu", "domains": ["eu.example"]}
    ]))
    .unwrap()
}
fn nl(account: u32) -> String {
    iban::compose("NL", &format!("CWTU{account:010}")).unwrap()
}
/// The collections account at another bank, in Germany.
fn de() -> String {
    iban::compose("DE", "990001010000300301").unwrap()
}
fn seed() -> Value {
    json!({"brand": "Tulpenbank", "currency": "EUR", "bic": "CWTUNL01",
        "accounts": {
            "pay": {"id": "pay", "owner": "sanne", "kind": "checking", "name": "Betaalrekening", "holder": "SANNE DE VRIES", "iban": nl(1), "balance_cents": 250_000},
            "spaar": {"id": "spaar", "owner": "sanne", "kind": "savings", "name": "Spaarrekening", "iban": nl(2), "balance_cents": 1_000_000},
            "cc": {"id": "cc", "owner": "sanne", "kind": "credit", "name": "Creditcard", "limit_cents": 100_000},
            "shop": {"id": "shop", "owner": "winkel", "kind": "checking", "name": "Zakelijk", "holder": "DE WINKEL BV", "iban": nl(3), "balance_cents": 80_000},
            "oud": {"id": "oud", "owner": "joop", "kind": "checking", "name": "Opgeheven", "iban": nl(4), "status": "closed"}},
        "originators": {
            "service:market": {"account": "shop", "reads": true, "sepa": true, "entry_limit_cents": 50_000},
            "service:reader": {"account": "shop", "reads": true},
            "service:sender": {"account": "shop", "sepa": true}}})
}
fn bank() -> Value {
    BankService
        .initialize_in(seed(), &ctx("", "", 0), &world())
        .unwrap()
}
fn request(method: &str, path: &str, body: Option<(&Value, bool)>) -> HttpRequest {
    let mut r = HttpRequest::get(format!("{HOST}{path}"));
    r.method = method.into();
    match body {
        Some((v, true)) => {
            r.headers.insert(
                "content-type".into(),
                "application/x-www-form-urlencoded".into(),
            );
            let pairs: Vec<(String, String)> = v
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        v.as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| v.to_string()),
                    )
                })
                .collect();
            r.body = url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(pairs)
                .finish()
                .into_bytes();
        }
        Some((v, false)) => {
            r.headers
                .insert("content-type".into(), "application/json".into());
            r.body = serde_json::to_vec(v).unwrap();
        }
        None => {}
    }
    r
}
fn post(
    state: &mut Value,
    c: &ServiceContext,
    path: &str,
    body: Value,
) -> (HttpResponse, Vec<ServiceEffect>) {
    let t = BankService
        .handle_with_effects(state, c, &request("POST", path, Some((&body, false))))
        .unwrap();
    (t.response, t.effects)
}
fn form(
    state: &mut Value,
    c: &ServiceContext,
    path: &str,
    body: Value,
) -> (HttpResponse, Vec<ServiceEffect>) {
    let t = BankService
        .handle_with_effects(state, c, &request("POST", path, Some((&body, true))))
        .unwrap();
    (t.response, t.effects)
}
fn get(state: &mut Value, c: &ServiceContext, path: &str) -> HttpResponse {
    BankService
        .handle(state, c, &request("GET", path, None))
        .unwrap()
}
fn json_of(r: &HttpResponse) -> Value {
    serde_json::from_slice(&r.body).unwrap_or(Value::Null)
}
fn text_of(r: &HttpResponse) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}
fn dom(r: &HttpResponse) -> Document {
    let body = text_of(r);
    html::validate_strict(&body).unwrap_or_else(|e| panic!("strict validation: {e:?}"));
    cw_web::html::parse(&body)
}
fn node(doc: &Document, id: &str) -> cw_web::dom::NodeId {
    *doc.by_id(id)
        .first()
        .unwrap_or_else(|| panic!("no element #{id}"))
}
fn text(doc: &Document, id: &str) -> String {
    doc.text_content(node(doc, id))
}
fn effect(
    state: &mut Value,
    token: &str,
    tick: u64,
    result: ServiceEffectResult,
) -> Vec<ServiceEffect> {
    BankService
        .on_effect(state, &ctx("", "tulp", tick), token, &result)
        .unwrap()
}
fn answered(status: u16, body: Value) -> ServiceEffectResult {
    ServiceEffectResult::Http {
        result: Ok(HttpResponse::json(status, &body).unwrap()),
    }
}
fn timer() -> ServiceEffectResult {
    ServiceEffectResult::Timer { data: Value::Null }
}
fn feed(state: &mut Value, actor: &str, account: &str) -> Value {
    let r = get(
        state,
        &ctx(actor, "laptop", 0),
        &format!("/api/feed/{account}"),
    );
    assert_eq!(r.status, 200, "{}", text_of(&r));
    json_of(&r)
}
fn sanne(tick: u64) -> ServiceContext {
    ctx("sanne", "laptop", tick)
}
fn transfer(to: &str, amount: &str, instant: bool) -> Value {
    json!({"account": "pay", "iban": to, "name": "Alibaba.com Europe", "amount": amount,
           "reference": "ORDER 30007", "instant": instant})
}

#[test]
fn a_euro_bank_is_wired_to_the_sepa_operator_and_derives_what_its_ibans_carry() {
    let s = bank();
    assert_eq!(
        s["sepa_operator"],
        json!({"host": "eu.example", "node": "eu"})
    );
    assert_eq!(s["country"], "NL");
    assert_eq!(s["bank_code"], "CWTU");
    assert!(s.get("operator").is_none(), "no routing number, no ACH");
    // An IBAN is kept as the rails carry it, however the seed spaced it.
    let mut spaced = seed();
    spaced["accounts"]["pay"]["iban"] = json!(iban::pretty(&nl(1)).to_ascii_lowercase());
    let s = BankService.initialize(spaced, &ctx("", "", 0)).unwrap();
    assert_eq!(s["accounts"]["pay"]["iban"], nl(1));
    for bad in [json!({"currency": "GBP"}), json!({"bic": "TOOSHORT1"})] {
        assert!(BankService.initialize(bad, &ctx("", "", 0)).is_err());
    }
}

#[test]
fn a_transfer_is_refused_at_the_form_when_it_should_be() {
    let mut s = bank();
    let before = s.clone();
    let mut typo: Vec<char> = de().chars().collect();
    typo[21] = if typo[21] == '1' { '2' } else { '1' };
    let typo: String = typo.into_iter().collect();
    for (body, status, why) in [
        (transfer(&typo, "10", false), 400, "a wrong check digit"),
        (transfer("", "10", false), 400, "no IBAN"),
        (transfer(&nl(1), "10", false), 400, "the same account"),
        (transfer(&de(), "2500.01", true), 400, "more than is there"),
        (transfer(&de(), "0", false), 400, "no amount"),
        (transfer(&de(), "ten", false), 400, "not an amount"),
        (transfer(&nl(99), "10", false), 400, "no such account here"),
        (transfer(&nl(4), "10", true), 400, "a closed account here"),
        (
            json!({"account": "pay", "iban": de(), "name": " ", "amount": "10"}),
            400,
            "nobody named",
        ),
        (
            json!({"account": "cc", "iban": de(), "name": "X", "amount": "10"}),
            400,
            "a credit card",
        ),
        (
            json!({"account": "shop", "iban": de(), "name": "X", "amount": "10"}),
            403,
            "somebody else's account",
        ),
    ] {
        let (r, effects) = post(&mut s, &sanne(0), "/api/sepa", body);
        assert_eq!(r.status, status, "{why}: {}", text_of(&r));
        assert!(effects.is_empty(), "{why}");
    }
    assert_eq!(before, s, "a refused transfer moves nothing");
    let (r, _) = post(&mut s, &sanne(0), "/api/sepa", transfer(&typo, "10", false));
    assert!(
        text_of(&r).contains("is not a valid IBAN"),
        "{}",
        text_of(&r)
    );
}

#[test]
fn an_ordinary_transfer_waits_for_the_cutoff_and_settles_on_the_operators_delivery() {
    let mut s = bank();
    // Thursday 09:00: two transfers wait for the 10:00 cut-off as holds.
    let (r, effects) = post(
        &mut s,
        &sanne(0),
        "/api/sepa",
        transfer(&de(), "1,234.56", false),
    );
    assert_eq!(r.status, 200, "{}", text_of(&r));
    let rec = json_of(&r);
    assert_eq!(rec["status"], "scheduled");
    assert_eq!(rec["transfer"]["end_to_end"], "CWTUNL01-0000001");
    assert_eq!(rec["transfer"]["debtor_name"], "SANNE DE VRIES");
    assert_eq!(rec["transfer"]["creditor_bic"], "");
    let [ServiceEffect::Schedule {
        delay_us, token, ..
    }] = effects.as_slice()
    else {
        panic!("{effects:?}")
    };
    assert_eq!(*delay_us, time::tick_at(0, 600));
    let (_, again) = post(
        &mut s,
        &sanne(0),
        "/api/sepa",
        transfer(
            &iban::compose("FR", "99000101000000000000112").unwrap(),
            "5",
            false,
        ),
    );
    assert!(again.is_empty(), "the cut-off is armed once");
    assert_eq!(s["accounts"]["pay"]["balance_cents"], 250_000);
    assert_eq!(
        s["accounts"]["pay"]["available_cents"],
        250_000 - 123_456 - 500
    );
    let line = feed(&mut s, "sanne", "pay")["transactions"][0].clone();
    assert_eq!(line["description"], "SEPA TO ALIBABA.COM EUROPE");
    assert_eq!(line["pending"], true);
    assert_eq!(line["kind"], "sepa");
    assert_eq!(line["memo"], "ORDER 30007");
    assert_eq!(line["reference"], "CWTUNL01-0000001");
    assert_eq!(line["counterparty"], de());
    // 10:00: one file to the operator.
    let cutoff = time::tick_at(0, 600);
    let effects = effect(&mut s, token, cutoff, timer());
    let [ServiceEffect::Http {
        request,
        reply_token,
    }] = effects.as_slice()
    else {
        panic!("{effects:?}")
    };
    assert_eq!(request.url, "http://eu.example/sepa/files");
    let file: SepaFile = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(file.bic, "CWTUNL01");
    assert_eq!(file.transfers.len(), 2);
    assert_eq!(s["sepa"]["sepa-1"]["status"], "sent");
    // The operator has no bank for the French IBAN: that transfer is unwound.
    let none = effect(
        &mut s,
        reply_token,
        cutoff + 1_000,
        answered(
            200,
            json!({"file": "S000001", "accepted": 1,
                   "rejected": [{"end_to_end": "CWTUNL01-0000002", "code": "RC01"}]}),
        ),
    );
    assert!(none.is_empty());
    assert_eq!(s["sepa"]["sepa-2"]["status"], "rejected");
    assert_eq!(s["sepa"]["sepa-2"]["return_code"], "RC01");
    assert_eq!(
        s["sepa"]["sepa-2"]["return_reason"],
        "Bank identifier incorrect"
    );
    assert_eq!(s["accounts"]["pay"]["available_cents"], 250_000 - 123_456);
    assert_eq!(
        feed(&mut s, "sanne", "pay")["transactions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Only the operator's node may deliver. Friday 07:00 the transfer is final.
    let d = SepaDelivery {
        window: "2026-09-18-0700".into(),
        settlement_date: "2026-09-18".into(),
        settled: vec!["CWTUNL01-0000001".into()],
        ..Default::default()
    };
    let friday = time::tick_at(1, 420);
    for from in ["laptop", "fed"] {
        let (r, _) = post(
            &mut s,
            &ctx("", from, friday),
            "/network/sepa",
            serde_json::to_value(&d).unwrap(),
        );
        assert_eq!(r.status, 403, "{from}");
    }
    let (r, _) = post(
        &mut s,
        &ctx("", "eu", friday),
        "/network/sepa",
        serde_json::to_value(&d).unwrap(),
    );
    assert_eq!(json_of(&r)["settled"], 1);
    assert_eq!(s["accounts"]["pay"]["balance_cents"], 250_000 - 123_456);
    assert_eq!(s["accounts"]["pay"]["available_cents"], 250_000 - 123_456);
    assert_eq!(s["sepa"]["sepa-1"]["status"], "settled");
    let line = feed(&mut s, "sanne", "pay")["transactions"][0].clone();
    assert_eq!(line["pending"], false);
    assert_eq!(line["date"], "2026-09-18");
    assert_eq!(line["amount_cents"], -123_456);
    // A file the operator refuses whole waits for the next cut-off.
    let (_, effects) = post(
        &mut s,
        &sanne(friday),
        "/api/sepa",
        transfer(&de(), "1", false),
    );
    let [ServiceEffect::Schedule { token, .. }] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    let at = time::tick_at(1, 600);
    let effects = effect(&mut s, token, at, timer());
    let [ServiceEffect::Http { reply_token, .. }] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    let effects = effect(
        &mut s,
        reply_token,
        at,
        answered(403, json!({"error": "no"})),
    );
    let [ServiceEffect::Schedule { delay_us, .. }] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    assert_eq!(at + delay_us, time::tick_at(1, 960));
    assert_eq!(s["sepa"]["sepa-3"]["status"], "scheduled");
}

#[test]
fn an_instant_transfer_is_debited_at_once_and_put_back_when_the_operator_refuses_it() {
    let mut s = bank();
    // Saturday night: an instant transfer does not wait for a business day.
    let saturday = time::tick_at(2, 23 * 60);
    let (r, effects) = post(
        &mut s,
        &sanne(saturday),
        "/api/sepa",
        transfer(&de(), "99.90", true),
    );
    assert_eq!(r.status, 200, "{}", text_of(&r));
    assert_eq!(json_of(&r)["status"], "sent");
    assert_eq!(s["accounts"]["pay"]["balance_cents"], 250_000 - 9_990);
    let [ServiceEffect::Http {
        request,
        reply_token,
    }] = effects.as_slice()
    else {
        panic!("{effects:?}")
    };
    assert_eq!(request.url, "http://eu.example/sepa/instant");
    let sent: SepaTransfer = serde_json::from_slice(&request.body).unwrap();
    assert!(sent.instant);
    assert_eq!(sent.amount_cents, 9_990);
    assert_eq!(sent.debtor_iban, nl(1));
    assert_eq!(sent.creditor_iban, de());
    assert_eq!(sent.remittance, "ORDER 30007");
    effect(
        &mut s,
        reply_token,
        saturday + 3_000,
        answered(200, json!({"tx_id": "SCT000000001", "status": "delivered"})),
    );
    assert_eq!(s["sepa"]["sepa-1"]["status"], "completed");
    assert_eq!(s["sepa"]["sepa-1"]["transfer"]["tx_id"], "SCT000000001");
    // One the operator refuses is reversed, and the record says why.
    let (_, effects) = post(
        &mut s,
        &sanne(saturday),
        "/api/sepa",
        transfer(&de(), "10", true),
    );
    let [ServiceEffect::Http { reply_token, .. }] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    effect(
        &mut s,
        reply_token,
        saturday + 3_000,
        answered(
            400,
            json!({"error": "no SEPA participant answers", "code": "RC01"}),
        ),
    );
    assert_eq!(s["sepa"]["sepa-2"]["status"], "rejected");
    assert_eq!(s["sepa"]["sepa-2"]["return_code"], "RC01");
    assert_eq!(s["accounts"]["pay"]["balance_cents"], 250_000 - 9_990);
    let lines = feed(&mut s, "sanne", "pay")["transactions"].clone();
    let last = lines.as_array().unwrap().last().unwrap();
    assert_eq!(last["description"], "SEPA REVERSAL");
    assert_eq!(last["amount_cents"], 1_000);
    assert_eq!(last["reference"], "CWTUNL01-0000002");
    // The creditor's bank sends the first one back: the money returns with the reason.
    let back = SepaDelivery {
        receive: vec![SepaTransfer {
            end_to_end: "CWRHDE01-0000009".into(),
            amount_cents: 9_990,
            debtor_bic: "CWRHDE01".into(),
            debtor_iban: de(),
            creditor_bic: "CWTUNL01".into(),
            creditor_iban: nl(1),
            return_of: "CWTUNL01-0000001".into(),
            return_code: "AC04".into(),
            return_reason: "Closed account number".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    for _ in 0..2 {
        post(
            &mut s,
            &ctx("", "eu", saturday + 9_000),
            "/network/sepa",
            serde_json::to_value(&back).unwrap(),
        );
    }
    assert_eq!(s["sepa"]["sepa-1"]["status"], "returned");
    assert_eq!(s["sepa"]["sepa-1"]["return_code"], "AC04");
    assert_eq!(
        s["accounts"]["pay"]["balance_cents"], 250_000,
        "a return is taken once"
    );
    let lines = feed(&mut s, "sanne", "pay")["transactions"].clone();
    let last = lines.as_array().unwrap().last().unwrap();
    assert_eq!(last["description"], "SEPA RETURN ALIBABA.COM EUROPE");
    assert_eq!(last["memo"], "AC04 Closed account number: ORDER 30007");
    assert_eq!(last["reference"], "CWTUNL01-0000001");
    assert_eq!(last["counterparty"], de());
    let list = json_of(&get(&mut s, &sanne(0), "/api/sepa"));
    assert_eq!(list.as_array().unwrap().len(), 2);
}

/// A transfer from the German bank, as the operator delivers it.
fn incoming(e2e: &str, to: &str, cents: i64) -> SepaDelivery {
    SepaDelivery {
        receive: vec![SepaTransfer {
            end_to_end: e2e.into(),
            tx_id: "SCT000000007".into(),
            amount_cents: cents,
            debtor_bic: "CWRHDE01".into(),
            debtor_iban: de(),
            debtor_name: "Alibaba.com Europe Collections".into(),
            creditor_bic: "CWTUNL01".into(),
            creditor_iban: to.into(),
            creditor_name: "Sanne de Vries".into(),
            remittance: "REFUND ORDER 30007".into(),
            instant: true,
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn an_incoming_transfer_is_credited_by_iban_or_sent_back_with_the_reason() {
    let mut s = bank();
    let d = incoming("CWRHDE01-0000001", &nl(1), 4_200);
    // The operator may repeat a delivery; it is credited once.
    for _ in 0..2 {
        let (r, effects) = post(
            &mut s,
            &ctx("", "eu", 77),
            "/network/sepa",
            serde_json::to_value(&d).unwrap(),
        );
        assert_eq!(json_of(&r)["credited"], 1);
        assert!(effects.is_empty());
    }
    assert_eq!(s["accounts"]["pay"]["balance_cents"], 254_200);
    let line = feed(&mut s, "sanne", "pay")["transactions"][0].clone();
    assert_eq!(
        line["description"],
        "SEPA FROM ALIBABA.COM EUROPE COLLECTIONS"
    );
    assert_eq!(line["kind"], "sepa");
    assert_eq!(line["memo"], "REFUND ORDER 30007");
    assert_eq!(line["reference"], "CWRHDE01-0000001");
    assert_eq!(line["counterparty"], de());
    assert_eq!(line["amount_cents"], 4_200);
    assert_eq!(line["pending"], false);
    let list = json_of(&get(&mut s, &sanne(0), "/api/sepa"));
    assert_eq!(list[0]["direction"], "in");
    assert_eq!(list[0]["status"], "received");
    assert_eq!(list[0]["account"], "pay");
    // No such IBAN here, and a closed account: each goes back through the operator.
    for (e2e, to, code, reason) in [
        (
            "CWRHDE01-0000002",
            nl(99),
            "AC01",
            "Incorrect account number",
        ),
        ("CWRHDE01-0000003", nl(4), "AC04", "Closed account number"),
    ] {
        let (r, effects) = post(
            &mut s,
            &ctx("", "eu", 78),
            "/network/sepa",
            serde_json::to_value(incoming(e2e, &to, 900)).unwrap(),
        );
        assert_eq!(json_of(&r)["returned"], 1, "{code}");
        let [ServiceEffect::Http { request, .. }] = effects.as_slice() else {
            panic!("{effects:?}")
        };
        assert_eq!(request.url, "http://eu.example/sepa/instant");
        let back: SepaTransfer = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(back.return_of, e2e);
        assert_eq!(back.return_code, code);
        assert_eq!(back.return_reason, reason);
        assert_eq!(back.amount_cents, 900);
        assert_eq!(back.debtor_bic, "CWTUNL01");
        assert_eq!(back.creditor_bic, "CWRHDE01");
        assert_eq!(back.creditor_iban, de());
        assert_eq!(back.debtor_iban, to);
    }
    assert_eq!(s["accounts"]["oud"]["balance_cents"], 0);
    let state: BankState = serde_json::from_value(s).unwrap();
    assert_eq!(
        state
            .sepa
            .values()
            .filter(|r| r.status == "returned")
            .count(),
        2
    );
}

#[test]
fn a_transfer_to_an_iban_of_the_same_bank_posts_both_legs_at_once() {
    let mut s = bank();
    let (r, effects) = post(
        &mut s,
        &sanne(5),
        "/api/sepa",
        json!({"account": "pay", "iban": iban::pretty(&nl(3)), "name": "De Winkel BV",
               "amount_cents": 1_500, "reference": "Bon 12"}),
    );
    assert_eq!(r.status, 200, "{}", text_of(&r));
    assert!(effects.is_empty(), "no operator carries it");
    assert_eq!(json_of(&r)["status"], "completed");
    assert_eq!(s["accounts"]["pay"]["balance_cents"], 248_500);
    assert_eq!(s["accounts"]["shop"]["balance_cents"], 81_500);
    let into = feed(&mut s, "winkel", "shop")["transactions"][0].clone();
    assert_eq!(into["description"], "SEPA FROM SANNE DE VRIES");
    assert_eq!(into["counterparty"], nl(1));
    assert_eq!(into["memo"], "Bon 12");
    assert_eq!(into["reference"], "CWTUNL01-0000001");
    let shop = json_of(&get(&mut s, &ctx("winkel", "pc", 6), "/api/sepa"));
    assert_eq!(shop.as_array().unwrap().len(), 1);
    assert_eq!(shop[0]["direction"], "in");
}

const ASK: &str = "name=Alibaba.com+Europe+Collections&amount=123.45&reference=ORDER+30007\
                   &merchant=Alibaba.com&return=http%3A%2F%2Falibaba.com%2Fpay%2F7";

/// The approval form's fields as the page drew them.
fn approval(doc: &Document) -> Value {
    let f = node(doc, "sepa-approve");
    assert_eq!(doc.attr(f, "action"), Some("/sepa/approve"));
    assert_eq!(doc.attr(f, "method"), Some("post"));
    let mut fields = serde_json::Map::new();
    for n in doc.descendants(f) {
        if let Some(name) = doc.attr(n, "name") {
            fields.insert(name.into(), json!(doc.attr(n, "value").unwrap_or("")));
        }
    }
    Value::Object(fields)
}

#[test]
fn a_payment_a_provider_asks_for_is_approved_exactly_as_asked() {
    let mut s = bank();
    let before = s.clone();
    let path = format!("/sepa/approve?iban={}&{ASK}", de());
    let page = dom(&get(&mut s, &sanne(3), &path));
    assert_eq!(before, s, "reading the request changes nothing");
    assert_eq!(text(&page, "lead"), "Approve a payment");
    assert_eq!(
        text(&page, "approve-ask"),
        "Pay Alibaba.com €123.45, reference ORDER 30007"
    );
    assert_eq!(
        text(&page, "approve-payee"),
        format!(
            "To Alibaba.com Europe Collections, IBAN {}",
            iban::pretty(&de())
        )
    );
    assert_eq!(text(&page, "sepa-approve-go"), "Approve payment");
    assert_eq!(
        page.attr(node(&page, "approve-cancel"), "href"),
        Some("http://alibaba.com/pay/7")
    );
    assert!(page.by_id("sepa-done").is_empty());
    assert!(page.by_id("sepa-return").is_empty());
    // The one thing to choose is the account, prefilled with the first that can pay.
    let account = node(&page, "approve-account");
    assert_eq!(page.attr(account, "name"), Some("account"));
    assert_eq!(page.attr(account, "value"), Some("pay"));
    let fields = approval(&page);
    assert_eq!(fields["amount_cents"], "12345");
    assert_eq!(fields["iban"], de());
    for hidden in [
        "iban",
        "name",
        "amount_cents",
        "reference",
        "merchant",
        "return",
        "seal",
    ] {
        let n = page
            .descendants(node(&page, "sepa-approve"))
            .find(|n| page.attr(*n, "name") == Some(hidden))
            .unwrap();
        assert_eq!(page.attr(n, "type"), Some("hidden"), "{hidden}");
    }
    // A form that asks for something other than the page showed is refused: another
    // amount, another payee, another reference, or somebody else's sealed request.
    for (key, value) in [
        ("amount_cents", json!("1")),
        ("iban", json!(nl(3))),
        ("name", json!("Somebody Else")),
        ("reference", json!("ORDER 1")),
        ("seal", json!("")),
    ] {
        let mut changed = fields.clone();
        changed[key] = value;
        let (r, effects) = form(&mut s, &sanne(4), "/sepa/approve", changed);
        assert_eq!(r.status, 400, "{key}: {}", text_of(&r));
        assert!(effects.is_empty(), "{key}");
    }
    let (r, _) = form(
        &mut s,
        &ctx("joop", "pc", 4),
        "/sepa/approve",
        fields.clone(),
    );
    assert_eq!(r.status, 400, "a seal is its customer's");
    let mut other = fields.clone();
    other["account"] = json!("shop");
    let (r, _) = form(&mut s, &sanne(4), "/sepa/approve", other);
    assert_eq!(r.status, 403, "only the customer's own account pays");
    assert_eq!(before, s, "a refused approval moves nothing");
    // Approved from the savings account instead: an instant transfer, exactly as asked.
    let mut chosen = fields.clone();
    chosen["account"] = json!("spaar");
    let (r, effects) = form(&mut s, &sanne(4), "/sepa/approve", chosen);
    assert_eq!(r.status, 200, "{}", text_of(&r));
    let [ServiceEffect::Http { request, .. }] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    assert_eq!(request.url, "http://eu.example/sepa/instant");
    let sent: SepaTransfer = serde_json::from_slice(&request.body).unwrap();
    assert!(sent.instant);
    assert_eq!(sent.amount_cents, 12_345);
    assert_eq!(sent.creditor_iban, de());
    assert_eq!(sent.creditor_name, "Alibaba.com Europe Collections");
    assert_eq!(sent.remittance, "ORDER 30007");
    assert_eq!(sent.debtor_iban, nl(2));
    assert_eq!(s["accounts"]["spaar"]["balance_cents"], 1_000_000 - 12_345);
    let done = dom(&r);
    assert_eq!(
        text(&done, "sepa-done"),
        "Paid €123.45 to Alibaba.com Europe Collections. Reference CWTUNL01-0000001."
    );
    let back = node(&done, "sepa-return");
    assert_eq!(done.attr(back, "href"), Some("http://alibaba.com/pay/7"));
    assert_eq!(done.text_content(back), "Return to the merchant");
    assert!(done.by_id("sepa-approve").is_empty());
    assert!(done.by_id("approve-cancel").is_empty());
}

#[test]
fn a_request_that_cannot_be_paid_says_so_and_offers_no_form() {
    let mut s = bank();
    for (query, why) in [
        (
            format!("iban=NL00CWTU0000000001&{ASK}"),
            "IBAN is not valid",
        ),
        (
            format!("iban={}&name=X&amount=abc", de()),
            "is not an amount",
        ),
        (format!("iban={}&name=X&amount=0", de()), "must be positive"),
        (format!("iban={}&amount=5", de()), "is not named"),
    ] {
        let page = dom(&get(&mut s, &sanne(3), &format!("/sepa/approve?{query}")));
        assert!(text(&page, "approve-invalid").contains(why), "{query}");
        assert!(page.by_id("sepa-approve").is_empty(), "{query}");
    }
    // Somebody with no account that can pay, and a way back that is not a web address.
    let path = format!(
        "/sepa/approve?iban={}&name=X&amount=5&return=javascript:alert(1)",
        de()
    );
    let page = dom(&get(&mut s, &ctx("nobody", "pc", 3), &path));
    assert!(text(&page, "approve-none").contains("no account at Tulpenbank"));
    assert!(page.by_id("sepa-approve").is_empty());
    assert!(page.by_id("approve-cancel").is_empty());
    let page = dom(&get(&mut s, &sanne(3), &path));
    assert_eq!(text(&page, "approve-ask"), "Pay X €5.00, reference none");
    let (r, _) = form(&mut s, &sanne(4), "/sepa/approve", approval(&page));
    let done = dom(&r);
    node(&done, "sepa-done");
    assert!(done.by_id("sepa-return").is_empty());
}

#[test]
fn a_service_reads_and_sends_only_what_its_agreement_covers() {
    let mut s = bank();
    let refund = json!({"iban": de(), "name": "Buyer GmbH", "amount": "20", "reference": "REFUND 7", "instant": true});
    // `reads` without `sepa`: the list and the feed, no transfer.
    let reader = ctx("service:reader", "market", 9);
    assert_eq!(get(&mut s, &reader, "/api/sepa").status, 200);
    assert_eq!(get(&mut s, &reader, "/api/feed/shop").status, 200);
    assert_eq!(get(&mut s, &reader, "/api/feed/pay").status, 403);
    let (r, _) = post(&mut s, &reader, "/api/sepa", refund.clone());
    assert_eq!(r.status, 403);
    assert_eq!(
        json_of(&r)["error"],
        "service:reader's agreement does not cover SEPA transfers"
    );
    // `sepa` without `reads`: the transfer, not the list.
    let sender = ctx("service:sender", "market", 9);
    let r = get(&mut s, &sender, "/api/sepa");
    assert_eq!(r.status, 403);
    assert_eq!(
        json_of(&r)["error"],
        "service:sender's agreement does not cover reading the account"
    );
    let (r, effects) = post(&mut s, &sender, "/api/sepa", refund.clone());
    assert_eq!(r.status, 200, "{}", text_of(&r));
    assert_eq!(effects.len(), 1);
    assert_eq!(json_of(&r)["account"], "shop");
    assert_eq!(json_of(&r)["transfer"]["debtor_name"], "DE WINKEL BV");
    assert_eq!(s["accounts"]["shop"]["balance_cents"], 78_000);
    // Both: only from the agreement's account, within its limit; nobody without one.
    let market = ctx("service:market", "market", 9);
    let mut elsewhere = refund.clone();
    elsewhere["account"] = json!("pay");
    let (r, _) = post(&mut s, &market, "/api/sepa", elsewhere);
    assert_eq!(r.status, 400);
    assert_eq!(json_of(&r)["error"], "service:market pays from shop only");
    let mut big = refund.clone();
    big["amount"] = json!("500.01");
    let (r, _) = post(&mut s, &market, "/api/sepa", big);
    assert_eq!(r.status, 400);
    assert_eq!(
        json_of(&r)["error"],
        "€500.01 is over the agreement's €500.00 limit per entry"
    );
    let (r, _) = post(&mut s, &market, "/api/sepa", refund.clone());
    assert_eq!(r.status, 200);
    let list = json_of(&get(&mut s, &market, "/api/sepa"));
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert!(list
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["account"] == "shop"));
    let (r, _) = post(
        &mut s,
        &ctx("service:stranger", "x", 9),
        "/api/sepa",
        refund,
    );
    assert_eq!(r.status, 403);
    // A service is not a customer: the pages are not its.
    assert_eq!(get(&mut s, &market, "/sepa").status, 403);
}

fn sweep(state: &Value, actor: &str, seeds: &[&str]) -> Vec<String> {
    let mut state = state.clone();
    let mut call = |method: &str, path: &str| {
        let mut r = HttpRequest::get(format!("{HOST}{path}"));
        let c = ctx(actor, "laptop", 20);
        let response = if method.eq_ignore_ascii_case("POST") {
            r.method = "POST".into();
            r.headers.insert(
                "content-type".into(),
                "application/x-www-form-urlencoded".into(),
            );
            BankService.handle(&mut state.clone(), &c, &r)
        } else {
            BankService.handle(&mut state, &c, &r)
        };
        let response = response.unwrap_or_else(|e| panic!("{method} {path}: {e}"));
        (
            response.status,
            String::from_utf8_lossy(&response.body).into_owned(),
        )
    };
    audit::Sweep::new(seeds, &mut call).limit(2000).run()
}

#[test]
fn the_sepa_pages_have_no_dead_control_and_print_euro_in_both_skins() {
    let approve = format!("/sepa/approve?iban={}&{ASK}", de());
    let prefilled = format!(
        "/sepa?iban={}&name=Shop&amount=5&reference=R&instant=yes",
        de()
    );
    for skin in ["northwind", "paypal"] {
        let mut seed = seed();
        seed["skin"] = json!(skin);
        let mut s = BankService
            .initialize_in(seed, &ctx("", "", 0), &world())
            .unwrap();
        // Something of every kind on the list: scheduled, sent, received, returned.
        post(&mut s, &sanne(0), "/api/sepa", transfer(&de(), "10", false));
        post(&mut s, &sanne(0), "/api/sepa", transfer(&de(), "11", true));
        for (e2e, to) in [("CWRHDE01-0000001", nl(1)), ("CWRHDE01-0000002", nl(99))] {
            post(
                &mut s,
                &ctx("", "eu", 1),
                "/network/sepa",
                serde_json::to_value(incoming(e2e, &to, 700)).unwrap(),
            );
        }
        let pages = [
            "/",
            "/transfers",
            "/send",
            "/moves",
            "/sepa",
            prefilled.as_str(),
            approve.as_str(),
            "/accounts/pay",
            "/statements/pay/all",
        ];
        for actor in ["sanne", "nobody"] {
            let faults = sweep(&s, actor, &pages[..7]);
            assert!(
                faults.is_empty(),
                "{skin} as {actor}:\n  {}",
                faults.join("\n  ")
            );
        }
        for path in pages {
            let r = get(&mut s, &sanne(20), path);
            assert_eq!(r.status, 200, "{skin} {path}");
            let doc = dom(&r);
            let body = text_of(&r);
            let shown = body.split("</style>").last().unwrap();
            assert!(!shown.contains('$'), "{skin} {path} prints a dollar sign");
            assert!(
                text(&doc, "foot").contains("Simulated bank"),
                "{skin} {path}"
            );
            // A procedure finds a control by its label, so no two on a page share one.
            let mut labels: Vec<String> = doc
                .descendants(Document::ROOT)
                .filter(|n| ["button", "label"].iter().any(|tag| doc.is(*n, tag)))
                .map(|n| doc.text_content(n))
                .collect();
            let all = labels.len();
            labels.sort();
            labels.dedup();
            assert!(
                labels.len() == all || !path.starts_with("/sepa"),
                "{skin} {path}: {labels:?}"
            );
        }
        let home = dom(&get(&mut s, &sanne(20), "/"));
        assert!(text(&home, "a-spaar-b").starts_with('€'), "{skin}");
        let desk = dom(&get(&mut s, &sanne(20), "/transfers"));
        assert_eq!(desk.attr(node(&desk, "to-sepa"), "href"), Some("/sepa"));
        assert!(
            desk.by_id("to-moves").is_empty(),
            "no routing number, no ACH"
        );
        let page = dom(&get(&mut s, &sanne(20), &prefilled));
        for (id, name, value) in [
            ("sepa-account", "account", "pay"),
            ("sepa-iban", "iban", de().as_str()),
            ("sepa-name", "name", "Shop"),
            ("sepa-amount", "amount", "5"),
            ("sepa-reference", "reference", "R"),
            ("sepa-instant", "instant", "yes"),
        ] {
            let input = node(&page, id);
            assert_eq!(page.attr(input, "name"), Some(name), "{id}");
            assert_eq!(page.attr(input, "value"), Some(value), "{id}");
            assert!(page.ancestors(input).any(|a| a == node(&page, "sepa")));
        }
        assert_eq!(text(&page, "sepa-go"), "Send transfer");
        assert!(text(&page, "sepa-bank").contains("BIC CWTUNL01"));
        assert_eq!(text(&page, "s-sepa-1-s"), "scheduled");
        assert_eq!(text(&page, "s-sepa-2-s"), "sent");
        assert_eq!(text(&page, "s-sepa-3-s"), "received");
        assert!(
            page.by_id("s-sepa-4").is_empty(),
            "a return for nobody's account"
        );
        assert!(text(&page, "sepa-numbers").contains(&iban::pretty(&nl(1))));
        // The form, submitted as a browser does, answers with the page and a receipt.
        let (r, _) = form(
            &mut s,
            &sanne(21),
            "/api/sepa",
            json!({"account": "pay", "iban": de(), "name": "Shop", "amount": "€5", "reference": "R", "instant": "no"}),
        );
        let done = dom(&r);
        assert_eq!(
            text(&done, "sepa-done"),
            "Scheduled €5.00 to Shop. Reference CWTUNL01-0000005."
        );
    }
}

static NORTHWIND: std::sync::LazyLock<&'static str> =
    std::sync::LazyLock::new(|| cw_service_common::reference::reference_site_json("northwind"));
static PAYPAL: std::sync::LazyLock<&'static str> =
    std::sync::LazyLock::new(|| cw_service_common::reference::reference_site_json("paypal"));

#[test]
fn a_dollar_bank_is_what_it_was() {
    let us: Vec<ServiceDefinition> = serde_json::from_value(json!([
        {"id": "fed", "kind": "clearing", "node": "fed", "domains": ["fed.example"]},
        {"id": "net", "kind": "cardnet", "node": "net", "domains": ["net.example"]},
        {"id": "eu", "kind": "sepa", "node": "eu", "domains": ["eu.example"]}
    ]))
    .unwrap();
    for raw in [*NORTHWIND, *PAYPAL] {
        let doc: Value = serde_json::from_str(raw).unwrap();
        let mut s = BankService
            .initialize_in(doc["initial_state"].clone(), &ctx("alice", "mac", 0), &us)
            .unwrap();
        // Nothing the SEPA rail added is written for a bank that is not on it, so a
        // state saved before it existed reads and writes back the same.
        let written = serde_json::to_string(&s).unwrap();
        for key in ["currency", "bic", "country", "bank_code", "iban", "sepa"] {
            assert!(!written.contains(&format!("\"{key}")), "{key} is written");
        }
        let read: BankState = serde_json::from_value(s.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), s);
        assert!(s["operator"]["host"] != "eu.example");
        let account = read
            .accounts
            .values()
            .find(|a| a.owner == "alice" && !a.credit())
            .unwrap()
            .id
            .clone();
        let feed = feed(&mut s, "alice", &account);
        for key in ["currency", "bic", "iban"] {
            assert!(feed.get(key).is_none(), "the feed says {key}");
        }
        for path in ["/", "/transfers", "/send", "/moves"] {
            let r = get(&mut s, &ctx("alice", "mac", 0), path);
            let body = text_of(&r);
            assert!(!body.contains('€'), "{path}");
            assert!(!body.contains("sepa"), "{path} mentions SEPA");
        }
        let home = text_of(&get(&mut s, &ctx("alice", "mac", 0), "/"));
        assert!(home.contains('$'));
        // The rail is not there: no transfer, and the page says so without a form.
        let (r, _) = post(
            &mut s,
            &ctx("alice", "mac", 0),
            "/api/sepa",
            json!({"account": account, "iban": de(), "name": "X", "amount": "1"}),
        );
        assert_eq!(r.status, 400);
        assert_eq!(
            json_of(&r)["error"],
            "this bank does not send SEPA transfers"
        );
        let off = dom(&get(&mut s, &ctx("alice", "mac", 0), "/sepa"));
        node(&off, "sepa-off");
        assert!(off.by_id("sepa").is_empty());
        let (r, _) = post(
            &mut s,
            &ctx("", "eu", 0),
            "/network/sepa",
            serde_json::to_value(incoming("X-1", &nl(1), 5)).unwrap(),
        );
        assert_eq!(r.status, 403, "no SEPA operator delivers to a dollar bank");
    }
}
