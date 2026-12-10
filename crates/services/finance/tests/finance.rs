//! The operator, the card network and the books, each driven on its own: the messages a
//! service sends are the effects it returns, and the answers are handed back by hand.
use cw_finance_rails::{time, AchEntry, AchFile, AuthRequest, Dispute};
use cw_protocol::{HttpRequest, HttpResponse, ServiceDefinition};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_finance::{CardnetService, ClearingService, LedgerService};
use serde_json::{json, Value};

fn ctx(actor: &str, source: &str, tick: u64) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: source.into(),
        tick,
        seed: 1,
        instance: "x".into(),
    }
}
fn def(id: &str, kind: &str, domain: &str, state: Value) -> ServiceDefinition {
    serde_json::from_value(
        json!({"id": id, "kind": kind, "node": id, "domains": [domain], "initial_state": state}),
    )
    .unwrap()
}
fn post(
    svc: &dyn Service,
    state: &mut Value,
    c: &ServiceContext,
    url: &str,
    body: Value,
    form: bool,
) -> (HttpResponse, Vec<ServiceEffect>) {
    let mut r = HttpRequest::get(url);
    r.method = "POST".into();
    if form {
        r.headers.insert(
            "content-type".into(),
            "application/x-www-form-urlencoded".into(),
        );
        let pairs: Vec<(String, String)> = body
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
    } else {
        r.headers
            .insert("content-type".into(), "application/json".into());
        r.body = serde_json::to_vec(&body).unwrap();
    }
    let t = svc.handle_with_effects(state, c, &r).unwrap();
    (t.response, t.effects)
}
fn json_of(r: &HttpResponse) -> Value {
    serde_json::from_slice(&r.body).unwrap_or(Value::Null)
}
fn world() -> Vec<ServiceDefinition> {
    vec![
        def(
            "nw",
            "bank",
            "nw.example",
            json!({"brand": "NW", "routing_number": "125000105", "bin": "414720"}),
        ),
        def(
            "pc",
            "bank",
            "pc.example",
            json!({"brand": "PC", "routing_number": "321080408", "bin": "451907"}),
        ),
        def(
            "pay",
            "payments",
            "pay.example",
            json!({"brand": "Pay", "routing_number": "081900310"}),
        ),
        def("fed", "clearing", "fed.example", json!({})),
        def("net", "cardnet", "net.example", json!({})),
    ]
}
fn entry(trace: &str, to: &str, amount: i64, same_day: bool) -> AchEntry {
    AchEntry {
        trace: trace.into(),
        direction: "credit".into(),
        sec: "PPD".into(),
        amount_cents: amount,
        company_name: "ACME".into(),
        description: "PAYROLL".into(),
        origin_routing: "125000105".into(),
        origin_account: "1".into(),
        receiver_routing: to.into(),
        receiver_account: "42".into(),
        receiver_name: "B".into(),
        same_day,
        ..Default::default()
    }
}

