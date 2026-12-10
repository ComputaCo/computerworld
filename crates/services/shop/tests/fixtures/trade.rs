//! alibaba.com with orders at every step of their life after payment, for the audits
//! that read pages: a draft, production, an inspection at each state, a shipment in
//! transit, at customs with duties due and held, delivered late, a dispute at each state,
//! a payout taken back, a review, and freight orders of both kinds. `buyer` buys from
//! Corvane, which `seller` runs. `now` is the tick the pages are read at.
use serde_json::{json, Value};

pub const DAY: u64 = 86_400_000_000;
pub const HOUR: u64 = 3_600_000_000;
pub const LOGISTICS: &str = "/buyer/luyou/blg/buyer_market_list.htm";

/// What to merge into the site's state.
pub fn overlay(buyer: &str, seller: &str, now: u64) -> Value {
    assert!(
        now >= 100 * DAY,
        "the fixture's history needs room behind it"
    );
    let item = json!([{"product": "linear-actuator", "title": "Linear Actuator 12V, 300mm Stroke, 1500N",
                       "qty": 100, "price_cents": 2000}]);
    // PNG's first bytes in base64, as a file a page links.
    let file = json!({"name": "castings-line-two.png", "mime": "image/png", "size": 8,
                      "print": "00000000000000aa", "data": "iVBORw0KGgo="});
    let order = |id: &str, status: &str, paid: u64, trade: Value, more: Value| -> Value {
        let mut o = json!({"id": id, "buyer": buyer, "supplier": "corvane", "status": status,
            "tick": now - 60 * DAY, "total_cents": 200_000, "items": item, "confirmation": "TA-FIXTURE",
            "trade": trade,
            "events": [{"tick": now - 60 * DAY, "by": seller, "what": "Order drafted by the supplier"}]});
        if paid > 0 {
            o["paid"] = json!(paid);
            o["paid_with"] = json!("wire");
        }
        cw_internet::merge(&mut o, &more);
        o
    };
    let shipment = |method: &str, shipped: u64, more: Value| -> Value {
        let mut sh = json!({"carrier": "Kestrel Express", "tracking": "KX-2291-0045", "method": method,
            "shipped": shipped, "eta": shipped + 5 * DAY, "stage": 4,
            "events": [
                {"tick": shipped, "place": "Jiangsu, CN", "what": "Picked up by Kestrel Express"},
                {"tick": shipped + DAY, "place": "Jiangsu, CN", "what": "Departed the origin country"},
                {"tick": shipped + 3 * DAY, "place": "98101, US", "what": "Arrived in the destination country"}],
            "customs": {"status": "Clearance in progress", "entry": "CE-1", "payer": "buyer"}});
        cw_internet::merge(&mut sh, &more);
        sh
    };
    let terms = |incoterm: &str, more: Value| -> Value {
        let mut t = json!({"drafted_by": seller, "drafted": now - 60 * DAY, "confirmed": now - 59 * DAY,
            "incoterm": incoterm, "ship_method": "Express", "ship_days": 15, "deposit_percent": 100,
            "balance_due": "before-shipment", "requirements": "IP65 seals, 300 mm stroke, grey anodised",
            "destination": "Seattle, US"});
        cw_internet::merge(&mut t, &more);
        t
    };
    let evidence = json!([
        {"by": buyer, "side": "buyer", "tick": now - 5 * DAY, "note": "Photos of the scratched housings", "file": file},
        {"by": seller, "side": "supplier", "tick": now - 4 * DAY, "note": "Packed and photographed unscratched"}]);
    let dispute = |status: &str, more: Value| -> Value {
        let mut d = json!({"reason": "Forty units arrived scratched", "tick": now - 6 * DAY, "by": buyer,
            "kind": "Product quality", "requested_cents": 80_000, "status": status, "evidence": evidence,
            "respond_by": now + DAY, "was": "To be received"});
        cw_internet::merge(&mut d, &more);
        d
    };
    let mut orders = serde_json::Map::new();
    let mut put = |o: Value| {
        orders.insert(o["id"].as_str().unwrap().to_owned(), o);
    };
    put(order(
        "31001",
        "To be confirmed",
        0,
        terms(
            "CIF",
            json!({"confirmed": 0, "deposit_percent": 30, "shipping_cents": 15_000,
                            "change_request": "Can the lot ship by air instead?"}),
        ),
        json!({}),
    ));
    put(order(
        "31002",
        "Unpaid",
        0,
        terms("CIF", json!({"deposit_percent": 30})),
        json!({}),
    ));
    put(order(
        "31003",
        "To be shipped",
        now - HOUR,
        terms("CIF", json!({"ship_by": now + 15 * DAY})),
        json!({}),
    ));
    put(order(
        "31004",
        "To be shipped",
        now - 9 * DAY,
        terms(
            "CIF",
            json!({"deposit_percent": 30, "ship_by": now + 6 * DAY, "ready": now - DAY,
            "production": [
                {"tick": now - 6 * DAY, "by": seller, "stage": "In production", "note": "Castings done", "attachment": file},
                {"tick": now - DAY, "by": seller, "stage": "Ready to ship", "note": "Packed in four cartons"}],
            "inspection": {"kind": "Inspection: Standard", "fee_cents": 11_800, "status": "Requested",
                           "requested": now - 2 * DAY}}),
        ),
        json!({}),
    ));
    put(order(
        "31005",
        "To be shipped",
        now - 20 * DAY,
        terms(
            "EXW",
            json!({"ship_method": "Sea freight", "ship_by": now - DAY,
            "inspection": {"kind": "Inspection: Advanced", "fee_cents": 17_800, "status": "Failed",
                "requested": now - 15 * DAY, "scheduled_for": now - 12 * DAY, "reported": now - 12 * DAY,
                "inspector": "Northgate Inspection Services",
                "report": "31 of 80 sampled units fail the 1500 N load test."}}),
        ),
        json!({}),
    ));
    put(order(
        "31006",
        "To be shipped",
        now - 3 * DAY,
        terms(
            "FOB",
            json!({"ship_method": "Sea freight", "ship_by": now + 12 * DAY}),
        ),
        json!({}),
    ));
    put(order(
        "31007",
        "To be received",
        now - 12 * DAY,
        terms(
            "CIF",
            json!({"ship_by": now - 2 * DAY, "deliver_by": now + 2 * DAY, "auto_confirm": now + 9 * DAY,
            "shipment": shipment("Express", now - 6 * DAY, json!({"customs": {"status": "Duties due",
                "duty_cents": 5000, "tax_cents": 700}}))}),
        ),
        json!({"tracking": "KX-2291-0045"}),
    ));
    put(order(
        "31008",
        "To be received",
        now - 12 * DAY,
        terms(
            "CIF",
            json!({"ship_by": now - 2 * DAY, "deliver_by": now + 2 * DAY, "auto_confirm": now + 9 * DAY,
            "shipment": shipment("Express", now - 6 * DAY, json!({"customs": {"status": "Held",
                "hold_reason": "A commercial invoice with the goods' declared value is missing"}}))}),
        ),
        json!({"tracking": "KX-2291-0045"}),
    ));
    put(order(
        "31009",
        "To be received",
        now - 30 * DAY,
        terms(
            "DDP",
            json!({"ship_by": now - 20 * DAY, "deliver_by": now - 10 * DAY, "auto_confirm": now + 3 * DAY,
            "shipment": shipment("Express", now - 22 * DAY, json!({"delivered": now - 2 * DAY, "stage": 7,
                "customs": {"status": "Cleared", "payer": "supplier", "duty_cents": 5000, "tax_cents": 700,
                            "cleared": now - 3 * DAY}}))}),
        ),
        json!({"tracking": "KX-2291-0045"}),
    ));
    put(order(
        "31010",
        "In dispute",
        now - 30 * DAY,
        terms("DDP", json!({})),
        json!({"tracking": "KX-1", "dispute": dispute("Negotiating", json!({"proposals": [
            {"id": "p1", "by": seller, "side": "supplier", "refund_cents": 30_000, "text": "Replacement housings and $300",
             "tick": now - 4 * DAY, "state": "Open"}]}))}),
    ));
    put(order(
        "31011",
        "In dispute",
        now - 30 * DAY,
        terms("DDP", json!({})),
        json!({"tracking": "KX-2", "dispute": dispute("Escalated", json!({"escalated": now - DAY,
            "decide_at": now + 4 * DAY}))}),
    ));
    put(order(
        "31012",
        "In dispute",
        now - 30 * DAY,
        terms("DDP", json!({})),
        json!({"tracking": "KX-3", "dispute": dispute("Awaiting return", json!({"return_goods": true,
            "refund_cents": 80_000, "return_by": now + 10 * DAY, "outcome": "Accepted by the supplier"}))}),
    ));
    let closed_case = dispute(
        "Resolved",
        json!({"outcome": "Settled by agreement", "refund_cents": 20_000,
        "closed": now - 3 * DAY, "was": "Completed"}),
    );
    put(order(
        "31013",
        "Completed",
        now - 40 * DAY,
        terms(
            "DDP",
            json!({"received": now - 10 * DAY, "cases": [closed_case],
            "payout": {"status": "Sent", "amount_cents": 194_000, "fee_cents": 6000, "tick": now - 10 * DAY,
                       "clawback_cents": 19_400, "recovered_cents": 5000},
            "claim": {"kind": "late-delivery", "days_late": 3, "amount_cents": 10_000, "tick": now - 8 * DAY,
                      "status": "Coupon issued", "coupon": "otd-31013"}}),
        ),
        json!({"tracking": "KX-4"}),
    ));
    put(order(
        "31014",
        "Completed",
        now - 50 * DAY,
        terms("DDP", json!({"received": now - 30 * DAY})),
        json!({"tracking": "KX-5", "reviewed": true}),
    ));
    put(order(
        "31015",
        "Closed",
        now - 50 * DAY,
        terms(
            "DDP",
            json!({"ship_by": now - 34 * DAY, "claim": {"kind": "late-shipment", "days_late": 2,
            "amount_cents": 200_000, "tick": now - 32 * DAY, "status": "Refunded"}}),
        ),
        json!({"refunded": now - 32 * DAY}),
    ));
    put(order(
        "31016",
        "To be received",
        now - 30 * DAY,
        terms(
            "DDP",
            json!({"deposit_percent": 50, "balance_due": "after-delivery", "balance_days": 7,
            "received": now - DAY, "auto_confirm": now - DAY,
            "shipment": shipment("Express", now - 20 * DAY, json!({"delivered": now - 14 * DAY, "stage": 7,
                "customs": {"status": "Cleared", "payer": "supplier", "cleared": now - 15 * DAY}}))}),
        ),
        json!({"tracking": "KX-6"}),
    ));
    put(order(
        "31017",
        "To be shipped",
        now - 4 * DAY,
        terms(
            "CIF",
            json!({"ship_by": now + 11 * DAY,
            "inspection": {"kind": "Production monitoring", "fee_cents": 4800, "status": "Scheduled",
                "requested": now - 3 * DAY, "scheduled_for": now + DAY, "inspector": "Northgate Inspection Services",
                "payment": "pay-90"}}),
        ),
        json!({}),
    ));
    // The money behind each paid order, so a refund has something to send back.
    let mut payments = serde_json::Map::new();
    for (n, (id, o)) in orders.iter().enumerate() {
        let paid = o["paid"].as_u64().unwrap_or(0);
        if paid == 0 {
            continue;
        }
        let part = o["trade"]["deposit_percent"].as_u64().unwrap_or(100);
        let pay = format!("pay-{}", n + 1);
        payments.insert(pay.clone(), json!({"id": pay, "order": id, "purpose": if part < 100 { "initial" } else { "full" },
            "payer": buyer, "amount_cents": 200_000 * part / 100, "method": "wire", "status": "paid",
            "created": paid, "paid": paid, "code": pay.to_ascii_uppercase(), "reference": format!("IMAD-{n}"),
            "sender_name": "Example Robotics", "sender_routing": "121000358", "sender_account": "4417001"}));
    }
    let freight = |id: &str, status: &str, more: Value| -> Value {
        let mut f = json!({"id": id, "buyer": buyer, "service": "Sea freight", "forwarder": "Longreach Ocean Lines",
            "origin": "Ningbo, CN", "destination": "Seattle, US", "product": "Planetary gearboxes", "weight_kg": 400,
            "quote_cents": 48_000, "status": status, "tick": now - 9 * DAY,
            "events": [{"tick": now - 9 * DAY, "by": buyer, "what": "Quote requested"},
                       {"tick": now - 9 * DAY + HOUR, "by": "Longreach Ocean Lines", "what": "Quoted $480.00"}]});
        cw_internet::merge(&mut f, &more);
        f
    };
    json!({
        "suppliers": {"corvane": {"members": [seller],
            "payout": {"routing": "026009593", "number": "880011223", "name": "Corvane Motion"}}},
        "accounts": {buyer: {"name": "Alice Example", "company": "Example Robotics and Automation",
                             "country": "US", "postcode": "98101"}},
        "rails": {"host": "alibaba.com", "merchant": "ALIBABA.COM",
            "bank": {"host": "northwind.bank", "account": "acct-ali", "routing": "021000021",
                     "number": "7700112233", "holder": "Alibaba client funds", "bank": "Northwind Bank"},
            "cardnet": {"host": "cardnet.test", "node": "cardnet"}, "supplier_fee_bps": 300, "next": 100},
        "orders": Value::Object(orders),
        "payments": Value::Object(payments),
        "coupons": {"otd-31013": {"id": "otd-31013", "title": "On-time delivery compensation, order 31013",
                                  "off_cents": 10_000, "expires": now + 80 * DAY, "collected": [buyer]}},
        "products": {"linear-actuator": {"reviews": [{"id": "rv1", "author": buyer, "stars": 4,
            "title": "Arrived as described", "body": "Two seals were loose, the rest is what the listing says.",
            "tick": now - 20 * DAY, "order": "31014", "service_stars": 5, "shipping_stars": 3,
            "reply": "Thank you. Replacement seals are on their way."}]}},
        "freight": {
            "lg-11": freight("lg-11", "To be shipped", json!({"order": "31005", "paid": now - 2 * DAY})),
            "lg-12": freight("lg-12", "Unpaid", json!({})),
            "lg-13": freight("lg-13", "To be received", json!({"paid": now - 8 * DAY, "stage": 3, "events": [
                {"tick": now - 7 * DAY, "by": "Longreach Ocean Lines", "what": "Collected at origin"},
                {"tick": now - 5 * DAY, "by": "Longreach Ocean Lines", "what": "Departed the origin country"}]})),
            "lg-14": freight("lg-14", "Waiting for forwarder's quote", json!({"quote_cents": 0, "service": "Express",
                "forwarder": "Kestrel Express"})),
            "lg-15": freight("lg-15", "Completed", json!({"paid": now - 8 * DAY, "delivered": now - 2 * DAY}))
        },
        "next_order": 31018
    })
}

/// The pages of this part: the buyer's, and the store's.
pub fn pages() -> (Vec<String>, Vec<String>) {
    let orders = || (31001..=31017).map(|n| format!("/order/{n}"));
    let mut buyer: Vec<String> = [
        "/order/list.htm",
        "/refund/list.htm",
        "/refund/list.htm?show=refunded",
        "/review/reviewList.htm",
        "/review/reviewList.htm?show=reviewed",
        "/inspection",
    ]
    .map(str::to_owned)
    .to_vec();
    buyer.extend([
        LOGISTICS.to_owned(),
        format!("{LOGISTICS}?status=to-receive"),
        format!("{LOGISTICS}?order=31006"),
        format!("{LOGISTICS}?order=31006&weight=300"),
        format!("{LOGISTICS}?order=31005&weight=300"),
        format!("{LOGISTICS}?origin=Shenzhen&destination=Oakland&product=Fixtures&weight=20"),
    ]);
    buyer.extend(orders());
    let mut store: Vec<String> = [
        "/order/list.htm?role=seller",
        "/refund/list.htm",
        "/refund/list.htm?show=refunded",
    ]
    .map(str::to_owned)
    .to_vec();
    store.extend(orders());
    (buyer, store)
}
