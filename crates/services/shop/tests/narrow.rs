//! A phone is a supported viewport in this world, so every page of every skin has to be
//! readable on one. Each page is laid out at the two widths a phone actually has and the
//! laid-out content may not be wider than the screen: a page that overflows sideways is
//! clipped on both edges, and the text in the middle column loses its first words on every
//! line.
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext};
use cw_service_common::testkit::{self, widest_box, PHONE_WIDTHS};
use cw_service_shop::ShopService;
use serde_json::Value;

#[path = "fixtures/trade.rs"]
mod trade;

const SITES: [&str; 8] = [
    "amazon",
    "ebay",
    "etsy",
    "airbnb",
    "booking",
    "uber",
    "doordash",
    "ticketmaster",
];

fn ctx() -> ServiceContext {
    testkit::ctx("alice", "shop")
}

#[test]
fn every_page_of_every_skin_fits_a_phone() {
    for site in SITES {
        let path = cw_service_common::reference::reference_site_path(site);
        let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let domain = file["domains"][0].as_str().unwrap().to_owned();
        let mut state = ShopService
            .initialize(file["initial_state"].clone(), &ctx())
            .unwrap();
        let seed = state.clone();
        let tickets = seed["mode"] == "tickets";
        let mut paths = vec![
            "/".to_owned(),
            "/s".to_owned(),
            "/s?k=a".to_owned(),
            "/cart".to_owned(),
            if tickets {
                "/my-tickets".to_owned()
            } else {
                "/orders".to_owned()
            },
            "/favorites".to_owned(),
        ];
        for (id, _) in seed["products"].as_object().into_iter().flatten() {
            paths.push(if tickets {
                format!("/event/{id}")
            } else {
                format!("/dp/{id}")
            });
        }
        for (id, order) in seed["orders"].as_object().into_iter().flatten() {
            if order["buyer"] == "alice" {
                paths.push(format!("/orders/{id}"));
            }
        }
        for path in &paths {
            let url = format!("http://{domain}{path}");
            let reply = ShopService
                .handle(&mut state, &ctx(), &HttpRequest::get(&url))
                .unwrap();
            assert_eq!(reply.status, 200, "{url}");
            let body = String::from_utf8(reply.body).unwrap();
            for width in PHONE_WIDTHS {
                let (right, which) = widest_box(&body, width);
                assert!(
                    right <= f64::from(width) + 0.5,
                    "{site} {path} at {width}px wide: {which} reaches {right}px, past the edge of \
                     the screen — the page is clipped on a phone"
                );
            }
        }
    }
}