#[test]
fn the_operator_settles_next_business_day_and_returns_unknown_routing_numbers() {
    let svc = ClearingService;
    let mut state = svc
        .initialize_in(json!({}), &ctx("", "", 0), &world())
        .unwrap();
    assert_eq!(state["participants"].as_object().unwrap().len(), 3);
    // Friday 16:05: next-day entries settle Monday 08:30; same-day ones made the 14:45 deadline? No.
    let friday = time::tick_at(1, 16 * 60 + 5);
    let file = AchFile {
        routing: "125000105".into(),
        entries: vec![
            entry("125000100000001", "321080408", 5_000, false),
            entry("125000100000002", "011000015", 700, false),
        ],
    };
    let (r, effects) = post(
        &svc,
        &mut state,
        &ctx("alice", "nw", friday),
        "http://fed.example/ach/files",
        serde_json::to_value(&file).unwrap(),
        false,
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(json_of(&r)["rejected"], 1);
    let monday = time::tick_at(4, 8 * 60 + 30);
    let [ServiceEffect::Schedule {
        delay_us, token, ..
    }] = effects.as_slice()
    else {
        panic!("{effects:?}")
    };
    assert_eq!(friday + delay_us, monday);
    // Only the participant's own node may file for it.
    let (r, _) = post(
        &svc,
        &mut state,
        &ctx("alice", "pc", friday),
        "http://fed.example/ach/files",
        serde_json::to_value(&file).unwrap(),
        false,
    );
    assert_eq!(r.status, 403);
    let effects = svc
        .on_effect(
            &mut state,
            &ctx("alice", "fed", monday),
            token,
            &ServiceEffectResult::Timer { data: Value::Null },
        )
        .unwrap();
    // One delivery to the RDFI with the credit, one to the ODFI with its settled trace and the R13 return.
    assert_eq!(effects.len(), 2);
    for e in &effects {
        let ServiceEffect::Http { request, .. } = e else {
            panic!()
        };
        let d: cw_finance_rails::AchDelivery = serde_json::from_slice(&request.body).unwrap();
        if request.url.contains("pc.example") {
            assert_eq!(d.receive.len(), 1);
            assert_eq!(d.receive[0].amount_cents, 5_000);
        } else {
            assert_eq!(d.settled, vec!["125000100000001".to_owned()]);
            assert_eq!(d.receive[0].return_code, "R13");
            assert_eq!(d.receive[0].return_of, "125000100000002");
        }
    }
    assert_eq!(state["positions"]["321080408"], 5_000);
    assert_eq!(state["positions"]["125000105"], -5_000);
    // A same-day entry before 10:30 settles at 13:00 the same day.
    let tuesday = time::tick_at(5, 9 * 60);
    let file = AchFile {
        routing: "125000105".into(),
        entries: vec![entry("125000100000003", "321080408", 100, true)],
    };
    let (_, effects) = post(
        &svc,
        &mut state,
        &ctx("alice", "nw", tuesday),
        "http://fed.example/ach/files",
        serde_json::to_value(&file).unwrap(),
        false,
    );
    let [ServiceEffect::Schedule { delay_us, .. }] = effects.as_slice() else {
        panic!()
    };
    assert_eq!(tuesday + delay_us, time::tick_at(5, 13 * 60));
}

#[test]
fn the_network_routes_by_bin_clears_at_the_cutoff_and_rules_on_evidence() {
    let svc = CardnetService;
    let mut state = svc
        .initialize_in(json!({}), &ctx("", "", 0), &world())
        .unwrap();
    let req = AuthRequest {
        pan: "4519070000000009".into(),
        expiry: "09/29".into(),
        cvc: "123".into(),
        amount_cents: 10_000,
        merchant: "Shop".into(),
        acquirer: "pay.example".into(),
        acquirer_ref: "pay-1".into(),
        ..Default::default()
    };
    let (r, effects) = post(
        &svc,
        &mut state,
        &ctx("bob", "pay", 0),
        "http://net.example/authorize",
        serde_json::to_value(&req).unwrap(),
        false,
    );
    let nref = json_of(&r)["network_ref"].as_str().unwrap().to_owned();
    let [ServiceEffect::Http {
        request,
        reply_token,
    }] = effects.as_slice()
    else {
        panic!()
    };
    assert!(request
        .url
        .starts_with("http://pc.example/network/authorize"));
    let answer = json!({"approved": true, "code": "00", "auth_code": "123456"});
    let back = svc
        .on_effect(
            &mut state,
            &ctx("bob", "net", 10),
            reply_token,
            &ServiceEffectResult::Http {
                result: Ok(HttpResponse::json(200, &answer).unwrap()),
            },
        )
        .unwrap();
    let [ServiceEffect::Http { request, .. }] = back.as_slice() else {
        panic!()
    };
    assert_eq!(request.url, "http://pay.example/network/authorization");
    // A capture waits for the 18:00 cut-off; interchange is 1.80% + 10c, the network 0.13%.
    let (r, effects) = post(
        &svc,
        &mut state,
        &ctx("bob", "pay", 20),
        "http://net.example/capture",
        json!({"network_ref": nref, "amount_cents": 10_000, "item": "pay-1"}),
        false,
    );
    assert_eq!(r.status, 200);
    let [ServiceEffect::Schedule { token, .. }] = effects.as_slice() else {
        panic!()
    };
    let cut = time::tick_at(0, 18 * 60);
    let out = svc
        .on_effect(
            &mut state,
            &ctx("bob", "net", cut),
            token,
            &ServiceEffectResult::Timer { data: Value::Null },
        )
        .unwrap();
    assert_eq!(out.len(), 2);
    let clr = &state["clearing"]["clr-1"]["clearing"];
    assert_eq!(clr["interchange_cents"], 190);
    assert_eq!(clr["network_fee_cents"], 13);
    assert_eq!(clr["net_cents"], 10_000 - 203);
    assert_eq!(clr["settlement_date"], "2026-09-18");
    // The issuer files a chargeback; evidence that answers 13.1 wins three business days on.
    let d = Dispute {
        network_ref: nref.clone(),
        issuer_ref: "cb-1".into(),
        reason_code: "13.1".into(),
        amount_cents: 10_000,
        ..Default::default()
    };
    let (r, _) = post(
        &svc,
        &mut state,
        &ctx("bob", "pc", cut + 1),
        "http://net.example/disputes",
        serde_json::to_value(&d).unwrap(),
        false,
    );
    let id = json_of(&r)["id"].as_str().unwrap().to_owned();
    let (r, effects) = post(
        &svc,
        &mut state,
        &ctx("nina", "pay", cut + 2),
        &format!("http://net.example/disputes/{id}/evidence"),
        json!({"evidence": {"shipping_tracking": "1Z", "delivery_confirmation": "signed"}}),
        false,
    );
    assert_eq!(r.status, 200);
    let [ServiceEffect::Schedule { token, .. }] = effects.as_slice() else {
        panic!()
    };
    svc.on_effect(
        &mut state,
        &ctx("nina", "net", time::tick_at(5, 600)),
        token,
        &ServiceEffectResult::Timer { data: Value::Null },
    )
    .unwrap();
    assert_eq!(state["disputes"][&id]["status"], "won");
}

fn books() -> Value {
    json!({"brand": "QuickBooks", "companies": {"acme": {
        "name": "Acme", "legal_name": "ACME LLC", "owner": "omar", "team": ["omar", "rosa"], "approvers": ["rosa"],
        "sales_tax": {"rate_bps": 1000, "agency": "Arden DOR", "routing_number": "321080408", "account_number": "7700001001"},
        "accounts": {"1000": {"name": "Checking", "kind": "asset", "role": "bank", "bank_host": "nw.example", "bank_account": "biz-1", "routing_number": "125000105", "account_number": "5500"}},
        "customers": {"northgate": {"id": "northgate", "name": "Northgate", "email": "casey@ng.example", "terms": "net15", "routing_number": "321080408", "account_number": "6600", "ach_debit_authorized": true}},
        "vendors": {"pearl": {"id": "pearl", "name": "Pearl River", "routing_number": "321080408", "account_number": "6601", "expense_account": "6700"}},
        "employees": {
            "sam": {"id": "sam", "name": "Sam", "pay_type": "salary", "annual_salary_cents": 12_000_000, "filing_status": "single", "state": "AN", "routing_number": "125000105", "account_number": "1"},
            "kit": {"id": "kit", "name": "Kit", "pay_type": "hourly", "hourly_rate_cents": 3_000, "filing_status": "married", "state": "AN", "routing_number": "125000105", "account_number": "2"}},
        "journal": {"JE-0000": {"id": "JE-0000", "date": "2026-08-01", "memo": "Opening", "lines": [
            {"account": "1000", "debit_cents": 1_000_000, "cleared": "seed", "reconciled": "REC-0"},
            {"account": "3000", "credit_cents": 1_000_000}]}}
    }}})
}

#[test]
fn the_books_invoice_collect_return_pay_bills_run_payroll_reconcile_and_close() {
    let svc = LedgerService;
    let mut s = svc.initialize(books(), &ctx("", "", 0)).unwrap();
    let omar = |t| ctx("omar", "omar-win", t);
    let co = |s: &Value| s["companies"]["acme"].clone();
    // An invoice: $1,000 taxable at 10%, net 15.
    let (r, effects) = post(
        &svc,
        &mut s,
        &omar(0),
        "http://qb.example/invoices",
        json!({"customer": "northgate", "l1_desc": "R1 rover", "l1_qty": "1", "l1_rate": "1000", "l1_taxable": "yes"}),
        false,
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(json_of(&r)["total_cents"], 110_000);
    assert_eq!(json_of(&r)["due"], "2026-10-02");
    assert!(effects.iter().any(|e| matches!(e, ServiceEffect::Schedule { token, .. } if token.starts_with("remind~acme~INV-1001"))));
    // Collect it by ACH debit: in transit until the bank feed shows it.
    let (r, effects) = post(
        &svc,
        &mut s,
        &omar(1),
        "http://qb.example/invoices/INV-1001/collect",
        json!({}),
        false,
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let [ServiceEffect::Http { request, .. }] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    assert_eq!(request.url, "http://nw.example/api/ach/batch");
    let file: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(file["entries"][0]["direction"], "debit");
    assert_eq!(file["entries"][0]["amount_cents"], 110_000);
    assert_eq!(co(&s)["invoices"]["INV-1001"]["status"], "paid");
    assert_eq!(co(&s)["payments"]["PMT-0001"]["status"], "in_transit");
    // The feed: the settlement credit, then an R01 return of it, and a fee nobody booked.
    let feed = json!({"transactions": [
        {"id": "tx-50", "date": "2026-09-18", "description": "ACH FROM NORTHGATE", "amount_cents": 110_000},
        {"id": "tx-51", "date": "2026-09-21", "description": "ACH RETURN R01 NORTHGATE", "amount_cents": -110_000},
        {"id": "tx-52", "date": "2026-09-21", "description": "SERVICE FEE", "amount_cents": -2_500},
        {"id": "tx-53", "date": "2026-09-21", "description": "PENDING", "amount_cents": -1, "pending": true}]});
    let (_, effects) = post(
        &svc,
        &mut s,
        &omar(2),
        "http://qb.example/banking/sync",
        json!({"account": "1000"}),
        false,
    );
    let [ServiceEffect::Http { reply_token, .. }] = effects.as_slice() else {
        panic!()
    };
    svc.on_effect(
        &mut s,
        &omar(3),
        reply_token,
        &ServiceEffectResult::Http {
            result: Ok(HttpResponse::json(200, &feed).unwrap()),
        },
    )
    .unwrap();
    assert_eq!(
        co(&s)["feed"].as_object().unwrap().len(),
        3,
        "pending lines wait"
    );
    let t = time::tick_at(4, 600);
    for (line, target, fee) in [("FL-0001", "PMT-0001", ""), ("FL-0002", "PMT-0001", "25")] {
        let (r, _) = post(
            &svc,
            &mut s,
            &omar(t),
            &format!("http://qb.example/banking/{line}/match"),
            json!({"target": target, "fee": fee}),
            false,
        );
        assert_eq!(
            r.status,
            200,
            "{line}: {}",
            String::from_utf8_lossy(&r.body)
        );
    }
    let c = co(&s);
    assert_eq!(c["payments"]["PMT-0001"]["status"], "returned");
    assert_eq!(c["payments"]["PMT-0001"]["return_code"], "R01");
    assert_eq!(c["invoices"]["INV-1001"]["status"], "open");
    assert_eq!(c["invoices"]["INV-1002"]["total_cents"], 2_500);
    // R01 may be presented again, and the fee booked from the feed.
    let (r, _) = post(
        &svc,
        &mut s,
        &omar(t),
        "http://qb.example/banking/FL-0003/add",
        json!({"account": "6300"}),
        false,
    );
    assert_eq!(r.status, 200);
    let (r, _) = post(
        &svc,
        &mut s,
        &omar(t),
        "http://qb.example/invoices/INV-1001/collect",
        json!({}),
        false,
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    // Reconcile: opening 10,000 + 1,100 - 1,100 - 25 = 9,975.
    let (r, _) = post(
        &svc,
        &mut s,
        &omar(t),
        "http://qb.example/reconcile",
        json!({"account": "1000", "statement_date": "2026-09-30", "statement_balance": "9,975.01"}),
        false,
    );
    assert_eq!(r.status, 400, "a cent off is refused");
    let (r, _) = post(
        &svc,
        &mut s,
        &omar(t),
        "http://qb.example/reconcile",
        json!({"account": "1000", "statement_date": "2026-09-30", "statement_balance": "9,975.00"}),
        false,
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));

    // A bill: entered by omar, refused for omar's approval, approved by rosa, paid by ACH.
    let (r, _) = post(
        &svc,
        &mut s,
        &omar(t),
        "http://qb.example/bills",
        json!({"vendor": "pearl", "number": "PR-77", "l1_amount": "4,200", "l1_desc": "Pilot build"}),
        false,
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let (r, _) = post(
        &svc,
        &mut s,
        &omar(t),
        "http://qb.example/bills/BILL-0001/approve",
        json!({}),
        false,
    );
    assert_eq!(r.status, 400);
    let (r, _) = post(
        &svc,
        &mut s,
        &ctx("rosa", "rosa-mac", t),
        "http://qb.example/bills/BILL-0001/approve",
        json!({}),
        false,
    );
    assert_eq!(r.status, 200);
    let (r, effects) = post(
        &svc,
        &mut s,
        &omar(t),
        "http://qb.example/bills/BILL-0001/pay",
        json!({}),
        false,
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let [ServiceEffect::Http { reply_token, .. }] = effects.as_slice() else {
        panic!()
    };
    svc.on_effect(
        &mut s,
        &omar(t),
        reply_token,
        &ServiceEffectResult::Http {
            result: Ok(HttpResponse::json(
                200,
                &json!({"traces": ["125000100000009"], "effective_date": "2026-09-22"}),
            )
            .unwrap()),
        },
    )
    .unwrap();
    assert_eq!(co(&s)["bill_payments"]["BP-0001"]["status"], "sent");
    assert_eq!(co(&s)["bills"]["BILL-0001"]["status"], "paid");

    // Payroll: $120,000 single salaried and 80 hours at $30 married, semimonthly.
    let (r, _) = post(
        &svc,
        &mut s,
        &omar(t),
        "http://qb.example/payroll",
        json!({"period_start": "2026-09-16", "period_end": "2026-09-30", "pay_date": "2026-09-30", "hours_kit": "80"}),
        false,
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let run = co(&s)["payroll"]["PR-0001"].clone();
    let sam = &run["stubs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["employee"] == "sam")
        .unwrap()
        .clone();
    assert_eq!(sam["gross_cents"], 500_000);
    // Annual taxable 120,000 - 15,000 = 105,000: 1,192.50 + 4,386.00 + 12,072.50 + 396.00 = 18,047.00 a year.
    assert_eq!(sam["federal_cents"], 75_196);
    assert_eq!(sam["social_security_cents"], 31_000);
    assert_eq!(sam["medicare_cents"], 7_250);
    assert_eq!(sam["state_cents"], 22_500);
    assert_eq!(sam["net_cents"], 500_000 - 75_196 - 31_000 - 7_250 - 22_500);
    let (r, _) = post(
        &svc,
        &mut s,
        &omar(t),
        "http://qb.example/payroll/PR-0001/approve",
        json!({}),
        false,
    );
    assert_eq!(r.status, 400, "the preparer cannot approve");
    let (r, effects) = post(
        &svc,
        &mut s,
        &ctx("rosa", "rosa-mac", t),
        "http://qb.example/payroll/PR-0001/approve",
        json!({}),
        false,
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let [ServiceEffect::Http { request, .. }] = effects.as_slice() else {
        panic!()
    };
    let file: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(file["description"], "PAYROLL");
    assert_eq!(file["entries"].as_array().unwrap().len(), 2);
    let je = &co(&s)["journal"][co(&s)["payroll"]["PR-0001"]["je"].as_str().unwrap()];
    let (d, c): (i64, i64) = je["lines"]
        .as_array()
        .unwrap()
        .iter()
        .fold((0, 0), |(d, c), l| {
            (
                d + l["debit_cents"].as_i64().unwrap_or(0),
                c + l["credit_cents"].as_i64().unwrap_or(0),
            )
        });
    assert_eq!(d, c);

    // Close August: the books lock and an entry into it is refused.
    let (r, _) = post(
        &svc,
        &mut s,
        &omar(t),
        "http://qb.example/close",
        json!({"period": "2026-08"}),
        false,
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let (r, _) = post(
        &svc,
        &mut s,
        &omar(t),
        "http://qb.example/journal",
        json!({"date": "2026-08-31", "memo": "late", "l1_account": "6400", "l1_debit": "10", "l2_account": "1510", "l2_credit": "10"}),
        false,
    );
    assert_eq!(r.status, 400);
    let (r, _) = post(
        &svc,
        &mut s,
        &omar(t),
        "http://qb.example/journal",
        json!({"date": "2026-09-30", "memo": "Depreciation", "l1_account": "6400", "l1_debit": "10", "l2_account": "1510", "l2_credit": "9"}),
        false,
    );
    assert_eq!(r.status, 400, "unbalanced");

    // Every page renders and passes the strict validator, for the team and for a stranger.
    for path in [
        "/",
        "/invoices",
        "/invoices/INV-1001",
        "/payments/PMT-0001",
        "/bills",
        "/bills/BILL-0001",
        "/banking/FL-0003",
        "/banking",
        "/reconcile",
        "/payroll",
        "/payroll/PR-0001",
        "/salestax",
        "/journal",
        "/reports?period=2026-09",
        "/close",
        "/paystubs",
    ] {
        for who in ["omar", "stranger"] {
            let page = svc
                .handle(
                    &mut s,
                    &ctx(who, "m", t),
                    &HttpRequest::get(format!("http://qb.example{path}")),
                )
                .unwrap();
            if who == "omar" {
                assert_eq!(page.status, 200, "{path}");
            }
            if page
                .header("content-type")
                .is_some_and(|h| h.starts_with("text/html"))
            {
                cw_service_common::html::validate_strict(&String::from_utf8(page.body).unwrap())
                    .unwrap_or_else(|e| panic!("{path}: {e:?}"));
            }
        }
    }
}
