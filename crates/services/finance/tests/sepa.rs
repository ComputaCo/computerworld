//! The SEPA rail end to end at the service level: a Dutch bank, a German bank, the SEPA
//! operator and a pay-by-bank page, each message one service sends delivered to the next
//! by hand, and each timer fired at its time on the world clock. An ordinary transfer is
//! credited at the operator's window on the next business day, an instant one at once at
//! any hour, and one for an IBAN nobody holds comes back to the sender with the reason.
use cw_finance_rails::{iban, time, SepaFile, SepaTransfer};
use cw_protocol::{HttpRequest, HttpResponse, ServiceDefinition};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_bank::BankService;
use cw_service_common::{audit, html};
use cw_service_finance::{PayByBankService, SepaService};
use cw_web::dom::Document;
use serde_json::{json, Value};

fn nl(account: u32) -> String {
    iban::compose("NL", &format!("CWTU{account:010}")).unwrap()
}
fn de(account: u32) -> String {
    iban::compose("DE", &format!("99000101{account:010}")).unwrap()
}
fn def(id: &str, kind: &str, state: Value) -> ServiceDefinition {
    serde_json::from_value(json!({"id": id, "kind": kind, "node": id,
        "domains": [format!("{id}.example")], "initial_state": state}))
    .unwrap()
}
/// The world's services: two euro banks, an Austrian one, a dollar bank, the operators
/// and the three pay-by-bank brands.
fn world() -> Vec<ServiceDefinition> {
    vec![
        def(
            "tulp",
            "bank",
            json!({"brand": "Tulpenbank", "currency": "EUR", "bic": "CWTUNL01", "country": "NL",
                "accounts": {"pay": {"id": "pay", "owner": "sanne", "kind": "checking", "name": "Betaalrekening",
                    "holder": "SANNE DE VRIES", "iban": nl(1), "balance_cents": 500_000}}}),
        ),
        def(
            "rhein",
            "bank",
            json!({"brand": "Rheinbank", "currency": "EUR", "bic": "CWRHDE01", "country": "DE", "bank_code": "99000101",
                "accounts": {"coll": {"id": "coll", "owner": "treasury", "kind": "checking", "name": "Collections",
                    "holder": "ALIBABA.COM EUROPE COLLECTIONS (SIMULATED)", "iban": de(300_301), "balance_cents": 0}},
                "originators": {"service:alibaba": {"account": "coll", "reads": true, "sepa": true}}}),
        ),
        def(
            "wien",
            "bank",
            json!({"brand": "Wienbank", "currency": "EUR", "bic": "CWWIAT01"}),
        ),
        def(
            "nw",
            "bank",
            json!({"brand": "Northwind", "routing_number": "125000105"}),
        ),
        def("fed", "clearing", json!({})),
        def("eu", "sepa", json!({"brand": "EuroSettle"})),
        def(
            "ideal",
            "paybybank",
            json!({"brand": "iDEAL", "skin": "ideal", "countries": ["NL"]}),
        ),
        def(
            "sofort",
            "paybybank",
            json!({"brand": "Sofort", "skin": "sofort", "countries": ["de", "AT"]}),
        ),
        def(
            "trustly",
            "paybybank",
            json!({"brand": "Trustly", "skin": "trustly"}),
        ),
        def(
            "franc",
            "paybybank",
            json!({"brand": "Virement", "countries": ["FR"]}),
        ),
    ]
}
fn ctx(actor: &str, source: &str, tick: u64) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: source.into(),
        tick,
        seed: 1,
        instance: "x".into(),
    }
}
fn service(kind: &str) -> &'static dyn Service {
    match kind {
        "bank" => &BankService,
        "sepa" => &SepaService,
        "paybybank" => &PayByBankService,
        other => panic!("no {other} in this test"),
    }
}