/// alibaba.com, as a buyer with a conversation, orders at every step, a request, coupons,
/// freight and an AI Mode answer, and as the store.
#[test]
fn every_wholesale_page_fits_a_phone() {
    let path = cw_service_common::reference::reference_site_path("alibaba");
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let mut seed = file["initial_state"].clone();
    let item = serde_json::json!([{"product": "linear-actuator",
        "title": "Linear Actuator 12V, 300mm Stroke, 1500N", "qty": 5, "price_cents": 2580}]);
    let events = serde_json::json!([
        {"tick": 10, "by": "alice", "what": "Order placed"},
        {"tick": 11, "by": "alice", "what": "Paid $129.00 on 30-day payment terms, due Oct 17, 2026"},
        {"tick": 12, "by": "alice", "what": "Product inspection requested before shipment"}]);
    cw_internet::merge(
        &mut seed,
        &serde_json::json!({
            "suppliers": {"corvane": {"members": ["carol"]}},
            "accounts": {"alice": {"name": "Alice Example", "company": "Example Robotics and Automation",
                                   "postcode": "98101", "terms_limit_cents": 900000, "terms_days": 30,
                                   "payment_method": "Example Bank business card ending 4417"}},
            "favorites": {"alice": ["tft-lcd-35"]},
            "followed": {"alice": ["quillmark"]},
            "viewed": {"alice": ["servo-motor-400w", "mailer-box"]},
            "carts": {"alice": {"tft-lcd-35": 2}},
            "coupons": {"ship20": {"collected": ["alice"]}},
            "ai": {"alice": [{"q": "50 linear actuators for a tilt table, shipped from stock", "tick": 5, "state": "done",
                "answer": "Corvane's linear actuator is in stock at 50 pieces: compare the stroke and the force with your table before you order.",
                "listings": ["linear-actuator"], "suppliers": ["corvane"],
                "steps": [{"tool": "search_listings", "query": "linear actuator", "found": 1}, {"tool": "web_search", "query": "linear actuator sizing", "found": 1}],
                "web": [{"title": "Actuator basics and how to size one", "url": "http://wikipedia.org/wiki/Actuator",
                         "snippet": "What an actuator is, the kinds there are and how the force and the stroke are chosen."}]}]},
            "freight": {"lg-1": {"id": "lg-1", "buyer": "alice", "service": "Sea freight", "forwarder": "Longreach Ocean Lines",
                "origin": "Ningbo", "destination": "Seattle", "product": "Planetary gearboxes", "weight_kg": 400,
                "quote_cents": 48000, "status": "Unpaid", "tick": 4}},
            "products": {"linear-actuator": {
                "reviews": [{"id": "rv1", "author": "alice", "stars": 4, "title": "Arrived as described",
                             "body": "Two seals were loose, the rest was exactly what the listing says.", "tick": 9,
                             "order": "30003", "reply": "Thank you. Replacement seals are on their way."}],
                "history": [{"tick": 2, "by": "carol", "what": "Changed price $25.80 to $24.80, minimum order 5 to 10, stock 2100 to 1900"}]}},
            "conversations": {"c1": {"id": "c1", "buyer": "alice", "supplier": "corvane", "messages": {
                "m0001": {"id": "m0001", "from": "alice", "side": "buyer", "tick": 3,
                          "text": "Do you stock the 60mm frame with the seventeen-bit encoder and the brake option?"},
                "m0002": {"id": "m0002", "side": "supplier", "text": "Wir haben 600 Stück.", "translation": "We have 600 pieces.", "tick": 4}
            }}},
            "inquiries": {"rfq-1": {"id": "rfq-1", "buyer": "alice", "supplier": "corvane", "product": "planetary-gearbox",
                "title": "Planetary Gearbox 60mm, Ratio 10:1, Low Backlash", "qty": 40, "unit": "piece", "status": "Quoted", "tick": 6,
                "quotes": {"corvane": {"price_cents": 5600, "text": "FOB Shanghai, 20 days", "by": "carol", "tick": 7}}}},
            "orders": {
                "30001": {"id": "30001", "buyer": "alice", "supplier": "corvane", "status": "Unpaid", "tick": 9, "total_cents": 129000, "items": item},
                "30002": {"id": "30002", "buyer": "alice", "supplier": "corvane", "status": "To be shipped", "tick": 10,
                          "total_cents": 12900, "paid": 11, "paid_with": "terms", "due": 2592000000000u64, "items": item, "events": events},
                "30003": {"id": "30003", "buyer": "alice", "supplier": "corvane", "status": "Completed", "tick": 6,
                          "total_cents": 12900, "paid": 6, "paid_with": "card", "tracking": "ZX-0", "items": item},
                "30004": {"id": "30004", "buyer": "alice", "supplier": "corvane", "status": "In dispute", "tick": 12,
                          "total_cents": 12900, "paid": 12, "paid_with": "card", "tracking": "ZX-2", "items": item,
                          "dispute": {"reason": "Two of the five arrived with the mounting ears bent.", "tick": 13, "by": "alice"}}
            }
        }),
    );
    // The messenger's fuller parts: a file, cards, a reply, marks, a group, two documents.
    let line = serde_json::json!([{"title": "Linear Actuator 12V, 300mm Stroke, 1500N, with the long mounting bracket",
        "product": "linear-actuator", "sku": "Grey / IP65", "qty": 50, "unit": "piece", "price_cents": 2290}]);
    cw_internet::merge(
        &mut seed,
        &serde_json::json!({
            "accounts": {"dave": {"name": "Dave Example", "company": "Example Robotics and Automation"}},
            "suppliers": {"corvane": {"messenger": {"welcome": "Welcome to Corvane. Tell us the motor, the quantity and the port.",
                                                    "auto_reply": "Thank you. We answer within 6 hours on working days."}}},
            "rails": {"bank": {"host": "bank.example", "account": "acct-1", "routing": "021000021", "number": "000123456789",
                               "holder": "Alibaba.com Client Funds Settlement Account", "bank": "Harbor National Bank"}},
            "documents": {
                "QT-1": {"id": "QT-1", "kind": "quotation", "supplier": "corvane", "buyer": "alice", "by": "carol", "tick": 6,
                         "conversation": "c1", "lines": line, "shipping_cents": 8000, "incoterm": "FOB", "lead_days": 18,
                         "deposit_percent": 30, "valid_until": 864000000000u64,
                         "notes": "Cartons of 20, palletised, with the test report of every tenth unit in the carton."},
                "PI-1": {"id": "PI-1", "kind": "invoice", "supplier": "corvane", "buyer": "alice", "by": "carol", "tick": 7,
                         "conversation": "c1", "order": "30001", "lines": line, "deposit_percent": 30, "incoterm": "DDP"}
            },
            "conversations": {"c1": {"title": "Actuators for the tilt table, autumn order", "members": {"dave": "buyer"}, "messages": {
                "m0003": {"id": "m0003", "from": "carol", "side": "supplier", "tick": 5, "reply_to": "m0001",
                          "text": "The drawing of the bracket.", "feedback": {"alice": "helpful"},
                          "attachment": {"name": "bracket-drawing-revision-B-with-tolerances.txt", "mime": "text/plain",
                                         "size": 12, "data": "Rk9CIFNoYW5naGFp"}},
                "m0004": {"id": "m0004", "from": "carol", "side": "supplier", "tick": 6, "card": {"kind": "product", "id": "linear-actuator"}},
                "m0005": {"id": "m0005", "from": "carol", "side": "supplier", "tick": 6, "card": {"kind": "quotation", "id": "QT-1"}},
                "m0006": {"id": "m0006", "from": "carol", "side": "supplier", "tick": 7, "card": {"kind": "invoice", "id": "PI-1"}},
                "m0007": {"id": "m0007", "from": "alice", "side": "buyer", "tick": 8, "card": {"kind": "order", "id": "30001"}},
                "m0008": {"id": "m0008", "from": "alice", "side": "buyer", "tick": 9, "card": {"kind": "rfq", "id": "rfq-1"}},
                "m0009": {"id": "m0009", "side": "supplier", "tick": 9, "auto": true,
                          "text": "Thank you. We answer within 6 hours on working days."}
            }}}
        }),
    );
    // Sourcing: a request for quotation compared across three stores and one to bid on, a
    // listing with variants and a sample, a dropshipper's store, and a draft to revise.
    cw_internet::merge(
        &mut seed,
        &serde_json::json!({
            "accounts": {"alice": {"store_orders": "1–30", "store_listing": "Through an app",
                "store_name": "Example Robotics and Automation Parts Outlet",
                "store_platform": "Marketplace storefront", "store_multiplier": 250,
                "store_products": {"linear-actuator": {"retail_cents": 6900, "tick": 5}}}},
            "imports": {"alice": ["linear-actuator", "led-strip-5m"]},
            "products": {"servo-motor-400w": {"sample_cents": 9000, "sample_max": 2, "skus": [
                {"id": "plain", "name": "Without brake, 17-bit absolute encoder", "stock": 300},
                {"id": "brake", "name": "With holding brake, 17-bit absolute encoder", "extra_cents": 1500, "stock": 40}]}},
            "inquiries": {
                "rfq-2": {"id": "rfq-2", "buyer": "alice", "title": "Brushless hub motors, 250W, with hall sensors and a 2 m lead",
                    "category": "machinery", "qty": 200, "unit": "piece", "status": "Quoted", "tick": 8, "target_cents": 4000,
                    "destination": "Seattle, Washington, United States", "incoterm": "FOB", "expires": 2592000000000u64,
                    "text": "For a tote rover. IP54 or better, with the connector we name in the drawing.",
                    "attachments": [{"name": "hub-motor-drawing-rev-c.pdf", "mime": "application/pdf", "size": 4, "print": "0", "data": "aHViIQ=="}],
                    "quotes": {
                        "corvane": {"price_cents": 3850, "text": "IP55, hall sensors, connector as drawn; tooling charge waived over 500 pieces",
                                    "by": "carol", "tick": 9, "moq": 100, "lead_days": 20, "incoterm": "CIF", "shipping_cents": 30000,
                                    "deposit_percent": 30, "valid_until": 2592000000000u64, "sample_cents": 4500},
                        "brightquay": {"price_cents": 3900, "by": "someone", "tick": 9, "lead_days": 12},
                        "quillmark": {"price_cents": 4100, "by": "someone", "tick": 9, "lead_days": 30, "valid_until": 5}}},
                "rfq-3": {"id": "rfq-3", "buyer": "bob", "title": "Timing pulleys, 20 teeth, 6 mm bore, anodised", "qty": 500,
                    "unit": "piece", "status": "Open", "tick": 10, "incoterm": "CIF", "destination": "Leeds, United Kingdom",
                    "expires": 2592000000000u64}},
            "orders": {
                "30005": {"id": "30005", "buyer": "alice", "supplier": "corvane", "status": "Completed", "tick": 6,
                          "kind": "dropship", "ship_to": "Dana Whitlow, 18 Alder Row, Tacoma, Washington 98402",
                          "total_cents": 12900, "paid": 6, "paid_with": "card", "trade": {"shipping_cents": 450}, "items": item},
                "30006": {"id": "30006", "buyer": "bob", "supplier": "corvane", "status": "To be confirmed", "tick": 9,
                          "total_cents": 12900, "items": item,
                          "trade": {"drafted_by": "carol", "drafted": 9, "incoterm": "CIF", "ship_method": "Sea freight",
                                    "ship_days": 18, "shipping_cents": 12000, "deposit_percent": 30,
                                    "change_request": "Air freight, please, and the balance after delivery."}}}
        }),
    );
    // The store's back office: a listing with variants, a showcase and groups, a notice
    // that can be appealed, payouts, a watched store and a feed with long lines.
    cw_internet::merge(
        &mut seed,
        &serde_json::json!({
            "suppliers": {"corvane": {
                "balance_cents": 133_965, "watching": ["hartbeam"],
                "payout": {"routing": "026009593", "number": "7711223344", "name": "Corvane Motion Technology"},
                "withdrawals": [{"amount_cents": 5000, "tick": 4, "by": "carol", "status": "Sent", "reference": "091000019000077"}],
                "page": {"banner": "Motion parts for mobile robots and conveyors, shipped in 10 days",
                         "intro": "We wind, machine and test every servo motor, gearbox and actuator in our own plant in Suzhou.",
                         "showcase": ["planetary-gearbox", "servo-motor-400w"],
                         "groups": {"Rotary drives and gearboxes": ["servo-motor-400w", "planetary-gearbox"]}}}},
            "products": {"linear-actuator": {
                "keywords": ["linear actuator", "12V actuator", "tilt table actuator"],
                "sample_cents": 3000, "sample_max": 2,
                "skus": [{"id": "v1", "name": "300 mm stroke, 1500 N", "extra_cents": 0, "stock": 1500},
                         {"id": "v2", "name": "500 mm stroke, 1500 N, with limit switches", "extra_cents": 450, "stock": 600}]}},
            "stats": {"linear-actuator": {"2026-09-17": {"impressions": 120_400, "views": 14_200, "inquiries": 210,
                                                         "orders": 110, "units": 5200, "revenue_cents": 129_000_000}}},
            "security": {"notices": {"n1": {"id": "n1", "actor": "carol", "kind": "warning", "tick": 5, "points": 6,
                "reason": "A listing used another maker's brand name in its title and its first three keywords."}}},
            "monitor": {"next": 2, "events": [
                {"n": 1, "tick": 3, "supplier": "corvane", "product": "linear-actuator", "kind": "price",
                 "title": "Linear Actuator 12V, 300mm Stroke, 1500N", "from": "$19.80-25.80", "to": "$18.80-24.80"},
                {"n": 2, "tick": 4, "supplier": "hartbeam", "product": "gone-loader", "kind": "removed",
                 "title": "Skid Steer Loader with a Long Name for a Narrow Screen",
                 "from": "$9000.00-12500.00, minimum order 1, stock 4", "to": ""}]}
        }),
    );
    // Orders at every step after payment, with everything their pages can show.
    const NOW: u64 = 120 * trade::DAY;
    cw_internet::merge(&mut seed, &trade::overlay("alice", "carol", NOW));
    let (trade_buyer, trade_store) = trade::pages();
    // A card payment its cardholder disputed, with a long reason and long evidence.
    cw_internet::merge(
        &mut seed,
        &serde_json::json!({
            "payments": {"pay-91": {"id": "pay-91", "freight": "lg-1", "purpose": "freight", "payer": "alice", "amount_cents": 12900,
                                     "method": "klarna", "status": "awaiting", "created": 12, "code": "PAY-91"},
                          "pay-92": {"id": "pay-92", "freight": "lg-1", "purpose": "freight", "payer": "alice", "amount_cents": 12900,
                                     "fee_cents": 1500, "method": "trustly", "status": "awaiting", "created": 12, "code": "PAY-92",
                                     "euro_cents": 13248, "euro_received_cents": 5000},
                          "pay-93": {"id": "pay-93", "order": "30003", "purpose": "full", "payer": "alice", "amount_cents": 12900,
                                     "fee_cents": 386, "method": "ach", "status": "returned", "created": 10, "paid": 11, "code": "PAY-93",
                                     "last4": "2210", "reference": "321080400000093",
                                     "decline": "The bank returned the debit: R10 Customer advises originator is not known or not authorized"},
                          "pay-90": {"id": "pay-90", "order": "30003", "purpose": "full", "payer": "alice", "amount_cents": 12900,
                                     "fee_cents": 386, "method": "card", "status": "paid", "created": 11, "paid": 11, "code": "PAY-90",
                                     "received_cents": 13286, "reference": "nw0000000090", "last4": "1124", "auth_code": "A1B2C3",
                                     "chargeback": "under_review"}},
            "chargebacks": {"cbk-9": {"id": "cbk-9", "payment": "pay-90", "order": "30003", "buyer": "alice", "supplier": "corvane",
                                      "reason_code": "13.1", "amount_cents": 13286, "opened": 12, "evidence_due": 864000000000u64,
                                      "status": "under_review", "submitted": 13, "by": "carol",
                                      "evidence": {"shipping_tracking": "Kestrel Express KX-20260917-0001, handed over at the Suzhou depot",
                                                   "delivery_confirmation": "Signed for at the receiving dock by the warehouse lead"}}}
        }),
    );
    let mut state = ShopService.initialize(seed, &ctx()).unwrap();
    let buyer = [
        "/chargebacks",
        "/chargeback/cbk-9",
        "/payment/pay-90",
        "/payment/pay-91",
        "/payment/pay-92",
        "/payment/pay-93",
        "/payment/checkout?order=30001",
        "/message/messenger.htm?c=c1&reply=m0003",
        "/message/messenger.htm?c=c1&show=product",
        "/message/messenger.htm?c=c1&show=order",
        "/message/messenger.htm?c=c1&show=group",
        "/message/messenger.htm?c=c1&show=rate",
        "/doc/QT-1",
        "/doc/PI-1",
        "/seller/messenger-settings",
        "/",
        "/factory/index.html",
        "/factory/index.html?c=machinery&cap=rnd",
        "/factory/index.html?q=hartbeam&pg=hartbeam%3A2",
        "/factory/index.html?cats=all",
        "/region",
        "/trade/search",
        "/trade/search?SearchText=led",
        "/product-detail/servo-motor-400w.html",
        "/product-detail/linear-actuator.html",
        "/supplier/corvane",
        "/ai",
        "/image-search",
        "/info/integration-guide",
        "/cart",
        "/message/messenger.htm",
        "/message/messenger.htm?c=c1&t=m0002",
        "/message/messenger.htm?supplier=quillmark",
        "/message/messenger.htm?show=actions&group=company",
        "/order/list.htm",
        "/order/30001",
        "/order/30002",
        "/order/30003",
        "/order/30004",
        "/refund/list.htm",
        "/rfq/post.htm",
        "/rfq/list.htm",
        "/rfq/rfq-1",
        "/rfq/rfq-2",
        "/rfq/rfq-2?sort=rating",
        "/order/30003/again",
        "/order/30005/again",
        "/buyer/dropshipping/order?product=linear-actuator",
        "/favorites",
        "/account",
        "/account/settings",
        "/tax",
        "/review/reviewList.htm",
        "/coupon/buyer_coupon_list.htm",
        "/coupon/buyer_coupon_list.htm?show=credit",
        "/buyer/wallet/transactionLocalization.html",
        "/payment/terms",
        "/buyer/luyou/blg/buyer_market_list.htm",
        "/buyer/dropshipping/products",
        "/luyou/oa/supplement.htm",
        "/inspection",
        "/seller/start",
    ];
    let store = [
        "/message/messenger.htm?c=c1&show=quote",
        "/message/messenger.htm?c=c1&show=invoice",
        "/message/messenger.htm?c=c1&show=draft",
        "/message/messenger.htm?c=c1&show=group",
        "/doc/QT-1",
        "/doc/PI-1",
        "/seller/messenger-settings",
        "/seller",
        "/seller/products",
        "/seller/products/new",
        "/seller/products/linear-actuator",
        "/seller/inquiries",
        "/seller/analytics",
        "/seller/analytics?days=7&product=linear-actuator",
        "/seller/quotations",
        "/seller/rfq",
        "/seller/store",
        "/seller/membership",
        "/seller/notices",
        "/seller/funds",
        "/seller/monitor",
        "/seller/monitor?product=linear-actuator",
        "/seller/monitor?product=gone-loader",
        "/supplier/hartbeam",
        "/seller/reviews",
        "/seller/history",
        "/order/list.htm?role=seller",
        "/order/30002",
        "/order/30004",
        "/message/messenger.htm?c=c1",
        "/rfq/rfq-1",
        "/rfq/rfq-2",
        "/rfq/rfq-3",
        "/seller/orders/new",
        "/seller/orders/new?inquiry=rfq-2",
        "/seller/orders/new?order=30006",
    ];
    let buyer: Vec<&str> = buyer
        .into_iter()
        .chain(trade_buyer.iter().map(String::as_str))
        .collect();
    let store: Vec<&str> = store
        .into_iter()
        .chain(trade_store.iter().map(String::as_str))
        .collect();
    for (actor, paths) in [("alice", &buyer[..]), ("carol", &store[..])] {
        let who = ServiceContext {
            actor: actor.into(),
            tick: NOW,
            ..ctx()
        };
        for path in paths {
            let url = format!("http://alibaba.com{path}");
            let reply = ShopService
                .handle(&mut state, &who, &HttpRequest::get(&url))
                .unwrap();
            assert_eq!(reply.status, 200, "{url} as {actor}");
            let body = String::from_utf8(reply.body).unwrap();
            for width in PHONE_WIDTHS {
                let (right, which) = widest_box(&body, width);
                assert!(
                    right <= f64::from(width) + 0.5,
                    "alibaba {path} as {actor} at {width}px wide: {which} reaches {right}px, past \
                     the edge of the screen"
                );
            }
        }
    }
}
