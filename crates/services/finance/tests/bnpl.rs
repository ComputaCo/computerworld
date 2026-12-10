//! A pay-later provider between two real banks and the real operator, with the network
//! played by hand: every effect a service returns is delivered to the service it names,
//! every timer fires at its tick, and nothing here writes a balance or a status to make a
//! later step pass. The provider (`klarna.test`) banks at Northwind (`nw.example`); the
//! buyer and the shop bank at Pinecrest (`pc.example`); the operator is `fed.example`.
use cw_finance_rails::time;
use cw_protocol::{HttpRequest, HttpResponse, ServiceDefinition};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_bank::BankService;
use cw_service_common::{audit, html};
use cw_service_finance::{BnplService, ClearingService};
use cw_web::dom::Document;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const HOST: &str = "klarna.test";
const DAY: u64 = time::US_PER_DAY;
const RETURN: &str = "http://shop.example/orders/77";

struct Net {
    now: u64,
    states: BTreeMap<&'static str, Value>,
    /// `(at, order of arming, host, token)`.
    timers: Vec<(u64, u64, &'static str, String)>,
    armed: u64,
    /// Every request one service made of another: who asked, and what.
    calls: Vec<(String, String, String)>,
}
/// The service at a host, its instance id and its node.
fn at(host: &str) -> (&'static dyn Service, &'static str, &'static str) {
    match host {
        "klarna.test" => (&BnplService, "klarna", "klarna"),
        "nw.example" => (&BankService, "nw", "nw"),
        "pc.example" => (&BankService, "pc", "pc"),
        "fed.example" => (&ClearingService, "fed", "fed"),
        other => panic!("no service at {other}"),
    }
}
fn host_of(url: &str) -> &'static str {
    ["klarna.test", "nw.example", "pc.example", "fed.example"]
        .into_iter()
        .find(|h| url.starts_with(&format!("http://{h}/")))
        .unwrap_or_else(|| panic!("no service answers {url}"))
}
fn provider(brand: &str, offers: Value, fee: i64) -> Value {
    json!({
        "brand": brand, "offers": offers, "default_limit_cents": 200_000,
        "late_fee_cents": fee, "late_fee_cap_bps": 2_500,
        "bank": {"host": "nw.example", "account": "settlement", "routing": "125000105",
                 "number": "5500880011", "holder": "KLARNA (SIMULATED)"},
        "merchants": {
            "shop": {"name": "Lab Shop", "principal": "service:shop", "routing": "321080408",
                     "account_number": "7700009009", "holder": "LAB SHOP LLC"},
            "typo": {"name": "Typo Traders", "principal": "service:typo", "routing": "321080409",
                     "account_number": "7700009009", "holder": "TYPO TRADERS"}},
        "customers": {"rich": {"limit_cents": 900_000}},
    })
}
impl Net {
    fn new(bnpl: Value, buyer_cents: i64) -> Self {
        let nw = json!({"brand": "Northwind", "routing_number": "125000105",
            "accounts": {"settlement": {"id": "settlement", "owner": "klarna-treasury",
                "kind": "checking", "name": "Settlement", "holder": "KLARNA (SIMULATED)",
                "number": "5500880011", "balance_cents": 50_000_000, "ach_origination": true}},
            "originators": {"service:klarna": {"account": "settlement", "debits": true, "reads": true}}});
        let pc = json!({"brand": "Pinecrest", "routing_number": "321080408",
            "accounts": {
                "bo-chk": {"id": "bo-chk", "owner": "bo", "kind": "checking", "name": "Checking",
                    "holder": "BO LARK", "number": "6600015521", "balance_cents": buyer_cents},
                "shop-funds": {"id": "shop-funds", "owner": "shopkeeper", "kind": "checking",
                    "name": "Receipts", "holder": "LAB SHOP LLC", "number": "7700009009",
                    "balance_cents": 1_000_000}}});
        let def = |id: &str, kind: &str, domain: &str, state: &Value| -> ServiceDefinition {
            serde_json::from_value(json!({"id": id, "kind": kind, "node": id,
                "domains": [domain], "initial_state": state}))
            .unwrap()
        };
        let world = vec![
            def("klarna", "bnpl", "klarna.test", &bnpl),
            def("nw", "bank", "nw.example", &nw),
            def("pc", "bank", "pc.example", &pc),
            def("fed", "clearing", "fed.example", &json!({})),
        ];
        let boot = ctx("", "", 0, "");
        let mut states = BTreeMap::new();
        for (host, seed) in [
            ("klarna.test", bnpl),
            ("nw.example", nw),
            ("pc.example", pc),
            ("fed.example", json!({})),
        ] {
            states.insert(host, at(host).0.initialize_in(seed, &boot, &world).unwrap());
        }
        Net {
            now: 0,
            states,
            timers: vec![],
            armed: 0,
            calls: vec![],
        }
    }
    /// One request, with everything it sets off that needs no waiting.
    fn request(&mut self, actor: &str, source: &str, r: &HttpRequest) -> HttpResponse {
        let host = host_of(&r.url);
        let (service, instance, _) = at(host);
        let mut state = self.states[host].clone();
        let t = service
            .handle_with_effects(&mut state, &ctx(actor, source, self.now, instance), r)
            .unwrap();
        self.states.insert(host, state);
        self.run(host, actor, t.effects);
        t.response
    }
    fn run(&mut self, host: &'static str, actor: &str, effects: Vec<ServiceEffect>) {
        let (service, instance, node) = at(host);
        for effect in effects {
            let (request, token, as_actor) = match effect {
                ServiceEffect::Http {
                    request,
                    reply_token,
                } => (request, reply_token, actor.to_owned()),
                ServiceEffect::HttpAsService {
                    request,
                    reply_token,
                } => (request, reply_token, format!("service:{instance}")),
                ServiceEffect::Schedule {
                    delay_us, token, ..
                } => {
                    self.armed += 1;
                    self.timers
                        .push((self.now + delay_us, self.armed, host, token));
                    continue;
                }
                ServiceEffect::Emit { .. } => continue,
            };
            self.calls.push((
                as_actor.clone(),
                request.method.clone(),
                request.url.clone(),
            ));
            let response = self.request(&as_actor, node, &request);
            let mut state = self.states[host].clone();
            let more = service
                .on_effect(
                    &mut state,
                    &ctx(&as_actor, node, self.now, instance),
                    &token,
                    &ServiceEffectResult::Http {
                        result: Ok(response),
                    },
                )
                .unwrap();
            self.states.insert(host, state);
            self.run(host, &as_actor, more);
        }
    }
    /// Lets the clock run to `tick`, firing every timer due on the way in order.
    fn until(&mut self, tick: u64) {
        loop {
            let next = self
                .timers
                .iter()
                .enumerate()
                .filter(|(_, t)| t.0 <= tick)
                .min_by_key(|(_, t)| (t.0, t.1))
                .map(|(i, _)| i);
            let Some(i) = next else { break };
            let (when, _, host, token) = self.timers.remove(i);
            self.now = self.now.max(when);
            let (service, instance, node) = at(host);
            let mut state = self.states[host].clone();
            let effects = service
                .on_effect(
                    &mut state,
                    &ctx("", node, self.now, instance),
                    &token,
                    &ServiceEffectResult::Timer { data: Value::Null },
                )
                .unwrap();
            self.states.insert(host, state);
            self.run(host, "", effects);
        }
        self.now = self.now.max(tick);
    }
    fn get(&mut self, actor: &str, path: &str) -> HttpResponse {
        self.request(
            actor,
            "laptop",
            &HttpRequest::get(format!("http://{HOST}{path}")),
        )
    }
    /// A form as a browser posts it.
    fn form(&mut self, actor: &str, path: &str, fields: &[(&str, &str)]) -> HttpResponse {
        let mut r = HttpRequest::get(format!("http://{HOST}{path}"));
        r.method = "POST".into();
        r.headers.insert(
            "content-type".into(),
            "application/x-www-form-urlencoded".into(),
        );
        r.body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish()
            .into_bytes();
        self.request(actor, "laptop", &r)
    }
    fn post(&mut self, actor: &str, url: &str, body: Value) -> HttpResponse {
        let r = HttpRequest::json("POST", url, &body).unwrap();
        self.request(actor, "laptop", &r)
    }
    fn link_bank(&mut self, actor: &str) {
        let r = self.form(
            actor,
            "/bank",
            &[
                ("routing", "321080408"),
                ("account_number", "6600015521"),
                ("holder", "Bo Lark"),
            ],
        );
        assert_eq!(r.status, 200, "{}", body(&r));
    }
    fn checkout(
        &mut self,
        actor: &str,
        merchant: &str,
        reference: &str,
        amount: &str,
        plan: &str,
    ) -> HttpResponse {
        self.form(
            actor,
            "/checkout",
            &[
                ("merchant", merchant),
                ("ref", reference),
                ("amount", amount),
                ("return", RETURN),
                ("plan", plan),
            ],
        )
    }
    fn bnpl(&self) -> &Value {
        &self.states[HOST]
    }
    fn plan(&self, id: &str) -> &Value {
        &self.bnpl()["plans"][id]
    }
    fn states_of(&self, id: &str) -> Vec<String> {
        self.plan(id)["instalments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["state"].as_str().unwrap().to_owned())
            .collect()
    }
    fn balance(&self, host: &str, account: &str) -> i64 {
        self.states[host]["accounts"][account]["balance_cents"]
            .as_i64()
            .unwrap()
    }
    /// The entries Northwind originated for the provider, oldest first.
    fn originated(&self) -> Vec<Value> {
        let mut v: Vec<Value> = self.states["nw.example"]["ach"]
            .as_object()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        v.retain(|r| r["side"] == "originated");
        v.sort_by_key(|r| r["id"].as_str().unwrap()[4..].parse::<u64>().unwrap());
        v
    }
    fn set_balance(&mut self, host: &'static str, account: &str, cents: i64) {
        let s = self.states.get_mut(host).unwrap();
        s["accounts"][account]["balance_cents"] = json!(cents);
        s["accounts"][account]["available_cents"] = json!(cents);
    }
}
fn ctx(actor: &str, source: &str, tick: u64, instance: &str) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: source.into(),
        tick,
        seed: 1,
        instance: instance.into(),
    }
}
fn body(r: &HttpResponse) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}
fn json_of(r: &HttpResponse) -> Value {
    serde_json::from_slice(&r.body).unwrap_or(Value::Null)
}
fn parsed(r: &HttpResponse) -> Document {
    let text = body(r);
    html::validate_strict(&text).unwrap_or_else(|e| panic!("strict validation: {e:?}"));
    cw_web::html::parse(&text)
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
fn klarna() -> Value {
    provider("Klarna", json!(["pay4", "pay30"]), 700)
}
/// `day` days after the world's first day (Thursday 2026-09-17), at `hh:mm`.
fn on(day: i64, hh: u32, mm: u32) -> u64 {
    time::tick_at(day, hh * 60 + mm)
}
const CHECKOUT: &str =
    "/checkout?merchant=shop&ref=PAY-77&amount=1179.24&return=http%3A%2F%2Fshop.example%2Forders%2F77";

#[test]
fn pay_in_4_pays_the_shop_in_full_and_collects_four_payments() {
    let mut n = Net::new(klarna(), 500_000);
    // Without a bank account the checkout asks for one, on the same page.
    let doc = parsed(&n.get("bo", CHECKOUT));
    assert_eq!(text(&doc, "checkout-merchant"), "Lab Shop");
    assert_eq!(text(&doc, "checkout-amount"), "$1,179.24");
    assert!(has(&doc, "link-bank") && has(&doc, "link-first"));
    assert!(!has(&doc, "plan-pay4"));
    let r = n.form(
        "bo",
        "/bank",
        &[
            ("routing", "321080408"),
            ("account_number", "6600015521"),
            ("holder", "Bo Lark"),
            ("merchant", "shop"),
            ("ref", "PAY-77"),
            ("amount", "1179.24"),
            ("return", RETURN),
        ],
    );
    let doc = parsed(&r);
    assert_eq!(r.status, 200);
    assert_eq!(text(&doc, "plan-pay4-go"), "Pay in 4: $294.81 today");
    assert_eq!(
        text(&doc, "plan-pay30-go"),
        "Pay in 30 days: $1,179.24 in 30 days"
    );
    assert!(!has(&doc, "link-bank"));
    // Thursday 09:00: the plan is approved.
    let r = n.checkout("bo", "shop", "PAY-77", "1179.24", "pay4");
    let doc = parsed(&r);
    assert_eq!(r.status, 200);
    assert_eq!(text(&doc, "approved"), "Approved");
    assert_eq!(
        text(&doc, "approved-first"),
        "First payment: $294.81 today, from your bank account ending 5521."
    );
    let back = doc.by_id("checkout-return")[0];
    assert_eq!(doc.attr(back, "href"), Some(RETURN));
    assert_eq!(doc.text_content(back), "Return to the merchant");
    let plan = n.plan("PL-1").clone();
    assert_eq!(plan["status"], "active");
    assert_eq!(plan["ref"], "PAY-77");
    let amounts: Vec<i64> = plan["instalments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["amount_cents"].as_i64().unwrap())
        .collect();
    assert_eq!(amounts, [29_481, 29_481, 29_481, 29_481]);
    let dues: Vec<&str> = plan["instalments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["due_date"].as_str().unwrap())
        .collect();
    assert_eq!(
        dues,
        ["2026-09-17", "2026-10-01", "2026-10-15", "2026-10-29"]
    );
    assert_eq!(
        n.states_of("PL-1"),
        ["processing", "scheduled", "scheduled", "scheduled"]
    );
    // Both entries reached the bank as the provider itself.
    assert_eq!(
        n.calls
            .iter()
            .filter(|c| *c
                == &(
                    "service:klarna".to_owned(),
                    "POST".to_owned(),
                    "http://nw.example/api/ach".to_owned()
                ))
            .count(),
        2
    );
    let sent = n.originated();
    let (credit, debit) = (&sent[0]["entry"], &sent[1]["entry"]);
    assert_eq!(credit["direction"], "credit");
    assert_eq!(credit["amount_cents"], 117_924);
    assert_eq!(credit["addenda"], "PAY-77");
    assert_eq!(credit["description"], "KLARNA");
    assert_eq!(credit["company_name"], "KLARNA (SIMULATED)");
    assert_eq!(credit["receiver_routing"], "321080408");
    assert_eq!(credit["receiver_account"], "7700009009");
    assert_eq!(credit["receiver_name"], "LAB SHOP LLC");
    assert_eq!(credit["effective_date"], "2026-09-18");
    assert_eq!(debit["direction"], "debit");
    assert_eq!(debit["amount_cents"], 29_481);
    assert_eq!(debit["receiver_account"], "6600015521");
    assert_eq!(debit["addenda"], "PL-1 1/4 Lab Shop");
    // The shop's service reads the plan under its own payment code.
    let view = json_of(&n.get("service:shop", "/api/merchant/plans/PAY-77"));
    assert_eq!(view["status"], "active");
    assert_eq!(view["amount_cents"], 117_924);
    assert_eq!(view["payout"]["status"], "scheduled");
    assert_eq!(view["payout"]["memo"], "PAY-77");
    assert_eq!(view["payout"]["trace"], credit["trace"]);
    // Friday 08:30 the operator settles both: the shop has all of it, the buyer paid a quarter.
    n.until(on(1, 8, 40));
    assert_eq!(n.balance("pc.example", "shop-funds"), 1_000_000 + 117_924);
    assert_eq!(n.balance("pc.example", "bo-chk"), 500_000 - 29_481);
    assert_eq!(
        n.balance("nw.example", "settlement"),
        50_000_000 - 117_924 + 29_481
    );
    // What the shop's bank feed shows: the provider's name, and the payment code in the memo.
    let feed = json_of(&n.request(
        "shopkeeper",
        "laptop",
        &HttpRequest::get("http://pc.example/api/feed/shop-funds"),
    ));
    let line = feed["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["amount_cents"] == 117_924)
        .expect("the shop's credit")
        .clone();
    assert_eq!(line["description"], "ACH CREDIT KLARNA (SIMULATED)");
    assert_eq!(
        line["memo"],
        format!("KLARNA PAY-77 trace {}", credit["trace"].as_str().unwrap())
    );
    assert_eq!(line["kind"], "ach");
    assert_eq!(line["reference"], credit["trace"]);
    assert_eq!(line["date"], "2026-09-18");
    assert_eq!(line["pending"], false);
    // The provider read its entries at 08:45; the debit can still come back until Tuesday.
    n.until(on(1, 9, 0));
    assert_eq!(n.plan("PL-1")["payout_status"], "settled");
    assert_eq!(n.states_of("PL-1")[0], "processing");
    n.until(on(5, 9, 0));
    assert_eq!(
        n.states_of("PL-1"),
        ["paid", "scheduled", "scheduled", "scheduled"]
    );
    // The plan's page, and paying nothing early: the rest go on their days.
    let doc = parsed(&n.get("bo", "/plans/PL-1"));
    assert_eq!(text(&doc, "lead"), "Plan PL-1");
    assert_eq!(text(&doc, "inst-1-state"), "paid");
    assert_eq!(text(&doc, "inst-2-due"), "Oct 1, 2026");
    assert_eq!(text(&doc, "pay-now-go"), "Pay now: $294.81");
    let doc = parsed(&n.get("bo", "/"));
    assert_eq!(text(&doc, "limit"), "Spending limit$2,000.00");
    assert_eq!(text(&doc, "available"), "Available to spend$1,115.57");
    assert_eq!(text(&doc, "plan-PL-1-status"), "active");
    n.until(on(15, 9, 0));
    assert_eq!(n.states_of("PL-1")[1], "processing");
    n.until(56 * DAY);
    assert_eq!(n.states_of("PL-1"), ["paid", "paid", "paid", "paid"]);
    assert_eq!(n.plan("PL-1")["status"], "completed");
    assert_eq!(n.balance("pc.example", "bo-chk"), 500_000 - 117_924);
    assert_eq!(n.balance("nw.example", "settlement"), 50_000_000);
    let sent = n.originated();
    assert_eq!(sent.len(), 5);
    let dates: Vec<&str> = sent[1..]
        .iter()
        .map(|r| r["entry"]["effective_date"].as_str().unwrap())
        .collect();
    assert_eq!(
        dates,
        ["2026-09-18", "2026-10-02", "2026-10-16", "2026-10-30"]
    );
    assert!(sent.iter().all(|r| r["status"] == "settled"));
    // Nothing is pending, so the provider stopped reading its bank.
    assert!(n.timers.is_empty(), "{:?}", n.timers);
    let view = json_of(&n.get("service:shop", "/api/merchant/plans/PAY-77"));
    assert_eq!(view["status"], "completed");
    assert_eq!(view["paid_cents"], 117_924);
    assert_eq!(view["outstanding_cents"], 0);
}

#[test]
fn pay_in_30_days_is_one_payment_a_month_on() {
    let mut n = Net::new(klarna(), 500_000);
    n.link_bank("bo");
    let r = n.checkout("bo", "shop", "PAY-30", "250", "pay30");
    assert_eq!(
        text(&parsed(&r), "approved-first"),
        "First payment: $250.00 on Oct 17, 2026, from your bank account ending 5521."
    );
    assert_eq!(n.originated().len(), 1, "only the shop's credit goes today");
    n.until(29 * DAY);
    assert_eq!(n.states_of("PL-1"), ["scheduled"]);
    assert_eq!(n.balance("pc.example", "bo-chk"), 500_000);
    // Saturday 17 October: the debit waits for Monday's cut-off and settles Tuesday.
    n.until(40 * DAY);
    assert_eq!(n.states_of("PL-1"), ["paid"]);
    assert_eq!(n.plan("PL-1")["status"], "completed");
    assert_eq!(n.balance("pc.example", "bo-chk"), 500_000 - 25_000);
    assert_eq!(n.originated()[1]["entry"]["effective_date"], "2026-10-20");
}

#[test]
fn a_plan_is_refused_for_each_reason() {
    let mut n = Net::new(provider("Afterpay", json!(["pay4"]), 800), 500_000);
    // No bank account yet.
    let r = n.checkout("bo", "shop", "A-1", "100", "pay4");
    assert_eq!(r.status, 400);
    assert_eq!(
        text(&parsed(&r), "refused-reason"),
        "link a bank account first"
    );
    n.link_bank("bo");
    let refused = |n: &mut Net, merchant: &str, reference: &str, amount: &str, plan: &str| {
        let r = n.checkout("bo", merchant, reference, amount, plan);
        assert_eq!(r.status, 400, "{merchant} {reference} {amount} {plan}");
        let doc = parsed(&r);
        assert!(!has(&doc, "approved"));
        assert_eq!(
            doc.attr(doc.by_id("checkout-back")[0], "href"),
            Some(RETURN)
        );
        text(&doc, "refused-reason")
    };
    assert_eq!(
        refused(&mut n, "nobody", "A-1", "100", "pay4"),
        "Afterpay does not know the merchant \"nobody\""
    );
    assert_eq!(
        refused(&mut n, "shop", "A-1", "100", "pay30"),
        "Afterpay does not offer the plan \"pay30\""
    );
    assert_eq!(
        refused(&mut n, "shop", "A-1", "2000.01", "pay4"),
        "$2,000.01 is over what you can spend now, $2,000.00"
    );
    assert_eq!(
        refused(&mut n, "shop", "A-1", "0.50", "pay4"),
        "the amount must be at least $1.00"
    );
    assert_eq!(
        refused(&mut n, "shop", "A-1", "ten", "pay4"),
        "\"ten\" is not an amount"
    );
    assert_eq!(
        refused(&mut n, "shop", "", "100", "pay4"),
        "the merchant did not say which payment this is"
    );
    assert!(n.bnpl()["plans"].as_object().unwrap().is_empty());
    assert!(n.originated().is_empty());
    // One plan per payment code; the limit counts what is still owed.
    assert_eq!(n.checkout("bo", "shop", "A-1", "1500", "pay4").status, 200);
    assert_eq!(
        refused(&mut n, "shop", "A-1", "10", "pay4"),
        "this payment already has a plan"
    );
    assert_eq!(
        refused(&mut n, "shop", "A-2", "500.01", "pay4"),
        "$500.01 is over what you can spend now, $500.00"
    );
    // The same refusals as JSON, and another person cannot take the code either.
    let r = n.post(
        "cy",
        &format!("http://{HOST}/api/checkout"),
        json!({"merchant": "shop", "ref": "A-1", "amount": "10", "plan": "pay4"}),
    );
    assert_eq!(r.status, 409, "{}", body(&r));
    // The buyer's own reload of the checkout shows the plan it already has.
    let doc = parsed(&n.get("bo", "/checkout?merchant=shop&ref=A-1&amount=1500"));
    assert_eq!(text(&doc, "approved"), "Approved");
    assert_eq!(
        doc.attr(doc.by_id("checkout-return")[0], "href"),
        Some(RETURN),
        "the address the plan was taken with"
    );
    // A person with a limit of their own.
    n.link_bank("rich");
    assert_eq!(
        n.checkout("rich", "shop", "A-9", "8999", "pay4").status,
        200
    );
    // Nobody is signed in; a service has no account.
    assert_eq!(n.checkout("", "shop", "A-3", "10", "pay4").status, 403);
    assert_eq!(n.get("service:shop", "/").status, 403);
}

#[test]
fn a_returned_debit_is_retried_once_then_the_plan_is_overdue_with_a_late_fee() {
    // $100.00 in the account; each payment is $150.00.
    let mut n = Net::new(klarna(), 10_000);
    n.link_bank("bo");
    assert_eq!(n.checkout("bo", "shop", "PAY-9", "600", "pay4").status, 200);
    // The shop is paid whatever becomes of the buyer's payment.
    n.until(on(1, 9, 0));
    assert_eq!(n.balance("pc.example", "shop-funds"), 1_000_000 + 60_000);
    assert_eq!(n.states_of("PL-1")[0], "processing");
    // Pinecrest returned it R01 on Friday; the return settles Monday 08:30.
    n.until(on(4, 9, 0));
    let plan = n.plan("PL-1").clone();
    assert_eq!(plan["instalments"][0]["state"], "failed");
    assert_eq!(plan["instalments"][0]["reason"], "R01 Insufficient funds");
    assert_eq!(plan["status"], "active", "one failure is not yet overdue");
    assert_eq!(plan["late_fee_cents"], 0);
    // A failed payment outstanding keeps the buyer from a new plan.
    let r = n.checkout("bo", "shop", "PAY-10", "50", "pay4");
    assert_eq!(
        text(&parsed(&r), "refused-reason"),
        "you have a missed payment; pay it before you start a new plan"
    );
    // Three days later (Thursday 08:45) it is sent again, and comes back again.
    n.until(on(7, 8, 0));
    assert_eq!(n.originated().len(), 2);
    n.until(on(7, 9, 0));
    assert_eq!(n.originated().len(), 3);
    assert_eq!(n.plan("PL-1")["instalments"][0]["attempts"], 2);
    n.until(on(12, 9, 0));
    let plan = n.plan("PL-1").clone();
    assert_eq!(plan["instalments"][0]["state"], "failed");
    assert_eq!(plan["status"], "overdue");
    assert_eq!(plan["late_fee_cents"], 700);
    assert_eq!(n.originated().len(), 3, "no third try on its own");
    let doc = parsed(&n.get("bo", "/plans/PL-1"));
    assert_eq!(text(&doc, "plan-status"), "overdue");
    assert_eq!(
        text(&doc, "plan-fee"),
        "Late fees: $7.00 charged, $7.00 still owed."
    );
    assert_eq!(text(&doc, "pay-now-go"), "Pay now: $157.00");
    assert_eq!(n.checkout("bo", "shop", "PAY-10", "50", "pay4").status, 400);
    let view = json_of(&n.get("service:shop", "/api/merchant/plans/PAY-9"));
    assert_eq!(view["status"], "overdue");
    assert_eq!(view["instalments"][0]["state"], "failed");
    // The day before the second payment the buyer has money again, and pays what is late.
    n.until(on(13, 9, 0));
    n.set_balance("pc.example", "bo-chk", 200_000);
    let r = n.form("bo", "/plans/PL-1/pay", &[]);
    let doc = parsed(&r);
    assert_eq!(r.status, 200);
    assert_eq!(
        text(&doc, "notice"),
        "We are taking $157.00 from your bank account ending 5521."
    );
    assert!(!has(&doc, "pay-now") || text(&doc, "pay-now-go") == "Pay now: $150.00");
    assert_eq!(
        n.plan("PL-1")["status"],
        "overdue",
        "until the money has stayed"
    );
    n.until(on(19, 9, 0));
    let plan = n.plan("PL-1").clone();
    assert_eq!(plan["instalments"][0]["state"], "paid");
    assert_eq!(plan["late_fee_paid_cents"], 700);
    assert_eq!(plan["status"], "active");
    // With nothing late the buyer may buy again.
    assert_eq!(n.checkout("bo", "shop", "PAY-10", "50", "pay4").status, 200);
    n.until(70 * DAY);
    assert_eq!(n.plan("PL-1")["status"], "completed");
    assert_eq!(n.plan("PL-2")["status"], "completed");
    // The provider collected the order, the second order and the fee; the bank's own
    // returned-item fees are the buyer's and the bank's affair.
    assert_eq!(n.balance("nw.example", "settlement"), 50_000_000 + 700);
}

#[test]
fn late_fees_stop_at_a_quarter_of_the_order() {
    // A $20.00 order: four payments of $5.00, and at most $5.00 of late fees.
    let mut n = Net::new(klarna(), 0);
    n.link_bank("bo");
    assert_eq!(n.checkout("bo", "shop", "PAY-5", "20", "pay4").status, 200);
    n.until(80 * DAY);
    let plan = n.plan("PL-1").clone();
    assert_eq!(
        n.states_of("PL-1"),
        ["failed", "failed", "failed", "failed"]
    );
    assert_eq!(plan["late_fee_cents"], 500);
    assert_eq!(plan["status"], "overdue");
    // Each payment was sent twice and no more.
    assert_eq!(n.originated().len(), 1 + 8);
}

#[test]
fn a_refund_cancels_what_is_owed_newest_first_and_returns_what_was_paid() {
    let mut n = Net::new(klarna(), 500_000);
    n.link_bank("bo");
    assert_eq!(
        n.checkout("bo", "shop", "PAY-77", "1179.24", "pay4").status,
        200
    );
    n.until(on(5, 9, 0));
    assert_eq!(n.states_of("PL-1")[0], "paid");
    // $300.00 back before the second payment: the fourth goes, and $5.19 of the third.
    let refund = |n: &mut Net, cents: i64| {
        n.post(
            "service:shop",
            &format!("http://{HOST}/api/merchant/refunds"),
            json!({"ref": "PAY-77", "amount_cents": cents}),
        )
    };
    let r = refund(&mut n, 30_000);
    assert_eq!(r.status, 200, "{}", body(&r));
    let answer = json_of(&r);
    assert_eq!(answer["refund_cents"], 30_000);
    assert_eq!(answer["cancelled_cents"], 30_000);
    assert_eq!(answer["returned_cents"], 0);
    assert_eq!(answer["return_entry"], Value::Null);
    assert_eq!(answer["owed_by_merchant_cents"], 30_000);
    assert_eq!(answer["memo"], "REFUND PAY-77");
    assert_eq!(answer["pay_to"]["routing"], "125000105");
    assert_eq!(answer["pay_to"]["account_number"], "5500880011");
    assert_eq!(
        n.states_of("PL-1"),
        ["paid", "scheduled", "scheduled", "cancelled"]
    );
    assert_eq!(
        n.plan("PL-1")["instalments"][2]["amount_cents"],
        29_481 - 519
    );
    assert_eq!(
        n.originated().len(),
        2,
        "nothing was paid of it, so nothing is sent back"
    );
    // More than is left is refused.
    assert_eq!(refund(&mut n, 87_925).status, 400);
    // The shop sends the money back by its own ACH credit, named by the memo.
    let r = n.post(
        "shopkeeper",
        "http://pc.example/api/ach",
        json!({"account": "shop-funds", "routing": "125000105", "account_number": "5500880011",
               "name": "KLARNA (SIMULATED)", "amount_cents": 30_000, "description": "REFUND",
               "memo": "REFUND PAY-77"}),
    );
    assert_eq!(r.status, 200, "{}", body(&r));
    assert_eq!(n.bnpl()["merchants"]["shop"]["owed_cents"], 30_000);
    n.until(on(8, 9, 0));
    let shop = json_of(&n.get("service:shop", "/api/merchant/account"));
    assert_eq!(shop["owed_cents"], 0, "{shop}");
    assert_eq!(shop["received_cents"], 30_000);
    assert_eq!(shop["refunds"]["PAY-77"], 0);
    // The rest are collected on their days; then the shop refunds everything that is left.
    n.until(56 * DAY);
    assert_eq!(n.states_of("PL-1"), ["paid", "paid", "paid", "cancelled"]);
    assert_eq!(n.plan("PL-1")["status"], "completed");
    let paid = 117_924 - 30_000;
    assert_eq!(n.balance("pc.example", "bo-chk"), 500_000 - paid);
    let r = refund(&mut n, paid);
    let answer = json_of(&r);
    assert_eq!(answer["cancelled_cents"], 0);
    assert_eq!(answer["returned_cents"], paid);
    assert_eq!(answer["status"], "refunded");
    let back = n.originated().last().unwrap()["entry"].clone();
    assert_eq!(back["direction"], "credit");
    assert_eq!(back["amount_cents"], paid);
    assert_eq!(back["receiver_account"], "6600015521");
    assert_eq!(back["description"], "REFUND");
    assert_eq!(back["addenda"], "PL-1 PAY-77");
    assert_eq!(refund(&mut n, 1).status, 400, "nothing is left to refund");
    n.until(60 * DAY);
    assert_eq!(n.balance("pc.example", "bo-chk"), 500_000);
    let doc = parsed(&n.get("bo", "/plans/PL-1"));
    assert_eq!(text(&doc, "plan-status"), "refunded");
    assert_eq!(
        text(&doc, "plan-refunded"),
        "Refunded by the shop: $1,179.24, of which $879.24 went back to your bank account."
    );
    assert!(!has(&doc, "pay-now"));
    assert_eq!(n.bnpl()["merchants"]["shop"]["owed_cents"], paid);
}

#[test]
fn only_a_merchants_own_service_reads_and_refunds_its_plans() {
    let mut n = Net::new(klarna(), 500_000);
    n.link_bank("bo");
    assert_eq!(n.checkout("bo", "shop", "PAY-1", "100", "pay4").status, 200);
    let before = n.bnpl().clone();
    for who in ["bo", "shopkeeper", "", "service:alibaba", "service:klarna"] {
        assert_eq!(n.get(who, "/api/merchant/plans/PAY-1").status, 403, "{who}");
        assert_eq!(n.get(who, "/api/merchant/account").status, 403, "{who}");
        let r = n.post(
            who,
            &format!("http://{HOST}/api/merchant/refunds"),
            json!({"ref": "PAY-1", "amount_cents": 100}),
        );
        assert_eq!(r.status, 403, "{who}");
    }
    // Another merchant's service is a merchant, but the plan is not its own.
    assert_eq!(
        n.get("service:typo", "/api/merchant/plans/PAY-1").status,
        404
    );
    let r = n.post(
        "service:typo",
        &format!("http://{HOST}/api/merchant/refunds"),
        json!({"ref": "PAY-1", "amount_cents": 100}),
    );
    assert_eq!(r.status, 404);
    assert_eq!(*n.bnpl(), before);
    assert_eq!(
        n.get("service:shop", "/api/merchant/plans/PAY-1").status,
        200
    );
    assert_eq!(
        n.get("service:shop", "/api/merchant/plans/PAY-2").status,
        404
    );
    // A buyer sees only their own plans.
    assert_eq!(n.get("cy", "/plans/PL-1").status, 404);
    assert_eq!(n.get("cy", "/api/plans/PL-1").status, 404);
    assert_eq!(json_of(&n.get("cy", "/api/plans")), json!([]));
    assert_eq!(n.form("cy", "/plans/PL-1/pay", &[]).status, 403);
    assert_eq!(
        json_of(&n.get("bo", "/api/account"))["available_cents"],
        190_000
    );
}

#[test]
fn a_shop_the_bank_cannot_pay_gets_no_plan_and_the_buyer_owes_nothing() {
    // The shop registered a routing number with a typo: Northwind refuses the credit.
    let mut n = Net::new(klarna(), 500_000);
    n.link_bank("bo");
    assert_eq!(n.checkout("bo", "typo", "T-1", "400", "pay4").status, 200);
    let plan = n.plan("PL-1").clone();
    assert_eq!(plan["status"], "cancelled");
    assert_eq!(plan["payout_status"], "refused");
    n.until(60 * DAY);
    assert!(n.states_of("PL-1").iter().all(|s| s == "cancelled"));
    assert!(n.originated().is_empty());
    assert_eq!(n.balance("pc.example", "bo-chk"), 500_000);
    assert_eq!(
        json_of(&n.get("bo", "/api/account"))["available_cents"],
        200_000
    );
}

fn refund_of(n: &mut Net, reference: &str, cents: i64) -> Value {
    let r = n.post(
        "service:shop",
        &format!("http://{HOST}/api/merchant/refunds"),
        json!({"ref": reference, "amount_cents": cents}),
    );
    assert_eq!(r.status, 200, "{}", body(&r));
    json_of(&r)
}
/// The provider's timers that have not fired.
fn waiting(n: &Net) -> Vec<String> {
    n.timers
        .iter()
        .filter(|t| t.2 == HOST)
        .map(|t| t.3.clone())
        .collect()
}

#[test]
fn a_refund_that_meets_a_debit_on_its_way_waits_until_the_debit_is_final() {
    // The first payment's debit left a minute ago; the shop refunds the whole order.
    let mut n = Net::new(klarna(), 500_000);
    n.link_bank("bo");
    assert_eq!(n.checkout("bo", "shop", "PAY-9", "400", "pay4").status, 200);
    assert_eq!(n.states_of("PL-1")[0], "processing");
    let answer = refund_of(&mut n, "PAY-9", 40_000);
    assert_eq!(answer["cancelled_cents"], 30_000);
    assert_eq!(answer["held_cents"], 10_000);
    assert_eq!(answer["returned_cents"], 0);
    assert_eq!(answer["return_entry"], Value::Null);
    assert_eq!(
        n.states_of("PL-1"),
        ["processing", "cancelled", "cancelled", "cancelled"]
    );
    assert_eq!(n.plan("PL-1")["status"], "active");
    assert_eq!(n.originated().len(), 2, "the shop's credit and the debit");
    let doc = parsed(&n.get("bo", "/plans/PL-1"));
    assert!(text(&doc, "plan-held").starts_with("$100.00 of the refund waits"));
    assert_eq!(
        json_of(&n.get("bo", "/api/account"))["owed_cents"],
        0,
        "what a refund holds is not owed"
    );
    // The debit settles and its return window passes: the money goes back then, once.
    n.until(on(7, 9, 0));
    assert_eq!(n.states_of("PL-1")[0], "paid");
    let sent = n.originated();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[2]["entry"]["direction"], "credit");
    assert_eq!(sent[2]["entry"]["amount_cents"], 10_000);
    assert_eq!(sent[2]["entry"]["receiver_account"], "6600015521");
    n.until(30 * DAY);
    assert_eq!(n.plan("PL-1")["status"], "refunded");
    assert_eq!(n.plan("PL-1")["returned_cents"], 10_000);
    assert_eq!(n.balance("pc.example", "bo-chk"), 500_000);
    assert_eq!(n.originated().len(), 3);
    let doc = parsed(&n.get("bo", "/plans/PL-1"));
    assert!(!has(&doc, "plan-held"));
}

#[test]
fn a_refund_held_for_a_debit_that_comes_back_is_taken_off_the_payment() {
    // Bo's account is empty: Pinecrest returns the first debit. All of the order was
    // refunded meanwhile, so nothing is retried, no fee is charged and nothing is sent.
    let mut n = Net::new(klarna(), 0);
    n.link_bank("bo");
    assert_eq!(n.checkout("bo", "shop", "PAY-9", "400", "pay4").status, 200);
    assert_eq!(refund_of(&mut n, "PAY-9", 40_000)["held_cents"], 10_000);
    n.until(30 * DAY);
    assert!(n.states_of("PL-1").iter().all(|s| s == "cancelled"));
    let plan = n.plan("PL-1").clone();
    assert_eq!(plan["status"], "refunded");
    assert_eq!(plan["late_fee_cents"], 0);
    assert_eq!(plan["returned_cents"], 0);
    assert_eq!(
        n.originated().len(),
        2,
        "no retry and no credit to the buyer"
    );
    assert_eq!(
        n.balance("pc.example", "bo-chk"),
        -3_500,
        "Pinecrest's own fee for the item it returned"
    );
    assert_eq!(json_of(&n.get("bo", "/api/account"))["blocked"], false);

    // A part refund: $350.00 of $400.00. The debit of $100.00 comes back, so the payment
    // is $50.00 now, and that is what the one retry takes.
    let mut n = Net::new(klarna(), 0);
    n.link_bank("bo");
    assert_eq!(n.checkout("bo", "shop", "PAY-9", "400", "pay4").status, 200);
    let answer = refund_of(&mut n, "PAY-9", 35_000);
    assert_eq!(answer["cancelled_cents"], 30_000);
    assert_eq!(answer["held_cents"], 5_000);
    n.until(on(4, 9, 0));
    assert_eq!(n.states_of("PL-1")[0], "failed");
    assert_eq!(n.plan("PL-1")["instalments"][0]["amount_cents"], 5_000);
    n.set_balance("pc.example", "bo-chk", 20_000);
    n.until(30 * DAY);
    assert_eq!(n.states_of("PL-1")[0], "paid");
    assert_eq!(n.plan("PL-1")["status"], "completed");
    assert_eq!(n.balance("pc.example", "bo-chk"), 20_000 - 5_000);
    let sent = n.originated();
    assert_eq!(sent.len(), 3, "the shop's credit, the debit and its retry");
    assert_eq!(sent[2]["entry"]["direction"], "debit");
    assert_eq!(sent[2]["entry"]["amount_cents"], 5_000);
}

#[test]
fn a_merchant_credit_that_comes_back_cancels_the_plan_and_the_buyer_pays_nothing() {
    // The shop's account number is not one Pinecrest has: the bank takes the credit, the
    // operator carries it, and Pinecrest returns it. The first payment had left by then.
    let mut k = klarna();
    k["merchants"]["ghost"] = json!({"name": "Ghost Goods", "principal": "service:ghost",
        "routing": "321080408", "account_number": "7700000000", "holder": "GHOST GOODS"});
    let mut n = Net::new(k, 500_000);
    n.link_bank("bo");
    assert_eq!(n.checkout("bo", "ghost", "G-1", "400", "pay4").status, 200);
    assert_eq!(n.plan("PL-1")["status"], "active");
    assert_eq!(n.states_of("PL-1")[0], "processing");
    n.until(30 * DAY);
    let plan = n.plan("PL-1").clone();
    assert_eq!(plan["status"], "cancelled");
    assert_eq!(plan["payout_status"], "returned");
    assert_eq!(n.bnpl()["entries"]["E-1"]["return_code"], "R03");
    assert_eq!(
        n.states_of("PL-1"),
        ["paid", "cancelled", "cancelled", "cancelled"]
    );
    assert_eq!(plan["refunded_cents"], 40_000);
    assert_eq!(plan["returned_cents"], 10_000);
    let sent = n.originated();
    assert_eq!(
        sent.len(),
        3,
        "the credit, the first debit and its way back"
    );
    assert_eq!(sent[2]["entry"]["direction"], "credit");
    assert_eq!(sent[2]["entry"]["amount_cents"], 10_000);
    assert_eq!(n.balance("pc.example", "bo-chk"), 500_000);
    assert_eq!(n.balance("nw.example", "settlement"), 50_000_000);
    assert_eq!(
        n.bnpl()["merchants"]["ghost"].get("owed_cents"),
        None,
        "a shop that was never paid owes nothing"
    );
    // Nothing more is taken on the days the payments would have been due.
    n.until(60 * DAY);
    assert_eq!(n.originated().len(), 3);
    assert!(waiting(&n).is_empty(), "{:?}", waiting(&n));
    let account = json_of(&n.get("bo", "/api/account"));
    assert_eq!(account["available_cents"], 200_000);
    assert_eq!(account["blocked"], false);
    let doc = parsed(&n.get("bo", "/plans/PL-1"));
    assert_eq!(text(&doc, "plan-status"), "cancelled");
    assert!(!has(&doc, "pay-now"));
}

#[test]
fn a_seeded_plan_gets_its_timers_from_the_first_thing_that_reaches_the_provider() {
    // A world that starts in the middle of a plan: the first payment was made, the second
    // was due two days before the provider is first reached, two more are to come.
    let seeded = || {
        let mut k = klarna();
        k["customers"]["bo"] = json!({"bank": {"routing": "321080408",
            "account_number": "6600015521", "holder": "Bo Lark"}});
        let inst = |n: u32, day: i64, state: &str| {
            json!({"n": n, "amount_cents": 10_000, "due": on(day, 10, 0),
                   "due_date": time::date_of(on(day, 10, 0)), "state": state})
        };
        k["plans"] = json!({"PL-7": {"id": "PL-7", "buyer": "bo", "merchant": "shop",
            "ref": "PAY-7", "kind": "pay4", "amount_cents": 40_000, "created": 0,
            "status": "active", "payout_status": "settled",
            "instalments": [inst(1, 0, "paid"), inst(2, 14, "scheduled"),
                            inst(3, 28, "scheduled"), inst(4, 42, "scheduled")]}});
        let mut n = Net::new(k, 500_000);
        n.until(on(16, 11, 0));
        assert!(waiting(&n).is_empty(), "boot arms nothing");
        n
    };
    let check = |n: &mut Net| {
        // The payment already due has a timer for this very tick.
        n.until(n.now);
        assert_eq!(n.states_of("PL-7")[1], "processing", "the one already due");
        let mut armed = waiting(n);
        armed.retain(|t| !t.starts_with("poll:"));
        armed.sort();
        assert_eq!(armed, ["due:PL-7:3", "due:PL-7:4"]);
        // A second look arms nothing twice.
        let before = waiting(n);
        n.get("bo", "/");
        assert_eq!(waiting(n), before);
        n.until(60 * DAY);
        assert_eq!(n.states_of("PL-7"), ["paid", "paid", "paid", "paid"]);
        assert_eq!(n.plan("PL-7")["status"], "completed");
        assert_eq!(n.balance("pc.example", "bo-chk"), 500_000 - 30_000);
        assert_eq!(n.originated().len(), 3);
        assert!(waiting(n).is_empty());
    };
    // A person opens the site.
    let mut n = seeded();
    assert_eq!(n.get("bo", "/").status, 200);
    check(&mut n);
    // The world's owner tells the provider to look.
    let mut n = seeded();
    let mut state = n.states[HOST].clone();
    let effects = BnplService
        .on_told(
            &mut state,
            &ctx("service:klarna", "klarna", n.now, "klarna"),
            "wake",
            &Value::Null,
        )
        .unwrap();
    n.states.insert(HOST, state);
    n.run(HOST, "service:klarna", effects);
    check(&mut n);
}

#[test]
fn a_merchant_that_never_sends_a_refund_back_goes_to_collections_and_is_written_off() {
    let mut k = klarna();
    k["merchants"]["other"] = json!({"name": "Other Shop", "principal": "service:other",
        "routing": "321080408", "account_number": "7700009009", "holder": "LAB SHOP LLC"});
    let mut n = Net::new(k, 500_000);
    n.link_bank("bo");
    assert_eq!(
        n.checkout("bo", "shop", "PAY-77", "400", "pay4").status,
        200
    );
    n.until(50 * DAY);
    assert_eq!(n.plan("PL-1")["status"], "completed");
    assert!(waiting(&n).is_empty());
    // The shop refunds the order and never sends the money: the buyer has it back from
    // the provider at once, and the provider waits.
    let asked = n.now;
    let answer = refund_of(&mut n, "PAY-77", 40_000);
    assert_eq!(answer["returned_cents"], 40_000);
    assert_eq!(answer["owed_by_merchant_cents"], 40_000);
    n.until(asked + 29 * DAY);
    assert_eq!(n.balance("pc.example", "bo-chk"), 500_000);
    let shop = json_of(&n.get("service:shop", "/api/merchant/account"));
    assert_eq!(shop["owed_cents"], 40_000);
    assert_eq!(shop["collections"], false);
    assert_eq!(waiting(&n).len(), 1, "it reads its bank while it waits");
    // Thirty days: collections. No new plan starts at this shop; another shop is as before.
    n.until(asked + 32 * DAY);
    let shop = json_of(&n.get("service:shop", "/api/merchant/account"));
    assert_eq!(shop["collections"], true);
    assert_eq!(shop["owed_cents"], 40_000);
    let r = n.checkout("bo", "shop", "PAY-78", "100", "pay4");
    let doc = parsed(&r);
    assert_eq!(
        text(&doc, "refused-reason"),
        "Klarna is not starting new plans at Lab Shop now"
    );
    assert_eq!(n.bnpl()["plans"].as_object().unwrap().len(), 1);
    // Ninety days: the provider writes it off, bears the loss and stops reading.
    n.until(asked + 93 * DAY);
    let shop = json_of(&n.get("service:shop", "/api/merchant/account"));
    assert_eq!(shop["owed_cents"], 0);
    assert_eq!(shop["written_off_cents"], 40_000);
    assert_eq!(shop["collections"], true);
    assert!(waiting(&n).is_empty(), "{:?}", waiting(&n));
    let reads = n.calls.len();
    n.until(asked + 200 * DAY);
    assert_eq!(n.calls.len(), reads, "nothing is asked of the bank again");
    assert_eq!(n.balance("nw.example", "settlement"), 50_000_000 - 40_000);
    assert_eq!(
        n.checkout("bo", "shop", "PAY-78", "100", "pay4").status,
        400
    );
    assert_eq!(n.bnpl()["plans"].as_object().unwrap().len(), 1);
    // The money comes after all. The provider sees it the next time it reads its bank,
    // which a plan at another shop makes it do, and the shop can be paid again.
    let r = n.post(
        "shopkeeper",
        "http://pc.example/api/ach",
        json!({"account": "shop-funds", "routing": "125000105", "account_number": "5500880011",
               "name": "KLARNA (SIMULATED)", "amount_cents": 40_000, "description": "REFUND",
               "memo": "REFUND PAY-77"}),
    );
    assert_eq!(r.status, 200, "{}", body(&r));
    assert_eq!(n.checkout("bo", "other", "O-1", "100", "pay4").status, 200);
    let later = n.now + 10 * DAY;
    n.until(later);
    let shop = json_of(&n.get("service:shop", "/api/merchant/account"));
    assert_eq!(shop["written_off_cents"], 0, "{shop}");
    assert_eq!(shop["collections"], false);
    assert_eq!(shop["received_cents"], 40_000);
    let r = n.checkout("bo", "shop", "PAY-78", "100", "pay4");
    assert_eq!(r.status, 200);
    assert_eq!(n.bnpl()["plans"].as_object().unwrap().len(), 3);
}

fn sweep(n: &Net, actor: &str, seeds: &[&str]) -> Vec<String> {
    let mut state = n.states[HOST].clone();
    let mut call = |method: &str, path: &str| {
        let mut r = HttpRequest::get(format!("http://{HOST}{path}"));
        let response = if method.eq_ignore_ascii_case("POST") {
            r.method = "POST".into();
            r.headers.insert(
                "content-type".into(),
                "application/x-www-form-urlencoded".into(),
            );
            let mut scratch = state.clone();
            BnplService.handle(&mut scratch, &ctx(actor, "laptop", n.now, "klarna"), &r)
        } else {
            BnplService.handle(&mut state, &ctx(actor, "laptop", n.now, "klarna"), &r)
        };
        let response = response.unwrap_or_else(|e| panic!("{method} {path}: {e}"));
        if response.status == 200 && method == "GET" {
            let text = String::from_utf8_lossy(&response.body).into_owned();
            if text.starts_with("<!DOCTYPE") {
                html::validate_strict(&text).unwrap_or_else(|e| panic!("{path}: {e:?}"));
                assert!(
                    text.contains("id=\"sim-note\""),
                    "{path} does not say it is simulated"
                );
            }
        }
        (
            response.status,
            String::from_utf8_lossy(&response.body).into_owned(),
        )
    };
    audit::Sweep::new(seeds, &mut call).clothes(true).run()
}

#[test]
fn no_page_has_a_dead_control_in_either_skin() {
    let mut out = String::new();
    for (skin, brand, offers) in [
        ("klarna", "Klarna", json!(["pay4", "pay30"])),
        ("afterpay", "Afterpay", json!(["pay4"])),
    ] {
        let mut seed = provider(brand, offers, 700);
        seed["skin"] = json!(skin);
        // One plan overdue with a refund on it, one running, one whose shop could not be paid.
        let mut n = Net::new(seed, 10_000);
        n.link_bank("bo");
        assert_eq!(n.checkout("bo", "shop", "S-1", "600", "pay4").status, 200);
        n.until(on(12, 9, 0));
        assert_eq!(n.plan("PL-1")["status"], "overdue");
        n.post(
            "service:shop",
            &format!("http://{HOST}/api/merchant/refunds"),
            json!({"ref": "S-1", "amount_cents": 20_000}),
        );
        n.link_bank("cy");
        assert_eq!(n.checkout("cy", "shop", "S-2", "80", "pay4").status, 200);
        assert_eq!(n.checkout("cy", "typo", "S-3", "80", "pay4").status, 200);
        let checkout =
            "/checkout?merchant=shop&ref=S-9&amount=120&return=http%3A%2F%2Fshop.example%2F";
        for (actor, seeds) in [
            (
                "bo",
                vec![
                    "/",
                    "/bank",
                    "/how",
                    "/plans/PL-1",
                    checkout,
                    "/checkout?merchant=shop&ref=S-1&amount=600",
                ],
            ),
            (
                "cy",
                vec![
                    "/",
                    "/plans/PL-2",
                    "/plans/PL-3",
                    checkout,
                    "/checkout?merchant=nobody&ref=x&amount=1",
                ],
            ),
            ("dee", vec!["/", "/bank", "/how", checkout, "/checkout"]),
            ("", vec!["/", "/bank", "/how", checkout]),
        ] {
            let faults = sweep(&n, actor, &seeds);
            if !faults.is_empty() {
                out.push_str(&format!(
                    "{skin} as {actor:?}:\n  {}\n",
                    faults.join("\n  ")
                ));
            }
        }
        let page = body(&n.get("bo", "/how"));
        assert!(page.contains(&format!("skin-{skin}")), "{skin}");
        // The brand's own terms are on its page.
        let doc = cw_web::html::parse(&page);
        assert_eq!(has(&doc, "how-pay30"), skin == "klarna");
        assert!(text(&doc, "how-late").contains("late fee of up to $7.00"));
        // cy's new plan, with a bank account linked, is offered with nothing to type.
        let doc = parsed(&n.get("cy", checkout));
        assert!(has(&doc, "plan-pay4") && !has(&doc, "link-bank"));
        assert_eq!(has(&doc, "plan-pay30"), skin == "klarna");
    }
    assert!(out.is_empty(), "{out}");
}

#[test]
fn the_shipped_sites_load_and_bank_where_their_seeds_say() {
    for (id, brand, account, fee) in [
        ("klarna", "Klarna", "klarna-settlement", 700),
        ("afterpay", "Afterpay", "afterpay-settlement", 800),
    ] {
        let site = cw_service_common::reference::reference_site(id);
        assert_eq!(site["kind"], "bnpl");
        let state = BnplService
            .initialize(site["initial_state"].clone(), &ctx("", "", 0, id))
            .unwrap();
        assert_eq!(state["brand"], brand);
        assert_eq!(state["late_fee_cents"], fee);
        assert_eq!(
            state["merchants"]["alibaba"]["principal"],
            "service:alibaba"
        );
        // The bank the seed names holds the account, and the agreement, the seed names.
        let bank = cw_service_common::reference::reference_site("northwind");
        let held = &bank["initial_state"]["accounts"][account];
        assert_eq!(held["number"], state["bank"]["number"]);
        assert_eq!(held["holder"], state["bank"]["holder"]);
        assert_eq!(
            bank["initial_state"]["routing_number"],
            state["bank"]["routing"]
        );
        assert_eq!(held["ach_origination"], true);
        let deal = &bank["initial_state"]["originators"][format!("service:{id}")];
        assert_eq!(deal["account"], account);
        assert_eq!(deal["debits"], true);
        assert_eq!(deal["reads"], true);
        assert_eq!(bank["domains"][0], state["bank"]["host"]);
        // The seeded merchant's account is the one its bank holds.
        let pinecrest = cw_service_common::reference::reference_site("pinecrest");
        let m = &state["merchants"]["alibaba"];
        assert_eq!(pinecrest["initial_state"]["routing_number"], m["routing"]);
        assert!(pinecrest["initial_state"]["accounts"]
            .as_object()
            .unwrap()
            .values()
            .any(|a| a["number"] == m["account_number"] && a["holder"] == m["holder"]));
    }
}