/// The services, the clock and the timers they armed: what the kernel does, by hand.
struct Net {
    kinds: Vec<(String, String)>,
    states: std::collections::BTreeMap<String, Value>,
    timers: Vec<(u64, String, String)>,
    now: u64,
}
impl Net {
    fn new(now: u64) -> Net {
        let world = world();
        let mut net = Net {
            kinds: vec![],
            states: Default::default(),
            timers: vec![],
            now,
        };
        for d in world.iter().filter(|d| d.kind != "clearing") {
            let state = service(&d.kind)
                .initialize_in(d.initial_state.clone(), &ctx("", "", 0), &world)
                .unwrap();
            net.kinds.push((d.id.clone(), d.kind.clone()));
            net.states.insert(d.id.clone(), state);
        }
        net
    }
    fn svc(&self, node: &str) -> &'static dyn Service {
        service(&self.kinds.iter().find(|(id, _)| id == node).unwrap().1)
    }
    /// One request from `from` (a node) to the service its host names, and everything
    /// that follows from it.
    fn send(&mut self, actor: &str, from: &str, r: &HttpRequest) -> HttpResponse {
        let host = r
            .url
            .trim_start_matches("http://")
            .split(['/', '?'])
            .next()
            .unwrap();
        let node = host.trim_end_matches(".example").to_owned();
        let svc = self.svc(&node);
        let mut state = self.states[&node].clone();
        let t = svc
            .handle_with_effects(&mut state, &ctx(actor, from, self.now), r)
            .unwrap();
        self.states.insert(node.clone(), state);
        self.run(actor, &node, t.effects);
        t.response
    }
    fn run(&mut self, actor: &str, node: &str, effects: Vec<ServiceEffect>) {
        for e in effects {
            match e {
                ServiceEffect::Http {
                    request,
                    reply_token,
                } => {
                    let answer = self.send(actor, node, &request);
                    self.told(
                        actor,
                        node,
                        &reply_token,
                        ServiceEffectResult::Http { result: Ok(answer) },
                    );
                }
                ServiceEffect::Schedule {
                    delay_us, token, ..
                } => self
                    .timers
                    .push((self.now + delay_us, node.to_owned(), token)),
                other => panic!("{other:?}"),
            }
        }
    }
    fn told(&mut self, actor: &str, node: &str, token: &str, result: ServiceEffectResult) {
        let svc = self.svc(node);
        let mut state = self.states[node].clone();
        let effects = svc
            .on_effect(&mut state, &ctx(actor, node, self.now), token, &result)
            .unwrap();
        self.states.insert(node.to_owned(), state);
        self.run(actor, node, effects);
    }
    /// Moves the clock to `tick`, firing every timer due on the way at its own time.
    fn advance_to(&mut self, tick: u64) {
        loop {
            self.timers.sort();
            let Some(at) = self.timers.first().map(|t| t.0).filter(|at| *at <= tick) else {
                break;
            };
            let (_, node, token) = self.timers.remove(0);
            self.now = at;
            self.told(
                "",
                &node,
                &token,
                ServiceEffectResult::Timer { data: Value::Null },
            );
        }
        self.now = tick;
    }
    fn post(&mut self, actor: &str, from: &str, url: &str, body: Value) -> HttpResponse {
        let mut r = HttpRequest::get(url);
        r.method = "POST".into();
        r.headers
            .insert("content-type".into(), "application/json".into());
        r.body = serde_json::to_vec(&body).unwrap();
        self.send(actor, from, &r)
    }
    fn get(&mut self, actor: &str, url: &str) -> HttpResponse {
        self.send(actor, "laptop", &HttpRequest::get(url))
    }
    fn balance(&self, bank: &str, account: &str) -> i64 {
        self.states[bank]["accounts"][account]["balance_cents"]
            .as_i64()
            .unwrap()
    }
    fn feed(&mut self, actor: &str, bank: &str, account: &str) -> Vec<Value> {
        let r = self.get(actor, &format!("http://{bank}.example/api/feed/{account}"));
        assert_eq!(r.status, 200, "{}", text_of(&r));
        json_of(&r)["transactions"].as_array().unwrap().clone()
    }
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
fn pay(to: &str, amount: &str, instant: bool) -> Value {
    json!({"account": "pay", "iban": to, "name": "Alibaba.com Europe Collections",
           "amount": amount, "reference": "ORDER 30007", "instant": instant})
}

