//! An order on alibaba.com after it is paid: production, inspection, shipment on a trade
//! term, customs, receipt, the guarantees, disputes and the review, through the pages'
//! forms and through JSON, on the world clock. The money moves on the simulated rails: a
//! payment is settled here the way the kernel would, by handing the site its bank's list
//! of incoming wires.
use cw_protocol::{HttpRequest, HttpResponse};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_shop::{ShopService, ShopState};
use serde_json::{json, Value};

const HOST: &str = "http://www.alibaba.com";
const LOGISTICS: &str = "/buyer/luyou/blg/buyer_market_list.htm";
/// One day of the world clock, which starts at 09:00 on Thursday, Sep 17, 2026.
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
/// The site with a world's people on it and its accounts on the rails: `lin` runs
/// Corvane's store, which named a bank account; `omar` buys.
fn load() -> Value {
    let seed: Value =
        serde_json::from_str(cw_service_common::reference::reference_site_json("alibaba")).unwrap();
    let mut state = seed["initial_state"].clone();
    cw_internet::merge(
        &mut state,
        &json!({
            "suppliers": {"corvane": {"members": ["lin"],
                "payout": {"routing": "026009593", "number": "880011223", "name": "Corvane Motion"}}},
            "accounts": {
                "omar": {"name": "Omar Haddad", "company": "Halyard Robotics", "country": "US",
                         "postcode": "94607"},
                "lin": {"name": "Lin Wei", "company": "Corvane Motion Technology Co., Ltd."}
            },
            "rails": {
                "host": "alibaba.com", "merchant": "ALIBABA.COM",
                "bank": {"host": "northwind.bank", "account": "acct-ali", "routing": "021000021",
                         "number": "7700112233", "holder": "Alibaba client funds", "bank": "Northwind Bank"},
                "cardnet": {"host": "cardnet.test", "node": "cardnet"},
                "supplier_fee_bps": 300
            }
        }),
    );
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
    let body = String::from_utf8_lossy(&r.body).into_owned();
    checked(r.status, &body);
    (r.status, body)
}
fn form(path: &str, body: &[(&str, &str)]) -> HttpRequest {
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
    r
}
/// A browser's upload: text fields and one file.
fn upload(path: &str, fields: &[(&str, &str)], file: (&str, &str, &[u8])) -> HttpRequest {
    let mut r = HttpRequest::get(format!("{HOST}{path}"));
    r.method = "POST".into();
    r.headers.insert(
        "content-type".into(),
        "multipart/form-data; boundary=----cwtest".into(),
    );
    let mut body = Vec::new();
    for (k, v) in fields {
        body.extend_from_slice(
            format!("------cwtest\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "------cwtest\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\n\
             Content-Type: {}\r\n\r\n",
            file.0, file.1
        )
        .as_bytes(),
    );
    body.extend_from_slice(file.2);
    body.extend_from_slice(b"\r\n------cwtest--\r\n");
    r.body = body;
    r
}
fn json_request(path: &str, body: &Value) -> HttpRequest {
    let mut r = HttpRequest::get(format!("{HOST}{path}"));
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(body).unwrap();
    r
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

/// The world around the site: its timers, run in order of the clock, and everything it
/// sent to the rails.
#[derive(Default)]
struct World {
    timers: Vec<(u64, String)>,
    sent: Vec<HttpRequest>,
}
impl World {
    fn take(&mut self, now: u64, effects: Vec<ServiceEffect>) {
        for e in effects {
            match e {
                // The poll of the site's bank account is the rails' own business.
                ServiceEffect::Schedule { token, .. } if token.starts_with("pay:") => {}
                ServiceEffect::Schedule {
                    delay_us, token, ..
                } => self.timers.push((now + delay_us, token)),
                ServiceEffect::Http { request, .. }
                | ServiceEffect::HttpAsService { request, .. } => self.sent.push(request),
                ServiceEffect::Emit { .. } => {}
            }
        }
    }
    fn waits_for(&self, token: &str) -> Option<u64> {
        self.timers
            .iter()
            .filter(|(_, t)| t == token)
            .map(|(due, _)| *due)
            .min()
    }
    /// Fires every timer due by `until`, in order, with what each schedules next.
    fn run(&mut self, state: &mut Value, until: u64) {
        loop {
            let next = self
                .timers
                .iter()
                .enumerate()
                .filter(|(_, (due, _))| *due <= until)
                .min_by_key(|(n, (due, _))| (*due, *n))
                .map(|(n, _)| n);
            let Some(n) = next else {
                return;
            };
            let (due, token) = self.timers.remove(n);
            let effects = ShopService
                .on_effect(
                    state,
                    &ctx("service:alibaba", due),
                    &token,
                    &ServiceEffectResult::Timer { data: Value::Null },
                )
                .unwrap();
            self.take(due, effects);
        }
    }
    /// One request, with its effects taken. Returns the status and the body.
    fn send(
        &mut self,
        state: &mut Value,
        actor: &str,
        tick: u64,
        r: &HttpRequest,
    ) -> (u16, String) {
        let t = ShopService
            .handle_with_effects(state, &ctx(actor, tick), r)
            .unwrap();
        self.take(tick, t.effects);
        let body = String::from_utf8_lossy(&t.response.body).into_owned();
        checked(t.response.status, &body);
        (t.response.status, body)
    }
    fn post(
        &mut self,
        state: &mut Value,
        actor: &str,
        tick: u64,
        path: &str,
        body: &[(&str, &str)],
    ) -> (u16, String) {
        self.send(state, actor, tick, &form(path, body))
    }
    fn step(
        &mut self,
        state: &mut Value,
        actor: &str,
        tick: u64,
        order: &str,
        step: &str,
        body: &[(&str, &str)],
    ) -> (u16, String) {
        self.post(
            state,
            actor,
            tick,
            &format!("/api/orders/{order}/{step}"),
            body,
        )
    }
    fn api(
        &mut self,
        state: &mut Value,
        actor: &str,
        tick: u64,
        path: &str,
        body: Value,
    ) -> (u16, Value) {
        let (status, text) = self.send(state, actor, tick, &json_request(path, &body));
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }
    /// Pays a bill by wire: the buyer asks for the payment, sends the wire from their
    /// bank, and the site reads its account.
    fn pay(&mut self, state: &mut Value, actor: &str, tick: u64, bill: &[(&str, &str)]) {
        let mut fields = bill.to_vec();
        fields.push(("method", "wire"));
        let (status, body) = self.post(state, actor, tick, "/api/payments", &fields);
        assert_eq!(status, 200, "{bill:?}: {body}");
        let s = shop(state);
        let p = s
            .payments
            .values()
            .filter(|p| p.status == "awaiting" && p.payer == actor)
            .max_by_key(|p| (p.created, p.id.len(), p.id.clone()))
            .expect("a payment waits for its wire");
        let wires = json!([{"direction": "in", "status": "received", "wire": {
            "imad": format!("20260917-{}", p.id), "amount_cents": p.amount_cents + p.fee_cents,
            "memo": p.code, "sender_name": "Halyard Robotics", "sender_routing": "121000358",
            "sender_account": "4417001"}}]);
        let effects = ShopService
            .on_effect(
                state,
                &ctx("service:alibaba", tick),
                "pay:wires",
                &ServiceEffectResult::Http {
                    result: Ok(HttpResponse::json(200, &wires).unwrap()),
                },
            )
            .unwrap();
        self.take(tick, effects);
    }
    /// The wires and card refunds the site sent back to a buyer, in cents.
    fn refunded(&self) -> Vec<u64> {
        self.sent
            .iter()
            .filter(|r| r.url.ends_with("/api/wires") || r.url.ends_with("/refund"))
            .map(|r| {
                serde_json::from_slice::<Value>(&r.body).unwrap()["amount_cents"]
                    .as_u64()
                    .unwrap()
            })
            .collect()
    }
    /// What the site paid stores by ACH, in cents.
    fn paid_out(&self) -> Vec<u64> {
        self.sent
            .iter()
            .filter(|r| r.url.ends_with("/api/ach"))
            .map(|r| {
                serde_json::from_slice::<Value>(&r.body).unwrap()["amount_cents"]
                    .as_u64()
                    .unwrap()
            })
            .collect()
    }
}

/// The store drafts 100 actuators at $20.00 on the terms given; the buyer confirms. The
/// order is 30001, the first of the seed.
fn drafted(w: &mut World, state: &mut Value, terms: &[(&str, &str)]) {
    let mut fields = vec![
        ("buyer", "omar"),
        ("product", "linear-actuator"),
        ("qty", "100"),
        ("price", "20.00"),
    ];
    fields.extend_from_slice(terms);
    let (status, page) = w.post(state, "lin", DAY, "/api/seller/orders", &fields);
    assert_eq!(status, 200, "{page}");
    assert_eq!(text(&page, "lead"), "Order 30001");
    assert_eq!(text(&page, "status"), "To be confirmed");
    let (status, _) = w.step(state, "omar", DAY + HOUR, "30001", "confirm", &[]);
    assert_eq!(status, 200);
}
/// An order paid in one payment and waiting to ship, two days in.
fn paid(w: &mut World, state: &mut Value, terms: &[(&str, &str)]) {
    drafted(w, state, terms);
    w.pay(state, "omar", 2 * DAY, &[("order", "30001")]);
    assert_eq!(shop(state).orders["30001"].status, "To be shipped");
}
/// The same order shipped by the store on day 3, by courier unless the terms say more.
fn shipped(w: &mut World, state: &mut Value, terms: &[(&str, &str)]) {
    paid(w, state, terms);
    let (status, page) = w.step(
        state,
        "lin",
        3 * DAY,
        "30001",
        "ship",
        &[("tracking", "KX-5512")],
    );
    assert_eq!(status, 200, "{page}");
}

/// Draft, confirmation, the initial payment, production, the balance, an inspection,
/// shipment, duties at customs, delivery, receipt, the payout, the review, and a dispute
/// after the payout.
#[test]
fn an_order_runs_from_a_draft_to_a_review_with_the_balance_before_shipment() {
    let mut state = load();
    let mut w = World::default();
    drafted(
        &mut w,
        &mut state,
        &[
            ("incoterm", "CIF"),
            ("ship_method", "Air freight"),
            ("shipping", "150.00"),
            ("deposit_percent", "30"),
            ("requirements", "IP65, 300 mm stroke"),
            ("destination", "Oakland, US"),
        ],
    );
    // Both sides read the terms; the store could still change its draft before this.
    let (_, page) = get(&mut state, "omar", DAY + 2 * HOUR, "/order/30001");
    assert_eq!(text(&page, "status"), "Unpaid");
    assert_eq!(text(&page, "step"), "Waiting for the initial payment");
    assert_eq!(
        text(&page, "term-incoterm"),
        "CIF · Cost, Insurance and Freight: the supplier pays freight and insurance to the \
         destination port; the buyer pays duties and taxes"
    );
    assert_eq!(
        text(&page, "term-method"),
        "Shipping method: Air freight (9 days in transit)"
    );
    assert_eq!(
        text(&page, "term-shipby"),
        "Ships within 15 days of payment"
    );
    assert_eq!(
        text(&page, "term-pay"),
        "Initial payment 30% ($645.00) · balance $1505.00 due before shipment"
    );
    assert_eq!(text(&page, "term-req"), "Requirements: IP65, 300 mm stroke");
    assert_eq!(text(&page, "term-dest"), "Destination: Oakland, US");
    assert_eq!(text(&page, "shipping"), "Shipping: $150.00");
    assert_eq!(text(&page, "total"), "Order total: $2150.00");
    assert_eq!(attr(&page, "pay", "action"), "/payment/checkout");
    // Out of turn: nothing ships, is received, disputed or reviewed before it is paid.
    for (actor, step, body) in [
        ("lin", "ship", &[("tracking", "X1")][..]),
        ("lin", "production", &[("stage", "In production")][..]),
        ("omar", "receive", &[][..]),
        ("omar", "inspect", &[][..]),
        ("omar", "cancel", &[][..]),
        ("omar", "dispute", &[("reason", "Nothing came")][..]),
        ("omar", "review", &[("stars", "5"), ("title", "x")][..]),
    ] {
        let (status, _) = w.step(&mut state, actor, DAY + 3 * HOUR, "30001", step, body);
        assert_eq!(status, 400, "{actor} {step} on an unpaid order");
    }

    w.pay(&mut state, "omar", 2 * DAY, &[("order", "30001")]);
    let (_, page) = get(&mut state, "lin", 2 * DAY + HOUR, "/order/30001");
    assert_eq!(text(&page, "status"), "To be shipped");
    assert_eq!(text(&page, "term-shipby"), "Ship by Oct 4, 2026");
    assert_eq!(
        text(&page, "pm-pay-1"),
        "Initial payment, order 30001 · Wire transfer (T/T) · $645.00 · paid Sep 19, 2026"
    );
    assert!(text(&page, "ship-wait").contains("mark the order as ready to ship"));
    assert!(!has(&page, "ship"));
    assert_eq!(text(&page, "production-stage"), "");
    assert_eq!(
        attr(&page, "production-stage", "value"),
        "Materials prepared"
    );
    // The store's production updates: a form with a photo, then JSON.
    let (status, _) = w.step(
        &mut state,
        "omar",
        3 * DAY,
        "30001",
        "production",
        &[("stage", "Packed")],
    );
    assert_eq!(status, 400, "the store reports production");
    let photo = b"\x89PNG photo of the castings";
    let (status, page) = w.send(
        &mut state,
        "lin",
        3 * DAY,
        &upload(
            "/api/orders/30001/production",
            &[("stage", "In production"), ("note", "Castings done")],
            ("castings.png", "image/png", photo),
        ),
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "prod-0"),
        "Sep 20, 2026, 09:00 · In production: Castings done · Lin Wei"
    );
    assert_eq!(text(&page, "prod-0-file"), "Attached: castings.png (26 B)");
    assert_eq!(text(&page, "step"), "In production: In production");
    let file = ShopService
        .handle(
            &mut state,
            &ctx("omar", 3 * DAY),
            &HttpRequest::get(format!("{HOST}{}", attr(&page, "prod-0-file", "href"))),
        )
        .unwrap();
    assert_eq!((file.status, &file.body[..]), (200, &photo[..]));
    assert_eq!(file.headers["content-type"], "image/png");
    assert_eq!(
        get(&mut state, "eve", 3 * DAY, "/api/orders/30001/files/p0").0,
        404
    );
    let (status, _) = w.step(
        &mut state,
        "lin",
        3 * DAY,
        "30001",
        "production",
        &[("stage", "Materials prepared")],
    );
    assert_eq!(status, 400, "production does not go back");
    let (status, _) = w.step(
        &mut state,
        "lin",
        3 * DAY,
        "30001",
        "production",
        &[("stage", "Painting")],
    );
    assert_eq!(status, 400);

    // The buyer orders an inspection and pays its fee; the report comes three days on.
    let (_, page) = get(&mut state, "omar", 3 * DAY, "/order/30001");
    assert_eq!(
        text(&page, "inspect-go"),
        "Order Inspection: Standard ($118.00)"
    );
    assert_eq!(
        text(&page, "inspect-monitoring-go"),
        "Order Production monitoring ($48.00)"
    );
    assert!(!has(&page, "pay-balance"), "the goods are not ready");
    let (status, _) = w.step(&mut state, "lin", 3 * DAY, "30001", "inspect", &[]);
    assert_eq!(status, 400, "the buyer orders an inspection");
    let (status, _) = w.step(
        &mut state,
        "omar",
        3 * DAY,
        "30001",
        "inspect",
        &[("kind", "x-ray")],
    );
    assert_eq!(status, 400);
    let (_, page) = w.step(
        &mut state,
        "omar",
        3 * DAY,
        "30001",
        "inspect",
        &[("kind", "standard")],
    );
    assert_eq!(
        text(&page, "insp-status"),
        "Inspection: Standard · Requested · fee $118.00 · ordered Sep 20, 2026; to be paid"
    );
    assert_eq!(attr(&page, "insp-pay", "action"), "/payment/checkout");
    let (status, _) = w.step(&mut state, "omar", 3 * DAY, "30001", "inspect", &[]);
    assert_eq!(status, 400, "one inspection at a time");
    w.pay(
        &mut state,
        "omar",
        3 * DAY + HOUR,
        &[("order", "30001"), ("for", "inspection")],
    );
    assert_eq!(w.waits_for("trade:inspect:30001"), Some(6 * DAY + HOUR));
    let (status, _) = w.step(
        &mut state,
        "omar",
        3 * DAY + 2 * HOUR,
        "30001",
        "inspect-cancel",
        &[],
    );
    assert_eq!(status, 400, "a paid inspection is not withdrawn");

    // Ready to ship makes the balance payable; nothing ships before it is paid.
    let (status, order) = w.api(
        &mut state,
        "lin",
        5 * DAY,
        "/api/orders/30001/production",
        json!({"stage": "Ready to ship", "note": "Packed in 4 cartons"}),
    );
    assert_eq!(status, 200);
    assert_eq!(order["trade"]["ready"], 5 * DAY);
    assert_eq!(order["trade"]["production"][1]["stage"], "Ready to ship");
    let (_, page) = get(&mut state, "omar", 5 * DAY, "/order/30001");
    assert_eq!(text(&page, "step"), "Waiting for the balance payment");
    assert_eq!(
        text(&page, "ready-line"),
        "Ready to ship since Sep 22, 2026"
    );
    assert_eq!(text(&page, "pay-balance-go"), "Pay the balance");
    let (status, refusal) = w.step(
        &mut state,
        "lin",
        5 * DAY,
        "30001",
        "ship",
        &[("tracking", "AWB-778")],
    );
    assert_eq!(status, 400);
    assert!(
        refusal.contains("the balance is paid before the order ships"),
        "{refusal}"
    );
    w.pay(&mut state, "omar", 5 * DAY + HOUR, &[("order", "30001")]);
    let (status, refusal) = w.step(
        &mut state,
        "lin",
        5 * DAY + 2 * HOUR,
        "30001",
        "ship",
        &[("tracking", "AWB-778")],
    );
    assert_eq!(status, 400);
    assert!(
        refusal.contains("the inspection report is not issued yet"),
        "{refusal}"
    );
    w.run(&mut state, 7 * DAY);
    let (_, page) = get(&mut state, "lin", 7 * DAY, "/order/30001");
    assert_eq!(
        text(&page, "insp-status"),
        "Inspection: Standard · Passed · fee $118.00 · reported Sep 23, 2026"
    );
    assert!(text(&page, "insp-report").contains("no major defects"));
    assert_eq!(attr(&page, "ship-method", "value"), "Air freight");
    assert_eq!(attr(&page, "ship-carrier", "value"), "Tidewater Air Cargo");

    // "Ship now": the tracking moves by the clock from here.
    let (status, _) = w.step(
        &mut state,
        "lin",
        7 * DAY,
        "30001",
        "ship",
        &[("tracking", "")],
    );
    assert_eq!(status, 400);
    let (status, _) = w.step(
        &mut state,
        "omar",
        7 * DAY,
        "30001",
        "ship",
        &[("tracking", "AWB-778")],
    );
    assert_eq!(status, 400, "the store ships");
    let (status, page) = w.step(
        &mut state,
        "lin",
        7 * DAY,
        "30001",
        "ship",
        &[("tracking", "AWB-778")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&page, "status"), "To be received");
    assert_eq!(text(&page, "step"), "In transit");
    assert_eq!(
        text(&page, "trk-line"),
        "Tidewater Air Cargo · Air freight · tracking AWB-778 · shipped Sep 24, 2026 · expected Oct 3, 2026"
    );
    assert_eq!(
        text(&page, "trk-0"),
        "Sep 24, 2026, 09:00 · Jiangsu, CN · Picked up by Tidewater Air Cargo"
    );
    assert_eq!(
        text(&page, "term-deliverby"),
        "Delivery guaranteed by Oct 8, 2026"
    );
    assert_eq!(
        text(&page, "auto-confirm"),
        "Receipt is confirmed automatically on Nov 23, 2026."
    );
    assert_eq!(w.waits_for("trade:track:30001:1"), Some(8 * DAY));
    assert_eq!(w.waits_for("trade:confirm:30001"), Some(67 * DAY));
    w.run(&mut state, 14 * DAY);
    let (_, page) = get(&mut state, "omar", 14 * DAY, "/order/30001");
    assert_eq!(
        text(&page, "trk-1"),
        "Sep 25, 2026, 09:00 · Jiangsu, CN · Export clearance completed"
    );
    assert_eq!(
        text(&page, "trk-2"),
        "Sep 26, 2026, 09:00 · Jiangsu, CN · Departed the origin country"
    );
    assert_eq!(
        text(&page, "trk-3"),
        "Sep 30, 2026, 09:00 · Oakland, US · Arrived in the destination country"
    );
    assert_eq!(
        text(&page, "customs-status"),
        "Clearance in progress · entry CE-30001"
    );
    assert_eq!(text(&page, "step"), "Customs: Clearance in progress");
    // Import customs: on CIF the buyer owes the duties, and the shipment waits for them.
    w.run(&mut state, 15 * DAY);
    let (_, page) = get(&mut state, "omar", 15 * DAY, "/order/30001");
    assert_eq!(text(&page, "customs-status"), "Duties due · entry CE-30001");
    assert_eq!(
        text(&page, "customs-amount"),
        "Duty $50.00 + taxes $7.00 = $57.00, paid by the buyer"
    );
    assert_eq!(text(&page, "pay-duties-go"), "Pay duties and taxes");
    assert!(!has(&page, "receive"));
    let (status, refusal) = w.step(&mut state, "omar", 15 * DAY, "30001", "receive", &[]);
    assert_eq!(status, 400);
    assert!(refusal.contains("waiting at customs"), "{refusal}");
    w.run(&mut state, 17 * DAY);
    assert_eq!(
        shop(&state).orders["30001"]
            .trade
            .shipment
            .as_ref()
            .unwrap()
            .stage,
        4,
        "it waits"
    );
    w.pay(
        &mut state,
        "omar",
        17 * DAY,
        &[("order", "30001"), ("for", "duties")],
    );
    assert_eq!(w.waits_for("trade:track:30001:5"), Some(18 * DAY));
    w.run(&mut state, 19 * DAY);
    let (_, page) = get(&mut state, "omar", 19 * DAY, "/order/30001");
    assert_eq!(text(&page, "customs-status"), "Cleared · entry CE-30001");
    assert_eq!(text(&page, "trk-delivered"), "Delivered Oct 5, 2026, 21:00");
    assert_eq!(text(&page, "step"), "Delivered: confirm receipt");
    assert!(
        w.timers.iter().all(|(_, t)| !t.starts_with("trade:track")),
        "{:?}",
        w.timers
    );

    // Receipt completes the order and pays the store what the buyer paid, less the fee.
    assert_eq!(
        w.step(&mut state, "lin", 19 * DAY, "30001", "receive", &[])
            .0,
        400
    );
    let (status, page) = w.step(&mut state, "omar", 19 * DAY, "30001", "receive", &[]);
    assert_eq!(status, 200);
    assert_eq!(text(&page, "status"), "Completed");
    assert_eq!(w.paid_out(), [208_550]);
    let (_, theirs) = get(&mut state, "lin", 19 * DAY, "/order/30001");
    assert_eq!(
        text(&theirs, "payout"),
        "$2085.50 sent to your bank account on Oct 6, 2026 · service fee $64.50"
    );
    assert!(!has(&page, "payout"), "the payout is the store's line");

    // The review: three ratings, and the store's answer stays under it.
    let (_, pending) = get(&mut state, "omar", 20 * DAY, "/review/reviewList.htm");
    assert!(has(&pending, "todo-30001"));
    let (status, _) = w.step(
        &mut state,
        "omar",
        20 * DAY,
        "30001",
        "review",
        &[("stars", "5"), ("service_stars", "6"), ("title", "x")],
    );
    assert_eq!(status, 400);
    let (status, reviewed) = w.step(
        &mut state,
        "omar",
        20 * DAY,
        "30001",
        "review",
        &[
            ("stars", "5"),
            ("service_stars", "4"),
            ("shipping_stars", "3"),
            ("title", "Solid actuators"),
            ("body", "Customs took a while."),
        ],
    );
    assert_eq!(status, 200);
    assert!(
        text(&reviewed, "done-30001").ends_with(" · product 5★, service 4★, shipment 3★"),
        "{}",
        text(&reviewed, "done-30001")
    );
    w.post(
        &mut state,
        "lin",
        21 * DAY,
        "/api/seller/reviews/linear-actuator/rv1",
        &[("text", "Thank you, Omar.")],
    );
    let (_, page) = get(&mut state, "omar", 21 * DAY, "/order/30001");
    assert_eq!(
        text(&page, "reviewed"),
        "Product 5★ · supplier service 4★ · shipment 3★ · Solid actuators: Customs took a while."
    );
    assert_eq!(
        text(&page, "review-reply"),
        "Supplier's reply: Thank you, Omar."
    );
    assert!(!has(&page, "review"));

    // A dispute inside 30 days of receipt, after the payout: the refund the two agree
    // goes back to the buyer and the store owes it to the site.
    assert_eq!(
        text(&page, "dispute-after"),
        "The supplier was already paid for this order: a refund is taken back from the supplier."
    );
    assert_eq!(attr(&page, "dispute-refund", "value"), "2150.00");
    let (status, page) = w.step(
        &mut state,
        "omar",
        22 * DAY,
        "30001",
        "dispute",
        &[
            ("kind", "Product quality"),
            ("reason", "Twelve units leak"),
            ("refund", "500.00"),
            ("note", "Photos of the seals"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&page, "status"), "In dispute");
    let (_, page) = w.step(
        &mut state,
        "lin",
        23 * DAY,
        "30001",
        "propose",
        &[("refund", "200.00"), ("text", "Replacement seals and $200")],
    );
    assert_eq!(
        text(&page, "prop-p1"),
        "Oct 10, 2026, 09:00 · The supplier offers $200.00: Replacement seals and $200 · Open"
    );
    let (_, page) = get(&mut state, "omar", 23 * DAY, "/order/30001");
    let (status, page2) = w.post(
        &mut state,
        "omar",
        23 * DAY,
        &attr(&page, "accept-p1", "action"),
        &[("proposal", "p1")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&page2, "status"), "Completed");
    assert_eq!(
        text(&page2, "case-1"),
        "Oct 9, 2026 · Product quality: Twelve units leak · Settled by agreement · refunded $200.00"
    );
    assert_eq!(w.refunded(), [20_000]);
    let s = shop(&state);
    let o = &s.orders["30001"];
    assert_eq!(
        (
            o.trade.payout.clawback_cents,
            o.trade.payout.recovered_cents
        ),
        (19_400, 0)
    );
    assert!(o
        .events
        .iter()
        .any(|e| e.what.contains("owes $194.00 back")));
    // Past the window there is no dispute, and after 90 days no review.
    let (_, late) = get(&mut state, "omar", 60 * DAY, "/order/30001");
    assert!(!has(&late, "dispute"));
    assert_eq!(
        w.step(
            &mut state,
            "omar",
            60 * DAY,
            "30001",
            "dispute",
            &[("reason", "Late thought")]
        )
        .0,
        400
    );
}

/// The balance falls due after delivery: the store ships on the initial payment, the
/// order waits for the balance after receipt, and completes when it arrives. On DDP the
/// supplier clears customs.
#[test]
fn a_balance_due_after_delivery_holds_the_order_open_until_it_is_paid() {
    let mut state = load();
    let mut w = World::default();
    drafted(
        &mut w,
        &mut state,
        &[
            ("incoterm", "DDP"),
            ("ship_method", "Express"),
            ("deposit_percent", "50"),
            ("balance_due", "after-delivery"),
            ("balance_days", "7"),
        ],
    );
    w.pay(&mut state, "omar", 2 * DAY, &[("order", "30001")]);
    let (_, page) = get(&mut state, "omar", 2 * DAY, "/order/30001");
    assert_eq!(
        text(&page, "term-pay"),
        "Initial payment 50% ($1000.00) · balance $1000.00 due within 7 days of delivery"
    );
    assert!(!has(&page, "pay-balance"));
    let (status, page) = w.step(
        &mut state,
        "lin",
        3 * DAY,
        "30001",
        "ship",
        &[
            ("tracking", "KX-5512"),
            ("carrier", "Kestrel Express"),
            ("method", "courier"),
        ],
    );
    assert_eq!(status, 200, "{page}");
    assert_eq!(
        text(&page, "auto-confirm"),
        "Receipt is confirmed automatically on Oct 5, 2026."
    );
    // Five days by courier; the supplier pays the duties, so nothing stops at customs.
    w.run(&mut state, 8 * DAY);
    let (_, page) = get(&mut state, "omar", 8 * DAY, "/order/30001");
    assert_eq!(
        text(&page, "trk-delivered"),
        "Delivered Sep 25, 2026, 09:00"
    );
    assert_eq!(
        text(&page, "trk-4"),
        "Sep 24, 2026, 09:00 · 94607, US · Import customs cleared; duties and taxes paid by the supplier"
    );
    assert_eq!(
        text(&page, "customs-amount"),
        "Duty $50.00 + taxes $7.00 = $57.00, paid by the supplier"
    );
    assert!(!has(&page, "pay-duties"));
    // Each side may postpone the automatic confirmation once.
    let (_, page) = w.step(&mut state, "omar", 9 * DAY, "30001", "postpone", &[]);
    assert_eq!(
        text(&page, "auto-confirm"),
        "Receipt is confirmed automatically on Oct 20, 2026."
    );
    assert!(!has(&page, "postpone"));
    assert_eq!(
        w.step(&mut state, "omar", 9 * DAY, "30001", "postpone", &[])
            .0,
        400
    );
    let (_, theirs) = get(&mut state, "lin", 9 * DAY, "/order/30001");
    assert_eq!(
        text(&theirs, "postpone-go"),
        "Postpone the automatic confirmation by 15 days"
    );
    assert_eq!(
        w.step(&mut state, "lin", 9 * DAY, "30001", "postpone", &[])
            .0,
        200
    );
    assert_eq!(shop(&state).orders["30001"].trade.auto_confirm, 48 * DAY);
    // Nobody confirms: the site does, on the postponed day and not before.
    w.run(&mut state, 47 * DAY);
    assert_eq!(shop(&state).orders["30001"].trade.received, 0);
    w.run(&mut state, 48 * DAY);
    let (_, page) = get(&mut state, "omar", 48 * DAY, "/order/30001");
    assert_eq!(text(&page, "status"), "To be received");
    assert_eq!(text(&page, "step"), "Waiting for the balance payment");
    assert_eq!(text(&page, "received"), "Receipt confirmed Nov 4, 2026");
    assert!(shop(&state).orders["30001"].events.iter().any(|e| e.what
        == "Receipt confirmed automatically; the balance of $1000.00 is due by Nov 11, 2026"));
    assert_eq!(text(&page, "pay-balance-go"), "Pay the balance");
    assert!(
        w.paid_out().is_empty(),
        "nothing is paid out on money the site does not hold"
    );
    assert_eq!(
        w.step(
            &mut state,
            "omar",
            48 * DAY,
            "30001",
            "review",
            &[("stars", "5"), ("title", "x")]
        )
        .0,
        400
    );
    assert_eq!(w.waits_for("trade:balance:30001"), Some(55 * DAY));
    w.run(&mut state, 55 * DAY);
    assert!(shop(&state).orders["30001"]
        .events
        .iter()
        .any(|e| e.what == "The balance payment is overdue"));
    w.pay(&mut state, "omar", 56 * DAY, &[("order", "30001")]);
    assert_eq!(shop(&state).orders["30001"].status, "Completed");
    assert_eq!(w.paid_out(), [194_000]);
}

/// On EXW the buyer arranges the freight: quotes compared from the order, a forwarder
/// booked and paid through the rails, and the store hands the goods over to it.
#[test]
fn on_exw_the_buyer_books_a_forwarder_and_the_store_hands_the_goods_over() {
    let mut state = load();
    let mut w = World::default();
    paid(
        &mut w,
        &mut state,
        &[("incoterm", "EXW"), ("ship_method", "Sea freight")],
    );
    let (_, theirs) = get(&mut state, "lin", 2 * DAY + HOUR, "/order/30001");
    assert!(text(&theirs, "ship-wait").contains("The buyer arranges the freight on EXW"));
    assert!(!has(&theirs, "ship") && !has(&theirs, "handover"));
    let (status, refusal) = w.step(
        &mut state,
        "lin",
        2 * DAY + HOUR,
        "30001",
        "ship",
        &[("tracking", "X")],
    );
    assert_eq!(status, 400);
    assert!(
        refusal.contains("has not booked and paid a forwarder"),
        "{refusal}"
    );

    let (_, page) = get(&mut state, "omar", 2 * DAY + HOUR, "/order/30001");
    let arrange = attr(&page, "book-freight", "href");
    assert_eq!(arrange, format!("{LOGISTICS}?order=30001"));
    let (_, page) = get(&mut state, "omar", 2 * DAY + HOUR, &arrange);
    assert_eq!(attr(&page, "quote-origin", "value"), "Jiangsu, CN");
    assert_eq!(attr(&page, "quote-destination", "value"), "94607, US");
    assert!(!has(&page, "quoted"), "no weight yet");
    let (_, page) = get(
        &mut state,
        "omar",
        2 * DAY + HOUR,
        &format!("{LOGISTICS}?order=30001&origin=Shanghai&destination=Oakland&weight=400"),
    );
    assert_eq!(
        text(&page, "quoted"),
        "Quotes for 400 kg from Shanghai to Oakland"
    );
    assert_eq!(
        text(&page, "fq-express-service"),
        "Express · Kestrel Express"
    );
    assert_eq!(text(&page, "fq-express-price"), "$3600.00");
    assert_eq!(text(&page, "fq-air-days"), "9 days");
    assert_eq!(text(&page, "fq-sea-price"), "$480.00");
    assert_eq!(text(&page, "book-sea-go"), "Book Sea freight");
    let (status, quotes) = get(
        &mut state,
        "omar",
        2 * DAY,
        "/api/freight/quotes?weight_kg=400",
    );
    assert_eq!(status, 200);
    let quotes: Value = serde_json::from_str(&quotes).unwrap();
    assert_eq!(
        quotes[2],
        json!({"service": "Sea freight", "forwarder": "Longreach Ocean Lines", "days": 32, "price_cents": 48000})
    );
    let (status, page) = w.post(
        &mut state,
        "omar",
        2 * DAY + HOUR,
        "/api/freight",
        &[
            ("service", "Sea freight"),
            ("origin", "Shanghai"),
            ("destination", "Oakland"),
            ("product", "Linear actuators"),
            ("weight_kg", "400"),
            ("order", "30001"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&page, "lg-lg-1-q"), "Not quoted yet");
    assert_eq!(text(&page, "lg-lg-1-order"), "Order 30001");
    assert_eq!(w.waits_for("freight-quote:lg-1"), Some(2 * DAY + 2 * HOUR));
    let again = w.post(
        &mut state,
        "omar",
        2 * DAY + HOUR,
        "/api/freight",
        &[
            ("service", "Express"),
            ("weight_kg", "400"),
            ("order", "30001"),
        ],
    );
    assert_eq!(again.0, 400);
    assert!(again.1.contains("already booked"), "{}", again.1);
    w.run(&mut state, 2 * DAY + 2 * HOUR);
    let (_, page) = get(&mut state, "omar", 2 * DAY + 3 * HOUR, LOGISTICS);
    assert_eq!(text(&page, "lg-lg-1-q"), "$480.00");
    assert_eq!(text(&page, "lgpay-lg-1-go"), "Pay freight order lg-1");
    assert_eq!(attr(&page, "lgpay-lg-1", "action"), "/payment/checkout");
    // The older address leads to the checkout too; the site marks nothing paid itself.
    let (status, checkout) = w.post(
        &mut state,
        "omar",
        2 * DAY + 3 * HOUR,
        "/api/freight/lg-1/pay",
        &[],
    );
    assert_eq!(status, 200);
    assert!(
        text(&checkout, "bill-amount").contains("$480.00"),
        "{checkout}"
    );
    assert_eq!(shop(&state).freight["lg-1"].status, "Unpaid");
    w.pay(
        &mut state,
        "omar",
        2 * DAY + 4 * HOUR,
        &[("freight", "lg-1")],
    );
    let s = shop(&state);
    assert_eq!(
        (s.freight["lg-1"].status.as_str(), s.freight["lg-1"].paid),
        ("To be shipped", 2 * DAY + 4 * HOUR)
    );
    assert!(s.orders["30001"]
        .events
        .iter()
        .any(|e| e.what.contains("Freight booked with Longreach Ocean Lines")));
    assert!(
        w.waits_for("trade:freight:lg-1:1").is_none(),
        "it waits for the supplier's goods"
    );

    // Were the order closed now, the forwarder would be let go and its fee sent back.
    {
        let (mut state, mut w) = (state.clone(), World::default());
        w.step(
            &mut state,
            "omar",
            2 * DAY + 5 * HOUR,
            "30001",
            "dispute",
            &[("reason", "Changed plans")],
        );
        w.step(
            &mut state,
            "lin",
            2 * DAY + 6 * HOUR,
            "30001",
            "refund",
            &[],
        );
        let s = shop(&state);
        assert_eq!(s.orders["30001"].status, "Closed");
        assert_eq!(s.freight["lg-1"].status, "Closed");
        assert_eq!(w.refunded(), [200_000, 48_000]);
        assert!(s.freight["lg-1"]
            .events
            .last()
            .unwrap()
            .what
            .ends_with("$480.00 refunded"));
    }
    let (_, theirs) = get(&mut state, "lin", 3 * DAY, "/order/30001");
    assert_eq!(
        text(&theirs, "handover-go"),
        "Hand the goods over to Longreach Ocean Lines"
    );
    let (status, page) = w.post(
        &mut state,
        "lin",
        3 * DAY,
        &attr(&theirs, "handover", "action"),
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "trk-line"),
        "Longreach Ocean Lines · Sea freight · tracking WB-LG-1-30001 · shipped Sep 20, 2026 · expected Oct 22, 2026"
    );
    assert_eq!(
        text(&page, "term-deliverby"),
        "Delivery guaranteed by Nov 1, 2026"
    );
    let s = shop(&state);
    assert_eq!(
        s.orders["30001"].trade.shipment.as_ref().unwrap().freight,
        "lg-1"
    );
    assert_eq!(s.freight["lg-1"].status, "To be received");
    // The buyer owes the duties on EXW; the freight order shows the same journey.
    w.run(&mut state, 33 * DAY);
    w.pay(
        &mut state,
        "omar",
        33 * DAY,
        &[("order", "30001"), ("for", "duties")],
    );
    w.run(&mut state, 36 * DAY);
    let (_, page) = get(&mut state, "omar", 36 * DAY, LOGISTICS);
    assert_eq!(
        text(&page, "lg-lg-1-ev-9"),
        "Oct 23, 2026, 09:00 · Delivered"
    );
    assert_eq!(shop(&state).freight["lg-1"].delivered, 36 * DAY);
    assert!(
        !has(&page, "lgrecv-lg-1"),
        "receipt is confirmed on the order"
    );
    assert_eq!(
        w.post(
            &mut state,
            "omar",
            36 * DAY,
            "/api/freight/lg-1/receive",
            &[]
        )
        .0,
        400
    );
    w.step(&mut state, "omar", 36 * DAY, "30001", "receive", &[]);
    let s = shop(&state);
    assert_eq!(
        (
            s.orders["30001"].status.as_str(),
            s.freight["lg-1"].status.as_str()
        ),
        ("Completed", "Completed")
    );
}

/// Freight on a term where the supplier ships is the supplier's; a freight order for
/// goods of the buyer's own is quoted, paid, tracked by the clock and received.
#[test]
fn a_freight_order_of_the_buyers_own_moves_by_the_clock() {
    let mut state = load();
    let mut w = World::default();
    paid(&mut w, &mut state, &[("incoterm", "CIF")]);
    let refused = w.post(
        &mut state,
        "omar",
        2 * DAY,
        "/api/freight",
        &[
            ("service", "Express"),
            ("weight_kg", "10"),
            ("order", "30001"),
        ],
    );
    assert_eq!(refused.0, 400);
    assert!(
        refused.1.contains("the supplier arranges the freight"),
        "{}",
        refused.1
    );
    let (_, page) = get(
        &mut state,
        "omar",
        2 * DAY,
        &format!("{LOGISTICS}?order=30001&weight=10"),
    );
    assert_eq!(
        text(&page, "quote-note"),
        "The supplier arranges the freight on this order's trade term."
    );
    assert!(!has(&page, "book-express"));

    let (_, page) = get(
        &mut state,
        "omar",
        2 * DAY,
        &format!("{LOGISTICS}?origin=Shenzhen&destination=Oakland&weight=20&product=Fixtures"),
    );
    assert_eq!(text(&page, "fq-air-price"), "$110.00");
    assert_eq!(
        text(&page, "fq-sea-price"),
        "$45.00",
        "the forwarder's minimum"
    );
    let (status, booked) = w.api(
        &mut state,
        "omar",
        2 * DAY,
        "/api/freight",
        json!({"service": "air", "origin": "Shenzhen", "destination": "Oakland", "product": "Fixtures", "weight_kg": 20}),
    );
    assert_eq!(status, 200);
    assert_eq!(
        (booked["id"].as_str(), booked["status"].as_str()),
        (Some("lg-1"), Some("Waiting for forwarder's quote"))
    );
    assert_eq!(
        w.api(
            &mut state,
            "omar",
            2 * DAY,
            "/api/freight",
            json!({"service": "air", "origin": "A", "destination": "B"})
        )
        .0,
        400
    );
    w.run(&mut state, 2 * DAY + HOUR);
    w.pay(&mut state, "omar", 3 * DAY, &[("freight", "lg-1")]);
    assert_eq!(w.waits_for("trade:freight:lg-1:1"), Some(4 * DAY));
    w.run(&mut state, 4 * DAY);
    let (_, page) = get(&mut state, "omar", 4 * DAY, LOGISTICS);
    assert_eq!(text(&page, "lg-lg-1-s"), "To be received");
    assert_eq!(
        text(&page, "lg-lg-1-ev-3"),
        "Sep 21, 2026, 09:00 · Collected at origin"
    );
    assert_eq!(text(&page, "lgrecv-lg-1-go"), "Confirm receipt of lg-1");
    w.run(&mut state, 13 * DAY);
    let s = shop(&state);
    assert_eq!(
        s.freight["lg-1"].delivered,
        13 * DAY,
        "one day to collect and nine by air"
    );
    assert_eq!(s.freight["lg-1"].events.last().unwrap().what, "Delivered");
    let (_, page) = w.post(
        &mut state,
        "omar",
        13 * DAY,
        "/api/freight/lg-1/receive",
        &[],
    );
    assert_eq!(text(&page, "lg-completed"), "Completed/Closed (1)");
    assert_eq!(
        w.post(
            &mut state,
            "eve",
            13 * DAY,
            "/api/freight/lg-1/receive",
            &[]
        )
        .0,
        400
    );
    // A booking nobody paid can be cancelled.
    w.post(
        &mut state,
        "omar",
        14 * DAY,
        "/api/freight",
        &[
            ("service", "Sea freight"),
            ("origin", "Ningbo"),
            ("destination", "Oakland"),
            ("weight_kg", "900"),
        ],
    );
    let (_, page) = get(&mut state, "omar", 14 * DAY, LOGISTICS);
    assert_eq!(text(&page, "lgcancel-lg-2-go"), "Cancel freight order lg-2");
    w.post(
        &mut state,
        "omar",
        14 * DAY,
        "/api/freight/lg-2/cancel",
        &[],
    );
    assert_eq!(shop(&state).freight["lg-2"].status, "Closed");
    w.run(&mut state, 15 * DAY);
    assert_eq!(
        shop(&state).freight["lg-2"].quote_cents,
        0,
        "no quote for a cancelled booking"
    );
    let (status, one) = get(&mut state, "omar", 15 * DAY, "/api/freight/lg-1");
    assert_eq!(status, 200);
    assert!(one.contains("\"Completed\""));
}

/// A world holds a shipment at customs: the journey stops, the page says why, and it
/// goes on when the buyer sends the document or the world clears it.
#[test]
fn a_shipment_held_at_customs_waits_for_a_document_or_for_the_world() {
    for by_document in [true, false] {
        let mut state = load();
        let mut w = World::default();
        shipped(&mut w, &mut state, &[("incoterm", "DDP")]);
        w.run(&mut state, 5 * DAY);
        cw_internet::merge(
            &mut state,
            &json!({"orders": {"30001": {"trade": {"shipment": {"customs": {
                "status": "Held", "hold_reason": "A commercial invoice is missing"}}}}}}),
        );
        w.run(&mut state, 9 * DAY);
        let s = shop(&state);
        let sh = s.orders["30001"].trade.shipment.as_ref().unwrap();
        assert_eq!((sh.stage, sh.delivered), (3, 0), "the journey stopped");
        assert_eq!(
            sh.events
                .iter()
                .filter(|e| e.what.starts_with("Held at customs"))
                .count(),
            1,
            "said once"
        );
        let (_, page) = get(&mut state, "omar", 9 * DAY, "/order/30001");
        assert_eq!(text(&page, "customs-status"), "Held");
        assert_eq!(
            text(&page, "customs-hold"),
            "Held at customs: A commercial invoice is missing"
        );
        assert_eq!(text(&page, "step"), "Customs: Held");
        assert!(!has(&page, "receive"));
        assert_eq!(attr(&page, "customs-doc", "enctype"), "multipart/form-data");
        let (_, theirs) = get(&mut state, "lin", 9 * DAY, "/order/30001");
        assert!(has(&theirs, "customs-hold") && !has(&theirs, "customs-doc"));
        if by_document {
            assert_eq!(
                w.step(
                    &mut state,
                    "omar",
                    9 * DAY,
                    "30001",
                    "customs-document",
                    &[]
                )
                .0,
                400
            );
            assert_eq!(
                w.step(
                    &mut state,
                    "lin",
                    9 * DAY,
                    "30001",
                    "customs-document",
                    &[("note", "x")]
                )
                .0,
                400
            );
            let (status, page) = w.send(
                &mut state,
                "omar",
                9 * DAY + HOUR,
                &upload(
                    "/api/orders/30001/customs-document",
                    &[("note", "Commercial invoice CI-2209")],
                    ("invoice.pdf", "application/pdf", b"%PDF-1.4 invoice"),
                ),
            );
            assert_eq!(status, 200);
            assert_eq!(
                text(&page, "customs-document"),
                "Attached: invoice.pdf (16 B)"
            );
            assert!(!has(&page, "customs-hold"));
            assert_eq!(
                w.step(
                    &mut state,
                    "omar",
                    9 * DAY + HOUR,
                    "30001",
                    "customs-document",
                    &[("note", "again")]
                )
                .0,
                400
            );
        } else {
            cw_internet::merge(
                &mut state,
                &json!({"orders": {"30001": {"trade": {"shipment": {"customs": {"status": "Cleared"}}}}}}),
            );
        }
        w.run(&mut state, 14 * DAY);
        let s = shop(&state);
        let sh = s.orders["30001"].trade.shipment.as_ref().unwrap();
        assert!(sh.delivered > 9 * DAY, "it went on: {:?}", sh.events);
        assert_eq!(sh.customs.status, "Cleared");
    }
}

/// The guarantees: a cancellation with no reason inside two hours of payment, one for a
/// shipment that did not leave by its date, and a coupon for a late delivery.
#[test]
fn the_guarantees_refund_a_late_shipment_and_compensate_a_late_delivery() {
    // Inside two hours, for no reason.
    let mut state = load();
    let mut w = World::default();
    paid(&mut w, &mut state, &[("incoterm", "DDP")]);
    let (_, page) = get(&mut state, "omar", 2 * DAY + HOUR, "/order/30001");
    assert_eq!(
        text(&page, "cancel-go"),
        "Cancel the order for a full refund"
    );
    assert_eq!(
        text(&page, "cancel-why"),
        "You may cancel without a reason until Sep 19, 2026, 11:00, 2 hours after payment."
    );
    assert_eq!(
        w.step(&mut state, "lin", 2 * DAY + HOUR, "30001", "cancel", &[])
            .0,
        400
    );
    let (status, page) = w.step(&mut state, "omar", 2 * DAY + HOUR, "30001", "cancel", &[]);
    assert_eq!(status, 200);
    assert_eq!(text(&page, "status"), "Closed");
    assert_eq!(w.refunded(), [200_000]);
    let s = shop(&state);
    assert_eq!(
        s.products["linear-actuator"].stock, 2100,
        "the stock is back"
    );
    assert_eq!(s.refundable("30001"), 0);
    let (_, list) = get(
        &mut state,
        "omar",
        3 * DAY,
        "/refund/list.htm?show=refunded",
    );
    assert_eq!(
        text(&list, "rf-30001"),
        "Order 30001 · Closed · refunded $2000.00 on Sep 19, 2026"
    );
    assert_eq!(
        w.step(
            &mut state,
            "omar",
            3 * DAY,
            "30001",
            "review",
            &[("stars", "5"), ("title", "x")]
        )
        .0,
        400
    );

    // After two hours there is no reason-free cancellation; after the ship-by date there is.
    let mut state = load();
    let mut w = World::default();
    paid(
        &mut w,
        &mut state,
        &[("incoterm", "DDP"), ("ship_days", "10")],
    );
    let (_, page) = get(&mut state, "omar", 2 * DAY + 3 * HOUR, "/order/30001");
    assert!(!has(&page, "cancel"));
    let (status, refusal) = w.step(
        &mut state,
        "omar",
        2 * DAY + 3 * HOUR,
        "30001",
        "cancel",
        &[],
    );
    assert_eq!(status, 400);
    assert!(refusal.contains("within 2 hours of payment"), "{refusal}");
    let (_, page) = get(&mut state, "omar", 13 * DAY, "/order/30001");
    assert_eq!(
        text(&page, "cancel-why"),
        "The order was not shipped by Sep 29, 2026: you may cancel it and are refunded in full."
    );
    let (_, page) = w.step(&mut state, "omar", 13 * DAY, "30001", "cancel", &[]);
    assert_eq!(text(&page, "status"), "Closed");
    assert_eq!(
        text(&page, "claim"),
        "Cancelled for late shipment (1 day late): $2000.00 refunded"
    );
    assert_eq!(w.refunded(), [200_000]);

    // Delivered after the guaranteed date: 10% of the order, capped at $100, as a coupon.
    let mut state = load();
    let mut w = World::default();
    shipped(&mut w, &mut state, &[("incoterm", "DDP")]);
    let (_, page) = get(&mut state, "omar", 4 * DAY, "/order/30001");
    assert_eq!(
        text(&page, "term-deliverby"),
        "Delivery guaranteed by Sep 28, 2026"
    );
    assert!(!has(&page, "compensation"));
    let (status, refusal) = w.step(&mut state, "omar", 4 * DAY, "30001", "compensation", &[]);
    assert_eq!(status, 400);
    assert!(refusal.contains("the order is not late"), "{refusal}");
    // The world keeps it at customs for a fortnight.
    cw_internet::merge(
        &mut state,
        &json!({"orders": {"30001": {"trade": {"shipment": {"customs": {
            "status": "Held", "hold_reason": "Inspection by the port authority"}}}}}}),
    );
    w.run(&mut state, 18 * DAY);
    cw_internet::merge(
        &mut state,
        &json!({"orders": {"30001": {"trade": {"shipment": {"customs": {"status": "Clearance in progress"}}}}}}),
    );
    w.run(&mut state, 25 * DAY);
    let s = shop(&state);
    let delivered = s.orders["30001"].trade.shipment.as_ref().unwrap().delivered;
    assert!(delivered > 11 * DAY, "late: {delivered}");
    let (_, page) = get(&mut state, "omar", 25 * DAY, "/order/30001");
    assert_eq!(text(&page, "compensation-go"), "Apply for compensation");
    assert_eq!(
        w.step(&mut state, "lin", 25 * DAY, "30001", "compensation", &[])
            .0,
        400
    );
    let (status, page) = w.step(&mut state, "omar", 25 * DAY, "30001", "compensation", &[]);
    assert_eq!(status, 200);
    assert!(
        text(&page, "claim").contains("a coupon of $100.00 · Coupon issued"),
        "{}",
        text(&page, "claim")
    );
    assert!(!has(&page, "compensation"));
    assert_eq!(
        w.step(&mut state, "omar", 25 * DAY, "30001", "compensation", &[])
            .0,
        400,
        "one claim an order"
    );
    let s = shop(&state);
    let coupon = &s.coupons["otd-30001"];
    assert_eq!(
        (coupon.off_cents, coupon.expires, &coupon.collected[..]),
        (10_000, 115 * DAY, &["omar".to_owned()][..])
    );
    let (_, wallet) = get(
        &mut state,
        "omar",
        26 * DAY,
        "/coupon/buyer_coupon_list.htm",
    );
    assert!(has(&wallet, "coupon-otd-30001"));

    // More than 30 days past the promised date is too late to claim.
    let mut state = load();
    let mut w = World::default();
    shipped(&mut w, &mut state, &[("incoterm", "DDP")]);
    cw_internet::merge(
        &mut state,
        &json!({"orders": {"30001": {"trade": {"shipment": {"delivered": 20 * DAY}}}}}),
    );
    let (_, page) = get(&mut state, "omar", 45 * DAY, "/order/30001");
    assert!(!has(&page, "compensation"));
    let (status, refusal) = w.step(&mut state, "omar", 45 * DAY, "30001", "compensation", &[]);
    assert_eq!(status, 400);
    assert!(
        refusal.contains("within 30 days of the promised date"),
        "{refusal}"
    );
}

fn dispute(w: &mut World, state: &mut Value, tick: u64, more: &[(&str, &str)]) -> String {
    let mut fields = vec![("reason", "Forty units are scratched")];
    fields.extend_from_slice(more);
    let (status, page) = w.step(state, "omar", tick, "30001", "dispute", &fields);
    assert_eq!(status, 200, "{page}");
    assert_eq!(text(&page, "status"), "In dispute");
    page
}

/// A dispute the two sides end themselves: the store accepts, the buyer takes an offer,
/// or the buyer withdraws after a rejection.
#[test]
fn a_dispute_ends_by_acceptance_by_an_offer_or_by_withdrawal() {
    // Refusals, then the store accepts the whole request.
    let mut state = load();
    let mut w = World::default();
    shipped(&mut w, &mut state, &[("incoterm", "DDP")]);
    for (body, why) in [
        (&[("reason", "")][..], "say what is wrong"),
        (
            &[("reason", "x"), ("kind", "Weather")][..],
            "the problem is one of",
        ),
        (
            &[("reason", "x"), ("refund", "2000.01")][..],
            "at most $2000.00",
        ),
        (
            &[("reason", "x"), ("refund", "0")][..],
            "a refund amount is required",
        ),
    ] {
        let (status, refusal) = w.step(&mut state, "omar", 4 * DAY, "30001", "dispute", body);
        assert_eq!(status, 400);
        assert!(refusal.contains(why), "{refusal}");
    }
    assert_eq!(
        w.step(
            &mut state,
            "lin",
            4 * DAY,
            "30001",
            "dispute",
            &[("reason", "x")]
        )
        .0,
        400
    );
    let page = dispute(&mut w, &mut state, 4 * DAY, &[("kind", "product quality")]);
    assert_eq!(
        text(&page, "case-status"),
        "Negotiating · the supplier answers by Sep 24, 2026"
    );
    assert_eq!(
        text(&page, "case-ask"),
        "Product quality · Refund asked: the whole order"
    );
    assert_eq!(
        w.waits_for("trade:respond:30001:604800000000"),
        Some(7 * DAY)
    );
    assert_eq!(
        w.step(
            &mut state,
            "omar",
            4 * DAY,
            "30001",
            "dispute",
            &[("reason", "again")]
        )
        .0,
        400
    );
    assert_eq!(
        w.step(&mut state, "omar", 4 * DAY, "30001", "refund", &[])
            .0,
        400,
        "the store refunds"
    );
    assert_eq!(
        w.step(&mut state, "omar", 4 * DAY, "30001", "escalate", &[])
            .0,
        400,
        "not before 3 days or an answer"
    );
    let (_, list) = get(&mut state, "lin", 4 * DAY, "/refund/list.htm");
    assert_eq!(
        text(&list, "rf-30001"),
        "Order 30001 · Negotiating · Product quality · Refund asked: the whole order · Forty units are scratched"
    );
    let (_, theirs) = get(&mut state, "lin", 4 * DAY, "/order/30001");
    assert_eq!(text(&theirs, "refund-go"), "Accept the request and refund");
    let (status, page) = w.step(&mut state, "lin", 5 * DAY, "30001", "refund", &[]);
    assert_eq!(status, 200);
    assert_eq!(text(&page, "status"), "Closed");
    assert_eq!(w.refunded(), [200_000]);
    let (_, list) = get(
        &mut state,
        "omar",
        6 * DAY,
        "/refund/list.htm?show=refunded",
    );
    assert_eq!(
        text(&list, "rf-30001-1"),
        "Order 30001 · Accepted by the supplier · refunded $2000.00 · Forty units are scratched"
    );
    let (status, cases) = get(&mut state, "omar", 6 * DAY, "/api/refunds");
    assert_eq!(status, 200);
    let cases: Value = serde_json::from_str(&cases).unwrap();
    assert_eq!(cases[0]["dispute"]["outcome"], "Accepted by the supplier");
    // The stale timer of the closed case does nothing.
    w.run(&mut state, 30 * DAY);
    assert_eq!(shop(&state).orders["30001"].status, "Closed");
    assert!(w.paid_out().is_empty());

    // An offer of part of it, accepted: the order goes on and the rest is the store's.
    let mut state = load();
    let mut w = World::default();
    shipped(&mut w, &mut state, &[("incoterm", "DDP")]);
    dispute(&mut w, &mut state, 4 * DAY, &[("refund", "800.00")]);
    for (body, why) in [
        (&[("refund", "0")][..], "reject the request"),
        (&[("refund", "2500.00")][..], "at most $2000.00"),
        (&[("refund", "abc")][..], "is not a price"),
    ] {
        let (status, refusal) = w.step(&mut state, "lin", 5 * DAY, "30001", "propose", body);
        assert_eq!(status, 400);
        assert!(refusal.contains(why), "{refusal}");
    }
    assert_eq!(
        w.step(
            &mut state,
            "omar",
            5 * DAY,
            "30001",
            "propose",
            &[("refund", "5")]
        )
        .0,
        400
    );
    assert_eq!(
        w.step(&mut state, "omar", 5 * DAY, "30001", "accept", &[])
            .0,
        400,
        "nothing to accept yet"
    );
    w.step(
        &mut state,
        "lin",
        5 * DAY,
        "30001",
        "propose",
        &[("refund", "300.00")],
    );
    let (status, order) = w.api(
        &mut state,
        "lin",
        5 * DAY + HOUR,
        "/api/orders/30001/propose",
        json!({"refund": "450.00", "text": "Final"}),
    );
    assert_eq!(status, 200);
    assert_eq!(order["dispute"]["proposals"][0]["state"], "Replaced");
    assert_eq!(order["dispute"]["proposals"][1]["refund_cents"], 45_000);
    let (_, page) = get(&mut state, "omar", 6 * DAY, "/order/30001");
    assert_eq!(text(&page, "accept-p2-go"), "Accept the offer of $450.00");
    assert!(!has(&page, "accept-p1"));
    assert!(text(&page, "case-status").starts_with("Negotiating · goes to the platform on"));
    assert_eq!(
        w.step(&mut state, "lin", 6 * DAY, "30001", "accept", &[]).0,
        400,
        "the buyer accepts"
    );
    let (status, order) = w.api(
        &mut state,
        "omar",
        6 * DAY,
        "/api/orders/30001/accept",
        json!({}),
    );
    assert_eq!(status, 200);
    assert_eq!(order["status"], "To be received");
    assert_eq!(order["trade"]["cases"][0]["refund_cents"], 45_000);
    assert_eq!(w.refunded(), [45_000]);
    w.run(&mut state, 9 * DAY);
    w.step(&mut state, "omar", 9 * DAY, "30001", "receive", &[]);
    assert_eq!(shop(&state).orders["30001"].status, "Completed");
    assert_eq!(w.paid_out(), [150_350], "$1550.00 less 3%");

    // A rejection with evidence; the buyer adds theirs, then gives up.
    let mut state = load();
    let mut w = World::default();
    shipped(&mut w, &mut state, &[("incoterm", "DDP")]);
    dispute(&mut w, &mut state, 4 * DAY, &[]);
    assert_eq!(
        w.step(&mut state, "lin", 5 * DAY, "30001", "reject", &[]).0,
        400,
        "a rejection gives its reasons"
    );
    let (status, page) = w.send(
        &mut state,
        "lin",
        5 * DAY,
        &upload(
            "/api/orders/30001/reject",
            &[("note", "Packed and photographed unscratched")],
            ("packing.jpg", "image/jpeg", b"JFIF packing line"),
        ),
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "prop-p1"),
        "Sep 22, 2026, 09:00 · The supplier rejected the request: Packed and photographed unscratched · Open"
    );
    assert_eq!(text(&page, "evi-0-file"), "Attached: packing.jpg (17 B)");
    let (status, order) = w.api(
        &mut state,
        "omar",
        5 * DAY + HOUR,
        "/api/orders/30001/evidence",
        json!({"note": "Photos on arrival", "file": {"name": "arrival.txt", "mime": "text/plain", "data": "c2NyYXRjaGVz"}}),
    );
    assert_eq!(status, 200);
    assert_eq!(order["dispute"]["evidence"][1]["file"]["size"], 9);
    let (_, file) = get(
        &mut state,
        "lin",
        5 * DAY + HOUR,
        "/api/orders/30001/files/e1-1",
    );
    assert_eq!(file, "scratches");
    assert_eq!(
        w.step(&mut state, "omar", 5 * DAY + HOUR, "30001", "evidence", &[])
            .0,
        400
    );
    assert_eq!(
        w.step(&mut state, "omar", 5 * DAY + HOUR, "30001", "accept", &[])
            .0,
        400,
        "an offer of nothing is not accepted"
    );
    let (_, page) = get(&mut state, "omar", 5 * DAY + HOUR, "/order/30001");
    assert!(has(&page, "escalate") && has(&page, "withdraw") && !has(&page, "accept-p1"));
    assert_eq!(
        w.step(&mut state, "lin", 5 * DAY + HOUR, "30001", "withdraw", &[])
            .0,
        400
    );
    let (_, page) = w.step(&mut state, "omar", 6 * DAY, "30001", "withdraw", &[]);
    assert_eq!(text(&page, "status"), "To be received");
    assert_eq!(
        text(&page, "case-1"),
        "Sep 21, 2026 · Other: Forty units are scratched · Withdrawn · refunded $0.00"
    );
    assert!(w.refunded().is_empty());
    // Several disputes an order: a second one can follow.
    dispute(&mut w, &mut state, 7 * DAY, &[("kind", "Other")]);
    assert_eq!(shop(&state).orders["30001"].trade.cases.len(), 1);
}

/// A dispute nobody settles: the platform takes it after 3 business days, takes evidence
/// for 3 days and rules 2 business days later, by its own rule or as a world wrote.
#[test]
fn an_unanswered_dispute_escalates_and_the_platform_rules() {
    // No answer, paid by wire: escalation. Only the buyer gave evidence: refunded.
    let mut state = load();
    let mut w = World::default();
    shipped(&mut w, &mut state, &[("incoterm", "DDP")]);
    dispute(
        &mut w,
        &mut state,
        4 * DAY,
        &[("refund", "600.00"), ("note", "Photos of the scratches")],
    );
    w.run(&mut state, 7 * DAY);
    let (_, page) = get(&mut state, "omar", 7 * DAY, "/order/30001");
    assert_eq!(
        text(&page, "case-status"),
        "Escalated to the platform · evidence until Sep 27, 2026 · decision by Sep 29, 2026"
    );
    assert!(has(&page, "evidence") && !has(&page, "escalate"));
    assert_eq!(
        w.waits_for("trade:decide:30001:1036800000000"),
        Some(12 * DAY)
    );
    let (_, theirs) = get(&mut state, "lin", 7 * DAY, "/order/30001");
    assert!(
        has(&theirs, "refund") && !has(&theirs, "propose"),
        "the store may still concede"
    );
    assert_eq!(
        w.step(
            &mut state,
            "lin",
            7 * DAY,
            "30001",
            "propose",
            &[("refund", "5.00")]
        )
        .0,
        400
    );
    // Evidence is taken for three days and no longer.
    assert_eq!(
        w.step(
            &mut state,
            "omar",
            9 * DAY,
            "30001",
            "evidence",
            &[("note", "A second batch of photos")]
        )
        .0,
        200
    );
    let (status, refusal) = w.step(
        &mut state,
        "lin",
        10 * DAY + HOUR,
        "30001",
        "evidence",
        &[("note", "Too late")],
    );
    assert_eq!(status, 400);
    assert!(refusal.contains("no more evidence"), "{refusal}");
    w.run(&mut state, 12 * DAY);
    let (_, page) = get(&mut state, "omar", 12 * DAY, "/order/30001");
    assert_eq!(text(&page, "status"), "To be received");
    assert_eq!(
        text(&page, "case-1"),
        "Sep 21, 2026 · Other: Forty units are scratched · Decided by the platform · refunded $600.00"
    );
    assert_eq!(w.refunded(), [60_000]);
    let s = shop(&state);
    let ruled = s.orders["30001"].trade.cases[0].decision.clone().unwrap();
    assert_eq!(
        ruled.text,
        "The buyer is refunded $600.00: only the buyer gave evidence."
    );

    // Both gave evidence: half. The store answered, so the timer escalates, never refunds.
    let mut state = load();
    let mut w = World::default();
    shipped(&mut w, &mut state, &[("incoterm", "DDP")]);
    dispute(
        &mut w,
        &mut state,
        4 * DAY,
        &[("refund", "600.00"), ("note", "Photos")],
    );
    w.step(
        &mut state,
        "lin",
        5 * DAY,
        "30001",
        "reject",
        &[("note", "Our packing photos")],
    );
    let (status, _) = w.step(&mut state, "omar", 5 * DAY + HOUR, "30001", "escalate", &[]);
    assert_eq!(
        status, 200,
        "the buyer may escalate once the supplier has answered"
    );
    w.run(&mut state, 20 * DAY);
    assert_eq!(w.refunded(), [30_000]);
    assert_eq!(
        shop(&state).orders["30001"].trade.cases[0]
            .decision
            .as_ref()
            .unwrap()
            .text,
        "The buyer is refunded $300.00: both sides gave evidence."
    );

    // "Not received" against a tracking that shows delivery: nothing.
    let mut state = load();
    let mut w = World::default();
    shipped(&mut w, &mut state, &[("incoterm", "DDP")]);
    w.run(&mut state, 9 * DAY);
    dispute(
        &mut w,
        &mut state,
        9 * DAY,
        &[("kind", "Not received"), ("note", "Nothing at the dock")],
    );
    let (_, page) = get(&mut state, "lin", 12 * DAY, "/order/30001");
    assert_eq!(text(&page, "escalate-go"), "Escalate to the platform");
    w.step(&mut state, "lin", 12 * DAY, "30001", "escalate", &[]);
    w.run(&mut state, 30 * DAY);
    let s = shop(&state);
    assert_eq!(
        s.orders["30001"].trade.cases[0]
            .decision
            .as_ref()
            .unwrap()
            .text,
        "No refund: the tracking shows the shipment was delivered."
    );
    assert!(w.refunded().is_empty());
    // Back where it stood, the order was confirmed by the site on its day and paid out.
    assert_eq!(s.orders["30001"].status, "Completed");
    assert_eq!(w.paid_out(), [194_000]);

    // A ruling a world wrote is the ruling.
    let mut state = load();
    let mut w = World::default();
    shipped(&mut w, &mut state, &[("incoterm", "DDP")]);
    dispute(&mut w, &mut state, 4 * DAY, &[]);
    w.run(&mut state, 7 * DAY);
    cw_internet::merge(
        &mut state,
        &json!({"orders": {"30001": {"dispute": {"decision": {"refund_cents": 12_345, "text": "A quarter of the lot is replaced in cash."}}}}}),
    );
    let (_, page) = get(&mut state, "omar", 8 * DAY, "/order/30001");
    assert!(!has(&page, "decision"), "not shown before it is issued");
    w.run(&mut state, 12 * DAY);
    assert_eq!(w.refunded(), [12_345]);
    assert!(shop(&state).orders["30001"]
        .events
        .iter()
        .any(|e| e.what == "The platform decided: A quarter of the lot is replaced in cash."));
}

/// An order of $5,000 or less paid online is refunded automatically when the supplier
/// does not answer; a failed inspection decides a quality dispute; a return waits for
/// the goods.
#[test]
fn a_quick_refund_a_failed_inspection_and_a_return() {
    // Paid by card (the payment is the seed's: the card network is not in this test).
    let mut state = load();
    cw_internet::merge(
        &mut state,
        &json!({
            "orders": {"30001": {"id": "30001", "buyer": "omar", "supplier": "corvane", "status": "To be shipped",
                "tick": DAY, "paid": DAY, "paid_with": "card", "total_cents": 129_000,
                "items": [{"product": "linear-actuator", "title": "Linear Actuator", "qty": 50, "price_cents": 2580}]}},
            "payments": {"pay-1": {"id": "pay-1", "order": "30001", "purpose": "full", "payer": "omar",
                "amount_cents": 129_000, "fee_cents": 3857, "method": "card", "status": "paid", "created": DAY,
                "paid": DAY, "code": "PAY-1", "reference": "net-77", "last4": "4417"}},
            "rails": {"next": 1}, "next_order": 30002
        }),
    );
    let mut w = World::default();
    dispute(&mut w, &mut state, 4 * DAY, &[("kind", "Late shipment")]);
    w.run(&mut state, 7 * DAY);
    let s = shop(&state);
    let o = &s.orders["30001"];
    assert_eq!(
        (o.status.as_str(), o.trade.cases[0].outcome.as_str()),
        ("Closed", "Quick refund")
    );
    // The supplier did not ship and the whole order goes back before anything shipped:
    // the card's $38.57 fee goes back with it.
    assert_eq!(w.refunded(), [129_000 + 3_857]);
    assert_eq!(s.payments["pay-1"].fee_refunded_cents, 3_857);
    assert!(w.sent[0].url.ends_with("cardnet.test/refund"));

    // A world fails the inspection before its report; the buyer disputes with the report.
    let mut state = load();
    let mut w = World::default();
    paid(&mut w, &mut state, &[("incoterm", "DDP")]);
    w.step(
        &mut state,
        "omar",
        2 * DAY + 3 * HOUR,
        "30001",
        "inspect",
        &[("kind", "advanced")],
    );
    let (_, page) = get(&mut state, "omar", 2 * DAY + 3 * HOUR, "/order/30001");
    assert_eq!(
        text(&page, "insp-cancel-go"),
        "Withdraw the inspection order"
    );
    w.pay(
        &mut state,
        "omar",
        2 * DAY + 4 * HOUR,
        &[("order", "30001"), ("for", "inspection")],
    );
    cw_internet::merge(
        &mut state,
        &json!({"orders": {"30001": {"trade": {"inspection": {"result": "Failed",
            "report": "31 of 80 sampled units fail the 1500 N load test."}}}}}),
    );
    w.run(&mut state, 6 * DAY);
    let (_, page) = get(&mut state, "omar", 6 * DAY, "/order/30001");
    assert_eq!(
        text(&page, "insp-status"),
        "Inspection: Advanced · Failed · fee $178.00 · reported Sep 22, 2026"
    );
    assert_eq!(
        text(&page, "insp-report"),
        "Report: 31 of 80 sampled units fail the 1500 N load test."
    );
    assert_eq!(
        text(&page, "dispute-inspection-go"),
        "Open a dispute with the inspection report"
    );
    let (status, page) = w.post(
        &mut state,
        "omar",
        6 * DAY,
        &attr(&page, "dispute-inspection", "action"),
        &[
            ("kind", "Product quality"),
            ("reason", "The inspection report failed."),
            ("inspection", "yes"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "evi-0"),
        "Sep 22, 2026, 13:00 · Buyer's evidence: Inspection report (Inspection: Advanced): Failed. 31 of 80 sampled units fail the 1500 N load test. · Northgate Inspection Services"
    );
    // The store offers too little; the buyer escalates; the report decides.
    w.step(
        &mut state,
        "lin",
        7 * DAY,
        "30001",
        "propose",
        &[("refund", "100.00")],
    );
    w.step(&mut state, "omar", 7 * DAY, "30001", "escalate", &[]);
    w.run(&mut state, 20 * DAY);
    let s = shop(&state);
    let o = &s.orders["30001"];
    assert_eq!(
        o.trade.cases[0].decision.as_ref().unwrap().text,
        "The buyer is refunded $2000.00: the inspection report failed."
    );
    assert_eq!(o.status, "Closed");
    assert_eq!(w.refunded(), [200_000]);
    // An inspection needs a week before the ship-by date.
    let mut state = load();
    let mut w = World::default();
    paid(
        &mut w,
        &mut state,
        &[("incoterm", "DDP"), ("ship_days", "8")],
    );
    let (status, refusal) = w.step(&mut state, "omar", 4 * DAY, "30001", "inspect", &[]);
    assert_eq!(status, 400);
    assert!(
        refusal.contains("at least 7 days before the ship-by date"),
        "{refusal}"
    );
    let (_, page) = get(&mut state, "omar", 4 * DAY, "/order/30001");
    assert!(has(&page, "insp-late") && !has(&page, "inspect"));
    let (_, page) = get(&mut state, "omar", 4 * DAY, "/inspection");
    assert_eq!(text(&page, "insp-30001-s"), "Too close to the ship-by date");
    assert_eq!(
        text(&page, "kind-monitoring"),
        "Production monitoring · $48.00 · report 2 days after payment"
    );

    // A refund for goods sent back waits for the return's tracking number.
    let mut state = load();
    let mut w = World::default();
    shipped(&mut w, &mut state, &[("incoterm", "DDP")]);
    w.run(&mut state, 9 * DAY);
    dispute(
        &mut w,
        &mut state,
        9 * DAY,
        &[("kind", "Wrong or missing items"), ("return_goods", "yes")],
    );
    let (_, page) = w.step(&mut state, "lin", 10 * DAY, "30001", "refund", &[]);
    assert_eq!(text(&page, "status"), "In dispute");
    assert_eq!(
        text(&page, "case-status"),
        "Awaiting return · the buyer sends the goods back by Oct 12, 2026 and is then refunded $2000.00"
    );
    assert!(!has(&page, "refund"));
    assert!(w.refunded().is_empty());
    assert_eq!(
        w.step(&mut state, "lin", 10 * DAY, "30001", "refund", &[])
            .0,
        400
    );
    assert_eq!(
        w.step(&mut state, "omar", 11 * DAY, "30001", "return", &[])
            .0,
        400
    );
    assert_eq!(
        w.step(
            &mut state,
            "lin",
            11 * DAY,
            "30001",
            "return",
            &[("tracking", "R1")]
        )
        .0,
        400
    );
    let (_, list) = get(&mut state, "omar", 11 * DAY, "/refund/list.htm");
    assert!(text(&list, "rf-30001").starts_with("Order 30001 · Awaiting return"));
    let (status, page) = w.step(
        &mut state,
        "omar",
        12 * DAY,
        "30001",
        "return",
        &[("tracking", "RT-9911")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&page, "status"), "Closed");
    assert_eq!(w.refunded(), [200_000]);
    assert_eq!(
        shop(&state).orders["30001"].trade.cases[0].return_tracking,
        "RT-9911"
    );
    // And when the goods are not sent back in 15 days the case closes with no refund.
    let mut state = load();
    let mut w = World::default();
    shipped(&mut w, &mut state, &[("incoterm", "DDP")]);
    w.run(&mut state, 9 * DAY);
    dispute(&mut w, &mut state, 9 * DAY, &[("return_goods", "yes")]);
    w.step(&mut state, "lin", 10 * DAY, "30001", "refund", &[]);
    assert_eq!(
        w.waits_for("trade:return:30001:2160000000000"),
        Some(25 * DAY)
    );
    w.run(&mut state, 25 * DAY);
    let s = shop(&state);
    let o = &s.orders["30001"];
    assert_eq!(
        o.trade.cases[0].outcome,
        "Closed: the goods were not sent back"
    );
    assert_eq!(
        o.status, "Completed",
        "back where it stood, and confirmed by the site that day"
    );
    assert!(w.refunded().is_empty());
}

/// What a world writes shows: a shipment moved by a patch, a tracking line, a ruling in
/// place, a freight order mid-journey. And the reviews' windows.
#[test]
fn pages_draw_what_a_world_patched_and_reviews_have_their_window() {
    let mut state = load();
    let item = json!([{"product": "linear-actuator", "title": "Linear Actuator", "qty": 10, "price_cents": 2580}]);
    cw_internet::merge(
        &mut state,
        &json!({
            "orders": {
                "40001": {"id": "40001", "buyer": "omar", "supplier": "corvane", "status": "To be received", "tick": DAY,
                    "paid": DAY, "paid_with": "wire", "total_cents": 25_800, "items": item, "tracking": "W-1",
                    "trade": {"incoterm": "FOB", "ship_method": "Sea freight", "ship_by": 5 * DAY, "deliver_by": 40 * DAY,
                        "auto_confirm": 64 * DAY,
                        "shipment": {"carrier": "Longreach Ocean Lines", "tracking": "W-1", "method": "Sea freight",
                            "shipped": 4 * DAY, "eta": 36 * DAY, "delivered": 30 * DAY,
                            "events": [{"tick": 4 * DAY, "place": "Ningbo", "what": "Loaded on MV Heron"},
                                       {"tick": 30 * DAY, "place": "Oakland", "what": "Delivered to the dock"}],
                            "customs": {"status": "Cleared", "entry": "CE-9", "duty_cents": 645, "tax_cents": 90,
                                        "payer": "buyer", "cleared": 29 * DAY}}}},
                "40002": {"id": "40002", "buyer": "omar", "supplier": "corvane", "status": "In dispute", "tick": 2 * DAY,
                    "paid": 2 * DAY, "paid_with": "wire", "total_cents": 25_800, "items": item,
                    "dispute": {"reason": "Short by two", "tick": 6 * DAY, "by": "omar", "kind": "Wrong or missing items",
                        "status": "Escalated", "escalated": 9 * DAY, "decide_at": 14 * DAY, "was": "To be received",
                        "decision": {"refund_cents": 5160, "text": "Two units are refunded.", "tick": 14 * DAY}}},
                "40003": {"id": "40003", "buyer": "omar", "supplier": "corvane", "status": "Completed", "tick": DAY,
                    "paid": DAY, "paid_with": "wire", "total_cents": 25_800, "items": item,
                    "trade": {"received": 3 * DAY, "payout": {"status": "Held", "amount_cents": 25_026, "fee_cents": 774, "tick": 3 * DAY}}},
                "40004": {"id": "40004", "buyer": "omar", "supplier": "corvane", "status": "Closed", "tick": DAY,
                    "paid": DAY, "refunded": 2 * DAY, "paid_with": "wire", "total_cents": 25_800, "items": item}
            },
            "freight": {"lg-7": {"id": "lg-7", "buyer": "omar", "service": "Sea freight", "forwarder": "Longreach Ocean Lines",
                "origin": "Ningbo", "destination": "Oakland", "product": "Castings", "weight_kg": 300, "quote_cents": 36_000,
                "status": "To be received", "tick": DAY, "paid": 2 * DAY, "stage": 3,
                "events": [{"tick": 9 * DAY, "by": "Longreach Ocean Lines", "what": "Transhipped at Busan"}]}}
        }),
    );
    let (_, page) = get(&mut state, "omar", 31 * DAY, "/order/40001");
    assert_eq!(
        text(&page, "trk-1"),
        "Oct 17, 2026, 09:00 · Oakland · Delivered to the dock"
    );
    assert_eq!(
        text(&page, "customs-amount"),
        "Duty $6.45 + taxes $0.90 = $7.35, paid by the buyer"
    );
    assert_eq!(text(&page, "step"), "Delivered: confirm receipt");
    assert!(has(&page, "receive") && has(&page, "postpone"));
    let (_, page) = get(&mut state, "lin", 15 * DAY, "/order/40002");
    assert_eq!(
        text(&page, "decision"),
        "The platform decided Oct 1, 2026: Two units are refunded."
    );
    assert!(
        !has(&page, "evidence"),
        "the evidence window closed on day 12"
    );
    let (_, page) = get(&mut state, "lin", 15 * DAY, "/order/40003");
    assert_eq!(
        text(&page, "payout"),
        "$250.26 held until you name a bank account on Sep 20, 2026 · service fee $7.74"
    );
    let (_, page) = get(&mut state, "omar", 15 * DAY, LOGISTICS);
    assert_eq!(
        text(&page, "lg-lg-7-ev-0"),
        "Sep 26, 2026, 09:00 · Transhipped at Busan"
    );
    let (_, page) = get(
        &mut state,
        "omar",
        15 * DAY,
        "/refund/list.htm?show=refunded",
    );
    assert_eq!(
        text(&page, "rf-40004"),
        "Order 40004 · Closed · refunded $258.00 on Sep 19, 2026"
    );
    let (status, one) = get(&mut state, "omar", 15 * DAY, "/api/orders/40001");
    assert_eq!(status, 200);
    let one: Value = serde_json::from_str(&one).unwrap();
    assert_eq!(
        (one["step"].as_str(), one["order"]["id"].as_str()),
        (Some("Delivered: confirm receipt"), Some("40001"))
    );
    assert_eq!(get(&mut state, "eve", 15 * DAY, "/api/orders/40001").0, 404);

    // A completed order is reviewed within 90 days; a closed one never.
    let mut w = World::default();
    let (_, page) = get(&mut state, "omar", 90 * DAY, "/order/40003");
    assert_eq!(attr(&page, "review-shipping", "value"), "5");
    let (_, late) = get(&mut state, "omar", 94 * DAY, "/order/40003");
    assert_eq!(
        text(&late, "review-closed"),
        "The 90 days to review this order have passed."
    );
    let (_, pending) = get(&mut state, "omar", 94 * DAY, "/review/reviewList.htm");
    assert_eq!(text(&pending, "rv-pending"), "Pending reviews (0)");
    let (status, refusal) = w.step(
        &mut state,
        "omar",
        94 * DAY,
        "40003",
        "review",
        &[("stars", "5"), ("title", "Late")],
    );
    assert_eq!(status, 400);
    assert!(refusal.contains("within 90 days"), "{refusal}");
    assert_eq!(
        w.step(
            &mut state,
            "omar",
            5 * DAY,
            "40004",
            "review",
            &[("stars", "5"), ("title", "x")]
        )
        .0,
        400
    );
    assert_eq!(
        w.step(
            &mut state,
            "lin",
            5 * DAY,
            "40003",
            "review",
            &[("stars", "5"), ("title", "x")]
        )
        .0,
        400
    );
    let (status, rv) = w.api(
        &mut state,
        "omar",
        5 * DAY,
        "/api/orders/40003/review",
        json!({"stars": 4, "title": "Fine"}),
    );
    assert_eq!(status, 200);
    assert_eq!(
        (rv["stars"].as_u64(), rv.get("service_stars")),
        (Some(4), None),
        "the other two were not rated"
    );
    assert_eq!(
        w.step(
            &mut state,
            "omar",
            5 * DAY,
            "40003",
            "review",
            &[("stars", "5"), ("title", "x")]
        )
        .0,
        400
    );
    // The world's ruling on the escalated case is carried out when its timer fires.
    let fx = ShopService
        .on_effect(
            &mut state,
            &ctx("service:alibaba", 14 * DAY),
            &format!("trade:decide:40002:{}", 14 * DAY),
            &ServiceEffectResult::Timer { data: Value::Null },
        )
        .unwrap();
    assert!(
        fx.is_empty(),
        "the order was seeded with no payment: nothing to send back"
    );
    let s = shop(&state);
    assert_eq!(s.orders["40002"].status, "To be received");
    assert_eq!(
        s.orders["40002"].trade.cases[0].outcome,
        "Decided by the platform"
    );
}