#[test]
fn the_operators_participants_are_the_banks_with_a_bic() {
    let net = Net::new(0);
    let eu = &net.states["eu"];
    let bics: Vec<&String> = eu["participants"].as_object().unwrap().keys().collect();
    assert_eq!(bics, ["CWRHDE01", "CWTUNL01", "CWWIAT01"]);
    assert_eq!(
        eu["participants"]["CWRHDE01"],
        json!({"bic": "CWRHDE01", "name": "Rheinbank", "host": "rhein.example", "node": "rhein",
               "country": "DE", "bank_code": "99000101"})
    );
    // A Dutch bank's code is the head of its BIC; the country is read from the BIC too.
    assert_eq!(eu["participants"]["CWTUNL01"]["bank_code"], "CWTU");
    assert_eq!(eu["participants"]["CWWIAT01"]["country"], "AT");
    assert_eq!(net.states["tulp"]["sepa_operator"]["host"], "eu.example");
    assert!(net.states["nw"].get("sepa_operator").is_none());
}

#[test]
fn an_ordinary_transfer_is_credited_at_the_window_on_the_next_business_day() {
    // Friday 15:00: the bank's 16:00 cut-off, then the operator's Monday 07:00 window.
    let friday = time::tick_at(1, 15 * 60);
    let mut net = Net::new(friday);
    let r = net.post(
        "sanne",
        "laptop",
        "http://tulp.example/api/sepa",
        pay(&de(300_301), "1,234.56", false),
    );
    assert_eq!(r.status, 200, "{}", text_of(&r));
    assert_eq!(json_of(&r)["status"], "scheduled");
    assert_eq!(json_of(&r)["submit_at"], time::tick_at(1, 16 * 60));
    assert_eq!(net.balance("tulp", "pay"), 500_000);
    assert_eq!(
        net.states["tulp"]["accounts"]["pay"]["available_cents"],
        500_000 - 123_456
    );
    net.advance_to(time::tick_at(1, 16 * 60));
    assert_eq!(net.states["tulp"]["sepa"]["sepa-1"]["status"], "sent");
    let eu = net.states["eu"].clone();
    let entry = &eu["transfers"]["SCT000000001"];
    assert_eq!(entry["status"], "accepted");
    assert_eq!(entry["window"], "2026-09-21-0700");
    assert_eq!(
        entry["transfer"]["creditor_bic"], "CWRHDE01",
        "read from the IBAN"
    );
    assert_eq!(eu["windows"]["2026-09-21-0700"]["total_cents"], 123_456);
    // Through the weekend nothing has moved.
    net.advance_to(time::tick_at(4, 6 * 60 + 59));
    assert_eq!(net.balance("rhein", "coll"), 0);
    assert_eq!(net.balance("tulp", "pay"), 500_000);
    net.advance_to(time::tick_at(4, 7 * 60));
    assert_eq!(net.balance("rhein", "coll"), 123_456);
    assert_eq!(net.balance("tulp", "pay"), 500_000 - 123_456);
    assert_eq!(
        net.states["tulp"]["accounts"]["pay"]["available_cents"],
        500_000 - 123_456
    );
    assert_eq!(net.states["tulp"]["sepa"]["sepa-1"]["status"], "settled");
    let eu = &net.states["eu"];
    assert_eq!(eu["transfers"]["SCT000000001"]["status"], "settled");
    assert_eq!(eu["windows"]["2026-09-21-0700"]["status"], "settled");
    assert_eq!(eu["positions"]["CWRHDE01"], 123_456);
    assert_eq!(eu["positions"]["CWTUNL01"], -123_456);
    // The collections account's feed says who paid, for what, and where a refund goes.
    let lines = net.feed("service:alibaba", "rhein", "coll");
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    assert_eq!(line["description"], "SEPA FROM SANNE DE VRIES");
    assert_eq!(line["kind"], "sepa");
    assert_eq!(line["memo"], "ORDER 30007");
    assert_eq!(line["reference"], "CWTUNL01-0000001");
    assert_eq!(line["counterparty"], nl(1));
    assert_eq!(line["amount_cents"], 123_456);
    assert_eq!(line["date"], "2026-09-21");
    assert_eq!(line["pending"], false);
    let list = json_of(&net.get("service:alibaba", "http://rhein.example/api/sepa"));
    assert_eq!(list[0]["direction"], "in");
    assert_eq!(list[0]["status"], "received");
    assert_eq!(list[0]["transfer"]["tx_id"], "SCT000000001");
    // The marketplace refunds it under its agreement, instantly: back at once.
    let r = net.post(
        "service:alibaba",
        "alibaba",
        "http://rhein.example/api/sepa",
        json!({"iban": nl(1), "name": "Sanne de Vries", "amount_cents": 123_456,
               "reference": "REFUND ORDER 30007", "instant": true}),
    );
    assert_eq!(r.status, 200, "{}", text_of(&r));
    assert_eq!(net.balance("tulp", "pay"), 500_000);
    assert_eq!(net.balance("rhein", "coll"), 0);
    let lines = net.feed("sanne", "tulp", "pay");
    let last = lines.last().unwrap();
    assert_eq!(
        last["description"],
        "SEPA FROM ALIBABA.COM EUROPE COLLECTIONS (SIMULATED)"
    );
    assert_eq!(last["memo"], "REFUND ORDER 30007");
    assert_eq!(net.states["eu"]["positions"]["CWTUNL01"], 0);
}

#[test]
fn an_instant_transfer_is_credited_at_once_at_any_hour() {
    // Sunday 03:00: no business day, no window, and it does not matter.
    let sunday = time::tick_at(3, 3 * 60);
    let mut net = Net::new(sunday);
    let r = net.post(
        "sanne",
        "laptop",
        "http://tulp.example/api/sepa",
        pay(&de(300_301), "99.90", true),
    );
    assert_eq!(r.status, 200, "{}", text_of(&r));
    assert!(net.timers.is_empty());
    assert_eq!(net.balance("tulp", "pay"), 500_000 - 9_990);
    assert_eq!(net.balance("rhein", "coll"), 9_990);
    assert_eq!(net.states["tulp"]["sepa"]["sepa-1"]["status"], "completed");
    assert_eq!(
        net.states["tulp"]["sepa"]["sepa-1"]["transfer"]["tx_id"],
        "SCT000000001"
    );
    assert_eq!(
        net.states["eu"]["transfers"]["SCT000000001"]["status"],
        "delivered"
    );
    let line = net.feed("treasury", "rhein", "coll")[0].clone();
    assert_eq!(line["description"], "SEPA FROM SANNE DE VRIES");
    assert_eq!(line["tick"], sunday);
    assert_eq!(line["reference"], "CWTUNL01-0000001");
}

#[test]
fn a_transfer_for_an_iban_nobody_holds_comes_back_with_the_reason() {
    let thursday = 0;
    let mut net = Net::new(thursday);
    // Instant, to an IBAN of the German bank that no account has: returned at once.
    let r = net.post(
        "sanne",
        "laptop",
        "http://tulp.example/api/sepa",
        pay(&de(42), "10", true),
    );
    assert_eq!(r.status, 200, "{}", text_of(&r));
    assert_eq!(net.balance("tulp", "pay"), 500_000);
    let rec = net.states["tulp"]["sepa"]["sepa-1"].clone();
    assert_eq!(rec["status"], "returned");
    assert_eq!(rec["return_code"], "AC01");
    assert_eq!(rec["return_reason"], "Incorrect account number");
    let lines = net.feed("sanne", "tulp", "pay");
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["amount_cents"], -1_000);
    assert_eq!(
        lines[1]["description"],
        "SEPA RETURN ALIBABA.COM EUROPE COLLECTIONS"
    );
    assert_eq!(
        lines[1]["memo"],
        "AC01 Incorrect account number: ORDER 30007"
    );
    assert_eq!(lines[1]["amount_cents"], 1_000);
    assert_eq!(net.states["eu"]["positions"]["CWTUNL01"], 0);
    let there = net.states["rhein"]["sepa"]["sepa-1"].clone();
    assert_eq!(
        (&there["direction"], &there["status"]),
        (&json!("in"), &json!("returned"))
    );
    // Ordinary, the same: it settles on Friday and the return follows at once.
    net.post(
        "sanne",
        "laptop",
        "http://tulp.example/api/sepa",
        pay(&de(42), "20", false),
    );
    net.advance_to(time::tick_at(1, 7 * 60));
    assert_eq!(net.states["tulp"]["sepa"]["sepa-2"]["status"], "returned");
    assert_eq!(net.balance("tulp", "pay"), 500_000);
    assert_eq!(
        net.states["tulp"]["accounts"]["pay"]["available_cents"],
        500_000
    );
    // To a bank nobody answers for: instant is refused and reversed, ordinary is
    // rejected in the file's answer and its hold released.
    let nowhere = iban::compose("DE", "990009990000000001").unwrap();
    net.post(
        "sanne",
        "laptop",
        "http://tulp.example/api/sepa",
        pay(&nowhere, "30", true),
    );
    let rec = net.states["tulp"]["sepa"]["sepa-3"].clone();
    assert_eq!(rec["status"], "rejected");
    assert_eq!(rec["return_code"], "RC01");
    assert!(
        rec["return_reason"]
            .as_str()
            .unwrap()
            .starts_with("no SEPA participant answers for DE"),
        "{rec}"
    );
    net.post(
        "sanne",
        "laptop",
        "http://tulp.example/api/sepa",
        pay(&nowhere, "40", false),
    );
    net.advance_to(time::tick_at(1, 10 * 60));
    let rec = net.states["tulp"]["sepa"]["sepa-4"].clone();
    assert_eq!(rec["status"], "rejected");
    assert_eq!(rec["return_reason"], "Bank identifier incorrect");
    assert_eq!(net.balance("tulp", "pay"), 500_000);
    assert_eq!(
        net.states["tulp"]["accounts"]["pay"]["available_cents"],
        500_000
    );
    assert!(net.states["tulp"]["holds"]
        .as_object()
        .unwrap()
        .values()
        .all(|h| h["status"] == "released"));
}

#[test]
fn the_operator_takes_messages_only_from_the_node_of_the_bank_they_claim() {
    let saturday = time::tick_at(2, 12 * 60);
    let mut net = Net::new(saturday);
    let t = SepaTransfer {
        end_to_end: "CWTUNL01-0000009".into(),
        amount_cents: 500,
        debtor_bic: "CWTUNL01".into(),
        debtor_iban: nl(1),
        debtor_name: "S".into(),
        creditor_iban: de(300_301),
        creditor_name: "C".into(),
        instant: true,
        ..Default::default()
    };
    let file = SepaFile {
        bic: "CWTUNL01".into(),
        transfers: vec![SepaTransfer {
            end_to_end: "CWTUNL01-0000010".into(),
            instant: false,
            ..t.clone()
        }],
    };
    for from in ["rhein", "laptop", "nw"] {
        let r = net.post(
            "x",
            from,
            "http://eu.example/sepa/instant",
            serde_json::to_value(&t).unwrap(),
        );
        assert_eq!(r.status, 403, "{from}");
        let r = net.post(
            "x",
            from,
            "http://eu.example/sepa/files",
            serde_json::to_value(&file).unwrap(),
        );
        assert_eq!(r.status, 403, "{from}");
    }
    assert_eq!(net.balance("rhein", "coll"), 0);
    // From its own node: the instant one is passed on, and passed on once.
    for _ in 0..2 {
        let r = net.post(
            "x",
            "tulp",
            "http://eu.example/sepa/instant",
            serde_json::to_value(&t).unwrap(),
        );
        assert_eq!(r.status, 200);
        assert_eq!(json_of(&r)["tx_id"], "SCT000000001");
    }
    assert_eq!(net.balance("rhein", "coll"), 500);
    // A file on Saturday settles on Monday at 07:00, and a file is taken once.
    for accepted in [1, 0] {
        let r = net.post(
            "x",
            "tulp",
            "http://eu.example/sepa/files",
            serde_json::to_value(&file).unwrap(),
        );
        assert_eq!(json_of(&r)["accepted"], accepted);
        assert_eq!(json_of(&r)["window"], "2026-09-21-0700");
    }
    assert_eq!(net.timers.len(), 1);
    assert_eq!(net.timers[0].0, time::tick_at(4, 7 * 60));
    // A BIC nobody has, named outright, and no amount.
    let mut wrong = t.clone();
    wrong.end_to_end = "CWTUNL01-0000011".into();
    wrong.creditor_bic = "NOBODYXX".into();
    let r = net.post(
        "x",
        "tulp",
        "http://eu.example/sepa/instant",
        serde_json::to_value(&wrong).unwrap(),
    );
    assert_eq!(r.status, 400);
    assert_eq!(json_of(&r)["code"], "RC01");
    wrong.creditor_bic.clear();
    wrong.amount_cents = 0;
    let r = net.post(
        "x",
        "tulp",
        "http://eu.example/sepa/instant",
        serde_json::to_value(&wrong).unwrap(),
    );
    assert_eq!(json_of(&r)["code"], "AM01");
    // The operations page reads, validates and has no dead control.
    let page = dom(&net.get("sanne", "http://eu.example/"));
    assert_eq!(text(&page, "title"), "EuroSettle");
    assert!(text(&page, "today").ends_with("no settlement today"));
    assert!(text(&page, "simulated").contains("Simulated"));
    assert!(text(&page, "p-CWRHDE01").contains("€5.00"));
    assert!(text(&page, "win-2026-09-21-0700").contains("open"));
    assert_eq!(
        text(&page, "instant-count"),
        "1 instant transfers and returns carried"
    );
    let mut state = net.states["eu"].clone();
    let mut call = |method: &str, path: &str| {
        let mut r = HttpRequest::get(format!("http://eu.example{path}"));
        r.method = method.to_ascii_uppercase();
        let response = SepaService
            .handle(&mut state, &ctx("sanne", "laptop", saturday), &r)
            .unwrap();
        (
            response.status,
            String::from_utf8_lossy(&response.body).into_owned(),
        )
    };
    let faults = audit::Sweep::new(&["/"], &mut call).run();
    assert!(faults.is_empty(), "{faults:#?}");
    for path in [
        "/api/participants",
        "/api/windows",
        "/api/transfers/SCT000000001",
    ] {
        assert_eq!(
            net.get("sanne", &format!("http://eu.example{path}")).status,
            200
        );
    }
}

const ASK: &str = "name=Alibaba.com+Europe+Collections&amount=123.45&reference=ORDER+30007\
                   &merchant=Alibaba.com&return=http%3A%2F%2Falibaba.com%2Fpay%2F7";

#[test]
fn a_pay_by_bank_page_hands_the_buyer_to_a_bank_of_a_country_the_brand_serves() {
    let mut net = Net::new(0);
    let query = format!("iban={}&{ASK}", de(300_301));
    for (brand, name, skin, bics) in [
        ("ideal", "iDEAL", "skin-ideal", vec!["cwtunl01"]),
        (
            "sofort",
            "Sofort",
            "skin-sofort",
            vec!["cwrhde01", "cwwiat01"],
        ),
        (
            "trustly",
            "Trustly",
            "skin-trustly",
            vec!["cwrhde01", "cwtunl01", "cwwiat01"],
        ),
    ] {
        let host = format!("http://{brand}.example");
        let r = net.get("sanne", &format!("{host}/pay?{query}"));
        assert_eq!(r.status, 200, "{brand}");
        let page = dom(&r);
        let body = page
            .descendants(Document::ROOT)
            .find(|n| page.is(*n, "body"))
            .unwrap();
        assert_eq!(page.attr(body, "class"), Some(skin));
        assert_eq!(text(&page, "brand"), name);
        assert_eq!(text(&page, "lead"), format!("Pay with {name}"));
        assert_eq!(
            text(&page, "pay-ask"),
            "Pay Alibaba.com €123.45, reference ORDER 30007"
        );
        assert_eq!(
            text(&page, "pay-payee"),
            format!(
                "To Alibaba.com Europe Collections, IBAN {}",
                iban::pretty(&de(300_301))
            )
        );
        assert!(text(&page, "foot").contains("simulated"), "{brand}");
        assert_eq!(
            page.attr(node(&page, "pay-cancel"), "href"),
            Some("http://alibaba.com/pay/7")
        );
        let offered: Vec<String> = page
            .descendants(node(&page, "banks"))
            .filter(|n| page.is(*n, "a"))
            .map(|n| {
                page.attr(n, "id")
                    .unwrap()
                    .trim_start_matches("bank-")
                    .to_owned()
            })
            .collect();
        assert_eq!(offered, bics, "{brand}");
        assert!(page.by_id("pay-none").is_empty());
        // No two controls share a label.
        let mut labels: Vec<String> = page
            .descendants(Document::ROOT)
            .filter(|n| page.is(*n, "a"))
            .map(|n| page.text_content(n))
            .collect();
        let all = labels.len();
        labels.sort();
        labels.dedup();
        assert_eq!(labels.len(), all, "{brand}: {labels:?}");
        // The front page, and the count of payments started.
        let home = dom(&net.get("sanne", &format!("{host}/")));
        assert_eq!(text(&home, "home-count"), "1 payments started");
        assert_eq!(home.by_id("home-banks").len(), 1);
        for bic in &bics {
            node(&home, &format!("home-bank-{bic}"));
        }
        let mut state = net.states[brand].clone();
        let mut call = |method: &str, path: &str| {
            let mut r = HttpRequest::get(format!("{host}{path}"));
            r.method = method.to_ascii_uppercase();
            let response = PayByBankService
                .handle(&mut state, &ctx("sanne", "laptop", 0), &r)
                .unwrap();
            (
                response.status,
                String::from_utf8_lossy(&response.body).into_owned(),
            )
        };
        let seeds = ["/".to_owned(), format!("/pay?{query}"), "/pay".to_owned()];
        let seeds: Vec<&str> = seeds.iter().map(String::as_str).collect();
        let faults = audit::Sweep::new(&seeds, &mut call).run();
        assert!(faults.is_empty(), "{brand}: {faults:#?}");
    }
    // The link is the bank's approval page with the same request, and the bank reads it
    // as the provider showed it.
    let page = dom(&net.get("sanne", &format!("http://ideal.example/pay?{query}")));
    let link = page
        .attr(node(&page, "bank-cwtunl01"), "href")
        .unwrap()
        .to_owned();
    assert_eq!(
        link,
        format!(
            "http://tulp.example/sepa/approve?iban={}&{ASK}",
            de(300_301)
        )
    );
    assert_eq!(
        page.text_content(node(&page, "bank-cwtunl01")),
        "Tulpenbank"
    );
    let approve = dom(&net.get("sanne", &link));
    assert_eq!(
        text(&approve, "approve-ask"),
        "Pay Alibaba.com €123.45, reference ORDER 30007"
    );
    // Approving there pays the German collections account at once.
    let form = node(&approve, "sepa-approve");
    let fields: Vec<(String, String)> = approve
        .descendants(form)
        .filter_map(|n| {
            Some((
                approve.attr(n, "name")?.to_owned(),
                approve.attr(n, "value").unwrap_or("").to_owned(),
            ))
        })
        .collect();
    let mut r = HttpRequest::get("http://tulp.example/sepa/approve");
    r.method = "POST".into();
    r.headers.insert(
        "content-type".into(),
        "application/x-www-form-urlencoded".into(),
    );
    r.body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish()
        .into_bytes();
    let done = dom(&net.send("sanne", "laptop", &r));
    assert_eq!(
        done.attr(node(&done, "sepa-return"), "href"),
        Some("http://alibaba.com/pay/7")
    );
    assert_eq!(net.balance("rhein", "coll"), 12_345);
    assert_eq!(net.balance("tulp", "pay"), 500_000 - 12_345);
    assert_eq!(
        net.feed("treasury", "rhein", "coll")[0]["memo"],
        "ORDER 30007"
    );
}

#[test]
fn a_brand_with_no_bank_or_a_request_it_cannot_start_says_so() {
    let mut net = Net::new(0);
    let query = format!("iban={}&{ASK}", de(300_301));
    // No French bank is on this network.
    let page = dom(&net.get("sanne", &format!("http://franc.example/pay?{query}")));
    assert!(text(&page, "pay-none").contains("No bank that works with Virement"));
    assert!(page.by_id("banks").is_empty());
    node(&page, "pay-ask");
    node(&page, "pay-cancel");
    let body = page
        .descendants(Document::ROOT)
        .find(|n| page.is(*n, "body"))
        .unwrap();
    assert_eq!(page.attr(body, "class"), Some("skin-plain"));
    // A request that cannot be paid starts nothing and is not counted.
    for (query, why) in [
        (
            format!("iban=DE00990001010000300301&{ASK}"),
            "IBAN is not valid",
        ),
        (
            format!("iban={}&name=X&amount=abc", de(1)),
            "is not an amount",
        ),
        (format!("iban={}&name=X", de(1)), "is not an amount"),
        (format!("iban={}&amount=5", de(1)), "is not named"),
        (String::new(), "IBAN is not valid"),
    ] {
        let r = net.get("sanne", &format!("http://ideal.example/pay?{query}"));
        assert_eq!(r.status, 200);
        let page = dom(&r);
        assert!(text(&page, "pay-invalid").contains(why), "{query}");
        assert!(page.by_id("banks").is_empty(), "{query}");
    }
    assert_eq!(net.states["ideal"]["started"], 0);
    // Cents are taken as they are, and a way back that is not a web address is no link.
    let page = dom(&net.get(
        "sanne",
        &format!(
            "http://ideal.example/pay?iban={}&name=X&amount_cents=705&return=javascript:1",
            de(1)
        ),
    ));
    assert_eq!(text(&page, "pay-ask"), "Pay X €7.05, reference none");
    assert!(page.by_id("pay-cancel").is_empty());
    assert!(page
        .attr(node(&page, "bank-cwtunl01"), "href")
        .unwrap()
        .contains("amount=7.05"));
    assert_eq!(net.states["ideal"]["started"], 1);
    let banks = json_of(&net.get("sanne", "http://ideal.example/api/banks"));
    assert_eq!(
        banks,
        json!({"CWTUNL01": {"bic": "CWTUNL01", "name": "Tulpenbank", "host": "tulp.example", "country": "NL"}})
    );
    assert_eq!(
        net.post("sanne", "laptop", "http://ideal.example/pay", json!({}))
            .status,
        405
    );
    assert!(PayByBankService
        .initialize(json!({"skin": "nonesuch"}), &ctx("", "", 0))
        .is_err());
}
