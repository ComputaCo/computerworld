//! alibaba.com's messenger beyond plain text, through its pages and through JSON: a file
//! sent with a message and downloaded again, a card for a listing, an order, a document or
//! a request, a quotation and a proforma invoice as documents, an order on a quotation and
//! one drafted in a chat, a group chat, a reply to a message, what readers thought of a
//! message, the buyer's rating of the service, and what a store's messenger says by itself.
//! The people are this test's overlay: `lin` runs Corvane's store, `omar` buys.
use cw_protocol::{HttpRequest, HttpResponse};
use cw_sdk::{Service, ServiceContext};
use cw_service_shop::{ShopService, ShopState};
use serde_json::{json, Value};

const HOST: &str = "http://www.alibaba.com";
const CHAT: &str = "http://message.alibaba.com/message/messenger.htm";
/// One day of the world clock, which starts at 09:00 on Sep 17, 2026.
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
/// The site with a world's people on it, a conversation between Omar and the store, two
/// orders with the store (one Omar's, one Eve's) and two requests for quotation.
fn load() -> Value {
    let mut state: Value =
        serde_json::from_str::<Value>(cw_service_common::reference::reference_site_json("alibaba"))
            .unwrap()["initial_state"]
            .clone();
    let item = json!([{"product": "linear-actuator", "title": "Linear Actuator 12V, 300mm Stroke, 1500N",
                       "qty": 50, "price_cents": 2290}]);
    cw_internet::merge(
        &mut state,
        &json!({
            "suppliers": {"corvane": {"members": ["lin"]}, "brightquay": {"members": ["bo"]}},
            "accounts": {
                "omar": {"name": "Omar Haddad", "company": "Halyard Robotics", "country": "US", "postcode": "94607"},
                "dana": {"name": "Dana Cole", "company": "Halyard Robotics", "country": "US"},
                "eve": {"name": "Eve Marsh", "company": "Marsh Tooling", "country": "US"},
                "wei": {"name": "Wei Zhang", "company": "Zhang Test Lab"},
                "lin": {"name": "Lin Wei", "company": "Corvane Motion Technology Co., Ltd."}
            },
            "viewed": {"omar": ["servo-motor-400w"]},
            "favorites": {"omar": ["planetary-gearbox"]},
            "rails": {"bank": {"host": "bank.example", "account": "acct-1", "routing": "021000021",
                               "number": "000123456789", "holder": "Alibaba.com Client Funds",
                               "bank": "Harbor National Bank"}},
            "conversations": {"c1": {"id": "c1", "buyer": "omar", "supplier": "corvane", "messages": {
                "m0001": {"id": "m0001", "from": "omar", "side": "buyer", "text": "Do you stock the 300 mm stroke?", "tick": HOUR, "read": true},
                "m0002": {"id": "m0002", "from": "lin", "side": "supplier", "text": "Yes, 2,100 pieces.", "tick": 2 * HOUR, "read": true}
            }}},
            "orders": {
                "5001": {"id": "5001", "buyer": "omar", "supplier": "corvane", "status": "Unpaid", "tick": 3 * HOUR,
                         "total_cents": 114_500, "items": item, "discount_cents": 500,
                         "trade": {"incoterm": "FOB", "ship_days": 12, "shipping_cents": 8000, "deposit_percent": 30}},
                "5002": {"id": "5002", "buyer": "eve", "supplier": "corvane", "status": "Unpaid", "tick": 3 * HOUR,
                         "total_cents": 114_500, "items": item}
            },
            "next_order": 5003,
            "inquiries": {
                "rfq-8": {"id": "rfq-8", "buyer": "eve", "title": "Gear racks", "qty": 10, "unit": "piece", "status": "New", "tick": HOUR},
                "rfq-9": {"id": "rfq-9", "buyer": "omar", "title": "Hub motors, 250 W", "qty": 200, "unit": "piece", "status": "New", "tick": HOUR}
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
fn raw(state: &mut Value, actor: &str, tick: u64, request: &HttpRequest) -> HttpResponse {
    ShopService
        .handle(state, &ctx(actor, tick), request)
        .unwrap()
}
/// How many unread messages the header counts for someone.
fn unread(state: &mut Value, actor: &str) -> usize {
    let (_, page) = get(state, actor, &format!("{HOST}/favorites"));
    if has(&page, "nav-messages-n") {
        text(&page, "nav-messages-n").parse().unwrap()
    } else {
        0
    }
}
fn get(state: &mut Value, actor: &str, url: &str) -> (u16, String) {
    let r = raw(state, actor, 3 * DAY, &HttpRequest::get(url));
    let body = String::from_utf8_lossy(&r.body).into_owned();
    checked(r.status, &body);
    (r.status, body)
}
/// A browser's form.
fn post(
    state: &mut Value,
    actor: &str,
    tick: u64,
    path: &str,
    body: &[(&str, &str)],
) -> (u16, String) {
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
    let r = raw(state, actor, tick, &r);
    let body = String::from_utf8(r.body).unwrap();
    checked(r.status, &body);
    (r.status, body)
}
/// A program's JSON.
fn call(state: &mut Value, actor: &str, tick: u64, path: &str, body: &Value) -> (u16, Value) {
    let mut r = HttpRequest::get(format!("{HOST}{path}"));
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(body).unwrap();
    let r = raw(state, actor, tick, &r);
    (r.status, serde_json::from_slice(&r.body).unwrap())
}
fn api(state: &mut Value, actor: &str, path: &str) -> Value {
    let (status, body) = get(state, actor, &format!("{HOST}{path}"));
    assert_eq!(status, 200, "{path}");
    serde_json::from_str(&body).unwrap()
}
/// A browser's form with a file in it.
fn upload(
    state: &mut Value,
    actor: &str,
    tick: u64,
    fields: &[(&str, &str)],
    file: (&str, &str, &[u8]),
) -> (u16, String) {
    let boundary = "----cwform7d3";
    let mut body = Vec::new();
    for (k, v) in fields {
        body.extend_from_slice(
            format!("--{boundary}\r\ncontent-disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\ncontent-disposition: form-data; name=\"file\"; filename=\"{}\"\r\ncontent-type: {}\r\n\r\n",
            file.0, file.1
        )
        .as_bytes(),
    );
    body.extend_from_slice(file.2);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let mut r = HttpRequest::get(format!("{HOST}/api/messages"));
    r.method = "POST".into();
    r.headers.insert(
        "content-type".into(),
        format!("multipart/form-data; boundary={boundary}"),
    );
    r.body = body;
    let r = raw(state, actor, tick, &r);
    let body = String::from_utf8(r.body).unwrap();
    checked(r.status, &body);
    (r.status, body)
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

/// A file goes with a message as a form's upload or as base64 in JSON, comes back byte for
/// byte to the conversation's people only, is refused above the limit, and goes with the
/// message when it is recalled.
#[test]
fn a_file_is_sent_with_a_message_and_downloaded_byte_for_byte() {
    let mut state = load();
    // Every byte value, so nothing in the way may treat the file as text.
    let bytes: Vec<u8> = (0..=255u8).cycle().take(3000).collect();
    let (_, page) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(attr(&page, "attach", "enctype"), "multipart/form-data");
    assert_eq!(attr(&page, "attach", "action"), "/api/messages");
    assert_eq!(attr(&page, "attach-file", "name"), "file");
    let (status, sent) = upload(
        &mut state,
        "omar",
        3 * DAY,
        &[("conversation", "c1"), ("text", "The drawing")],
        ("drawing rev B.bin", "application/octet-stream", &bytes),
    );
    assert_eq!(status, 200);
    assert_eq!(text(&sent, "msg-m0003-text"), "The drawing");
    assert_eq!(text(&sent, "msg-m0003-file"), "drawing rev B.bin (2.9 KB)");
    let link = attr(&sent, "msg-m0003-file", "href");
    assert_eq!(link, "/message/file/c1/m0003");
    let kept = shop(&state).conversations["c1"].messages["m0003"]
        .attachment
        .clone()
        .unwrap();
    assert_eq!(
        (kept.size, kept.mime.as_str()),
        (3000, "application/octet-stream")
    );
    assert_eq!(kept.print.len(), 16, "an FNV-1a fingerprint in hex");
    // The other end downloads the same bytes, as a file.
    let file = raw(
        &mut state,
        "lin",
        3 * DAY,
        &HttpRequest::get(format!("{HOST}{link}")),
    );
    assert_eq!(file.status, 200);
    assert_eq!(file.body, bytes);
    assert_eq!(
        file.headers["content-disposition"],
        "attachment; filename=\"drawing rev B.bin\""
    );
    assert_eq!(file.headers["content-type"], "application/octet-stream");
    // Somebody outside the conversation gets nothing.
    let other = raw(
        &mut state,
        "eve",
        3 * DAY,
        &HttpRequest::get(format!("{HOST}{link}")),
    );
    assert_eq!(other.status, 404);
    // The API lists the file without its bytes.
    let listed = api(&mut state, "lin", "/api/conversations/c1");
    let a = &listed["messages"]["m0003"]["attachment"];
    assert_eq!(a["name"], "drawing rev B.bin");
    assert_eq!(a["size"], 3000);
    assert!(a.get("data").is_none());
    assert_eq!(
        api(&mut state, "lin", "/api/conversations")[0]["messages"]["m0003"]["attachment"]["print"],
        kept.print
    );

    // A program sends one as base64, with no words at all.
    let (status, answer) = call(
        &mut state,
        "lin",
        3 * DAY + HOUR,
        "/api/messages",
        &json!({"conversation": "c1", "attachment": {"name": "terms.txt", "mime": "text/plain", "data": "Rk9CIFNoYW5naGFp"}}),
    );
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["message"]["attachment"]["size"], 12);
    assert!(answer["message"]["attachment"].get("data").is_none());
    let file = raw(
        &mut state,
        "omar",
        3 * DAY + HOUR,
        &HttpRequest::get(format!("{HOST}/message/file/c1/m0004")),
    );
    assert_eq!(file.body, b"FOB Shanghai");
    assert_eq!(file.headers["content-type"], "text/plain");
    let (_, inbox) = get(&mut state, "omar", CHAT);
    assert!(text(&inbox, "conv-c1-go").ends_with("File: terms.txt"));

    // A file over the limit is refused, and the refusal says the limit.
    let big = vec![7u8; 64 * 1024 + 1];
    let (status, refusal) = upload(
        &mut state,
        "omar",
        3 * DAY,
        &[("conversation", "c1")],
        ("big.bin", "application/octet-stream", &big),
    );
    assert_eq!(status, 400);
    assert!(refusal.contains("at most 64.0 KB"), "{refusal}");
    let exactly = vec![7u8; 64 * 1024];
    let (status, _) = upload(
        &mut state,
        "omar",
        3 * DAY + 2 * HOUR,
        &[("conversation", "c1")],
        ("limit.bin", "application/octet-stream", &exactly),
    );
    assert_eq!(status, 200, "a file of exactly the limit is carried");
    let (status, answer) = call(
        &mut state,
        "omar",
        3 * DAY,
        "/api/messages",
        &json!({"conversation": "c1", "attachment": {"name": "x", "data": "not base64!"}}),
    );
    assert_eq!(status, 400, "{answer}");

    // Recalled while unread, the message loses its file.
    let (status, recalled) = post(
        &mut state,
        "omar",
        3 * DAY + 3 * HOUR,
        "/api/messages/recall",
        &[("conversation", "c1"), ("message", "m0005")],
    );
    assert_eq!(status, 200);
    assert!(!has(&recalled, "msg-m0005-file"));
    assert!(shop(&state).conversations["c1"].messages["m0005"]
        .attachment
        .is_none());
    let gone = raw(
        &mut state,
        "lin",
        3 * DAY + 3 * HOUR,
        &HttpRequest::get(format!("{HOST}/message/file/c1/m0005")),
    );
    assert_eq!(gone.status, 404);

    // A world delivers a file with a state patch: a name and the bytes are enough.
    cw_internet::merge(
        &mut state,
        &json!({"conversations": {"c1": {"messages": {"m0009": {
            "id": "m0009", "side": "supplier", "tick": 4 * DAY,
            "attachment": {"name": "packing-list.csv", "mime": "text/csv", "data": "c2t1LHF0eQo="}}}}}}),
    );
    let (_, page) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(text(&page, "msg-m0009-file"), "packing-list.csv (8 bytes)");
    assert_eq!(
        text(&page, "msg-m0009-from"),
        "Tomas Ilves · Sep 21, 2026, 09:00"
    );
    let file = raw(
        &mut state,
        "omar",
        4 * DAY,
        &HttpRequest::get(format!("{HOST}/message/file/c1/m0009")),
    );
    assert_eq!(file.body, b"sku,qty\n");
}

/// A card shows the thing's own facts as they are now, for both ends; a thing the sender
/// may not see is refused.
#[test]
fn a_card_shows_a_listing_an_order_a_document_or_a_request_as_it_is_now() {
    let mut state = load();
    // The controls: a buyer sends from their history and saved list, the store its listings.
    let (_, panel) = get(&mut state, "omar", &format!("{CHAT}?c=c1&show=product"));
    assert_eq!(
        text(&panel, "send-product-servo-motor-400w-go"),
        "Send 400W AC Servo Motor with Driver, 60mm Frame"
    );
    assert!(has(&panel, "send-product-planetary-gearbox"));
    assert!(
        !has(&panel, "send-product-linear-actuator"),
        "never opened or saved"
    );
    assert!(
        !has(&panel, "chat-quote"),
        "only the store writes a quotation"
    );
    let (_, panel) = get(&mut state, "lin", &format!("{CHAT}?c=c1&show=product"));
    assert!(has(&panel, "send-product-linear-actuator"));
    assert!(has(&panel, "chat-quote") && has(&panel, "chat-invoice") && has(&panel, "chat-draft"));

    // A listing, sent by the buyer with the page's own form.
    let (status, sent) = post(
        &mut state,
        "omar",
        3 * DAY,
        "/api/messages",
        &[
            ("conversation", "c1"),
            ("card_kind", "product"),
            ("card_id", "servo-motor-400w"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&sent, "msg-m0003-card-kind"), "Product");
    assert_eq!(
        text(&sent, "msg-m0003-card"),
        "400W AC Servo Motor with Driver, 60mm Frame · $108.00-123.00 · Min. order: 1 set"
    );
    assert_eq!(
        attr(&sent, "msg-m0003-card-link", "href"),
        "/product-detail/servo-motor-400w.html"
    );
    // The store changes the price; the card says what the listing says now.
    post(
        &mut state,
        "lin",
        3 * DAY,
        "/api/seller/products/servo-motor-400w",
        &[("price", "99.00"), ("moq", "2"), ("stock", "640")],
    );
    let (_, seen) = get(&mut state, "lin", &format!("{CHAT}?c=c1"));
    assert!(
        text(&seen, "msg-m0003-card").ends_with("Min. order: 2 sets"),
        "{}",
        text(&seen, "msg-m0003-card")
    );
    // A delisted listing is no longer shown to the buyer; its store still sees it.
    post(
        &mut state,
        "lin",
        3 * DAY,
        "/api/seller/products/servo-motor-400w/delist",
        &[],
    );
    let (_, seen) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(
        text(&seen, "msg-m0003-card"),
        "This listing is no longer on sale."
    );
    assert!(!has(&seen, "msg-m0003-card-link"));
    let (_, seen) = get(&mut state, "lin", &format!("{CHAT}?c=c1"));
    assert!(has(&seen, "msg-m0003-card-link"));

    // An order between the two, from either side, through JSON and through the panel.
    let (_, panel) = get(&mut state, "omar", &format!("{CHAT}?c=c1&show=order"));
    assert_eq!(
        text(&panel, "send-order-5001-go"),
        "Send order 5001 (Unpaid)"
    );
    assert!(!has(&panel, "send-order-5002"));
    let (status, answer) = call(
        &mut state,
        "omar",
        3 * DAY + HOUR,
        "/api/messages",
        &json!({"conversation": "c1", "text": "About this one", "card": {"kind": "order", "id": "5001"}}),
    );
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["message"]["card"]["id"], "5001");
    let (_, seen) = get(&mut state, "lin", &format!("{CHAT}?c=c1"));
    // Goods $1,145.00 and shipping $80.00 less a $5.00 coupon.
    assert_eq!(
        text(&seen, "msg-m0004-card"),
        "Order 5001 · Unpaid · $1220.00"
    );
    assert_eq!(attr(&seen, "msg-m0004-card-link", "href"), "/order/5001");
    let (_, panel) = get(&mut state, "lin", &format!("{CHAT}?c=c1&show=order"));
    assert!(has(&panel, "send-order-5001") && !has(&panel, "send-order-5002"));
    let (status, _) = post(
        &mut state,
        "lin",
        3 * DAY + HOUR,
        "/api/messages",
        &[
            ("conversation", "c1"),
            ("card_kind", "order"),
            ("card_id", "5001"),
        ],
    );
    assert_eq!(status, 200);
    // Another buyer's order: the buyer cannot see it, and the store may not show it here.
    for who in ["omar", "lin"] {
        let (status, answer) = call(
            &mut state,
            who,
            3 * DAY + HOUR,
            "/api/messages",
            &json!({"conversation": "c1", "card": {"kind": "order", "id": "5002"}}),
        );
        assert_eq!(
            (status, answer["error"].as_str()),
            (400, Some("unknown order"))
        );
    }

    // A request for quotation: the buyer's own, from either side; not another buyer's.
    let (status, _) = call(
        &mut state,
        "omar",
        3 * DAY + 2 * HOUR,
        "/api/messages",
        &json!({"conversation": "c1", "card_kind": "rfq", "card_id": "rfq-9"}),
    );
    assert_eq!(status, 200);
    let (_, seen) = get(&mut state, "lin", &format!("{CHAT}?c=c1"));
    assert_eq!(text(&seen, "msg-m0006-card-kind"), "Request for quotation");
    assert_eq!(
        text(&seen, "msg-m0006-card"),
        "rfq-9 · Hub motors, 250 W · Quantity 200 (piece) · New"
    );
    assert_eq!(attr(&seen, "msg-m0006-card-link", "href"), "/rfq/rfq-9");
    let (status, _) = call(
        &mut state,
        "lin",
        3 * DAY + 2 * HOUR,
        "/api/messages",
        &json!({"conversation": "c1", "card_kind": "rfq", "card_id": "rfq-9"}),
    );
    assert_eq!(status, 200);
    for who in ["omar", "lin"] {
        let (status, _) = call(
            &mut state,
            who,
            3 * DAY + 2 * HOUR,
            "/api/messages",
            &json!({"conversation": "c1", "card_kind": "rfq", "card_id": "rfq-8"}),
        );
        assert_eq!(status, 400, "{who} may not show Eve's request here");
    }

    // A quotation and an invoice are cards too (their own flows post them); either end
    // may send one again, and nobody one that is not between these two.
    let (status, quoted) = call(
        &mut state,
        "lin",
        3 * DAY + 3 * HOUR,
        "/api/documents/quotation",
        &json!({"conversation": "c1", "lines": [{"product": "linear-actuator", "qty": 100, "price": "21.50"}]}),
    );
    assert_eq!(status, 200, "{quoted}");
    assert_eq!(quoted["document"]["id"], "QT-1");
    let (status, invoiced) = call(
        &mut state,
        "lin",
        3 * DAY + 3 * HOUR,
        "/api/documents/invoice",
        &json!({"order": "5001"}),
    );
    assert_eq!(status, 200, "{invoiced}");
    call(
        &mut state,
        "lin",
        3 * DAY + 3 * HOUR,
        "/api/documents/invoice",
        &json!({"order": "5002"}),
    );
    for (who, kind, id) in [
        ("omar", "quotation", "QT-1"),
        ("lin", "quotation", "QT-1"),
        ("omar", "invoice", "PI-1"),
        ("lin", "invoice", "PI-1"),
    ] {
        let (status, answer) = call(
            &mut state,
            who,
            3 * DAY + 4 * HOUR,
            "/api/messages",
            &json!({"conversation": "c1", "card_kind": kind, "card_id": id}),
        );
        assert_eq!(status, 200, "{who} {kind}: {answer}");
    }
    for who in ["omar", "lin"] {
        let (status, _) = call(
            &mut state,
            who,
            3 * DAY + 4 * HOUR,
            "/api/messages",
            &json!({"conversation": "c1", "card_kind": "invoice", "card_id": "PI-2"}),
        );
        assert_eq!(status, 400, "PI-2 bills Eve's order");
    }
    let (status, _) = call(
        &mut state,
        "omar",
        3 * DAY + 4 * HOUR,
        "/api/messages",
        &json!({"conversation": "c1", "card_kind": "quotation", "card_id": "PI-1"}),
    );
    assert_eq!(status, 400, "an invoice is not a quotation");
    let (status, _) = call(
        &mut state,
        "omar",
        3 * DAY + 4 * HOUR,
        "/api/messages",
        &json!({"conversation": "c1", "card_kind": "coupon", "card_id": "ship20"}),
    );
    assert_eq!(status, 400);
    let (_, seen) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(text(&seen, "msg-m0008-card-kind"), "Quotation");
    assert_eq!(
        text(&seen, "msg-m0008-card"),
        "Quotation QT-1 · Total $2150.00"
    );
    assert_eq!(attr(&seen, "msg-m0008-card-link", "href"), "/doc/QT-1");
    assert_eq!(
        text(&seen, "msg-m0009-card"),
        "Proforma invoice PI-1 · Total $1220.00 · Order 5001"
    );
    assert_eq!(
        text(&seen, "msg-m0009-card-link"),
        "Open proforma invoice PI-1"
    );

    // A world writes a card straight into the state, and it is drawn like any other.
    cw_internet::merge(
        &mut state,
        &json!({"conversations": {"c1": {"messages": {"m0100": {
            "id": "m0100", "side": "supplier", "tick": 5 * DAY, "text": "This is the gearbox I meant.",
            "card": {"kind": "product", "id": "planetary-gearbox"}}}}}}),
    );
    let (_, seen) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(
        text(&seen, "msg-m0100-card"),
        "Planetary Gearbox 60mm, Ratio 10:1, Low Backlash · $52.00-65.00 · Min. order: 1 piece"
    );
    // And one that names nothing there is said to be gone, with no link.
    cw_internet::merge(
        &mut state,
        &json!({"conversations": {"c1": {"messages": {"m0101": {
            "id": "m0101", "side": "supplier", "tick": 5 * DAY, "card": {"kind": "order", "id": "9999"}}}}}}),
    );
    let (_, seen) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(
        text(&seen, "msg-m0101-card"),
        "This order is no longer on the site."
    );
    assert!(!has(&seen, "msg-m0101-card-link"));
}

/// The store writes a quotation in a conversation with the page's form; it and a proforma
/// invoice are documents with a page and a text download, for their buyer and their store.
#[test]
fn a_quotation_and_a_proforma_invoice_are_documents_with_a_page_and_a_download() {
    let mut state = load();
    let (_, panel) = get(&mut state, "lin", &format!("{CHAT}?c=c1&show=quote"));
    assert_eq!(attr(&panel, "qdoc", "action"), "/api/documents/quotation");
    for (id, name) in [
        ("q-product-1", "product1"),
        ("q-title-2", "title2"),
        ("q-sku-1", "sku1"),
        ("q-qty-1", "qty1"),
        ("q-unit-2", "unit2"),
        ("q-price-1", "price1"),
        ("q-shipping", "shipping"),
        ("q-incoterm", "incoterm"),
        ("q-lead", "lead_days"),
        ("q-deposit", "deposit_percent"),
        ("q-valid", "valid_until"),
        ("q-notes", "notes"),
    ] {
        assert_eq!(attr(&panel, id, "name"), name);
    }
    let (status, sent) = post(
        &mut state,
        "lin",
        3 * DAY,
        "/api/documents/quotation",
        &[
            ("conversation", "c1"),
            ("product1", "linear-actuator"),
            ("title1", ""),
            ("sku1", ""),
            ("qty1", "100"),
            ("unit1", ""),
            ("price1", "21.50"),
            ("product2", ""),
            ("title2", "Mounting bracket, zinc plated"),
            ("sku2", "M8"),
            ("qty2", "100"),
            ("unit2", "pair"),
            ("price2", "1.20"),
            ("product3", ""),
            ("title3", ""),
            ("qty3", ""),
            ("price3", ""),
            ("shipping", "85.00"),
            ("incoterm", "fob"),
            ("lead_days", "18"),
            ("deposit_percent", "30"),
            ("valid_until", "2026-10-05"),
            ("notes", "Cartons of 20."),
        ],
    );
    assert_eq!(status, 200, "{sent}");
    assert_eq!(text(&sent, "msg-m0003-text"), "Quotation QT-1: $2355.00");
    assert_eq!(
        text(&sent, "msg-m0003-card"),
        "Quotation QT-1 · Total $2355.00 · Valid until Oct 5, 2026"
    );
    let doc = shop(&state).documents["QT-1"].clone();
    assert_eq!(
        (doc.buyer.as_str(), doc.supplier.as_str()),
        ("omar", "corvane")
    );
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(
        doc.lines[0].title,
        "Linear Actuator 12V, 300mm Stroke, 1500N"
    );
    assert_eq!(doc.lines[0].unit, "piece");
    assert_eq!(doc.total_cents(), 235_500);

    // The page, for the buyer.
    let (status, page) = get(&mut state, "omar", &format!("{HOST}/doc/QT-1"));
    assert_eq!(status, 200);
    assert_eq!(text(&page, "lead"), "Quotation QT-1");
    assert_eq!(text(&page, "doc-date"), "Date: Sep 20, 2026");
    assert_eq!(text(&page, "doc-valid"), "Valid until: Oct 5, 2026");
    assert_eq!(
        text(&page, "doc-supplier"),
        "Supplier: Corvane Motion Technology Co., Ltd. (Jiangsu, CN)"
    );
    assert_eq!(text(&page, "doc-contact"), "Issued by: Lin Wei");
    assert_eq!(
        text(&page, "doc-buyer"),
        "Buyer: Omar Haddad, Halyard Robotics (US)"
    );
    assert_eq!(
        text(&page, "dl-0"),
        "Linear Actuator 12V, 300mm Stroke, 1500N 100 pieces × $21.50 $2150.00"
    );
    assert_eq!(text(&page, "dl-1-n"), "Mounting bracket, zinc plated (M8)");
    assert_eq!(text(&page, "dl-1-q"), "100 pairs × $1.20");
    assert_eq!(text(&page, "dl-1-p"), "$120.00");
    assert_eq!(text(&page, "doc-subtotal"), "Subtotal: $2270.00");
    assert_eq!(text(&page, "doc-shipping"), "Shipping: $85.00");
    assert_eq!(text(&page, "total"), "Total: $2355.00");
    assert!(text(&page, "doc-term").starts_with("Trade term: FOB: Free On Board"));
    assert_eq!(
        text(&page, "doc-lead"),
        "Lead time: 18 days from the first payment"
    );
    assert_eq!(text(&page, "doc-initial"), "Initial payment: 30% ($706.50)");
    assert_eq!(text(&page, "doc-balance"), "Balance: $1648.50");
    assert_eq!(text(&page, "doc-notes"), "Notes: Cartons of 20.");
    assert_eq!(
        attr(&page, "doc-order", "action"),
        "/api/documents/QT-1/order"
    );
    assert!(!has(&page, "doc-draft") && !has(&page, "doc-bank"));
    assert_eq!(
        attr(&page, "doc-chat", "href"),
        "/message/messenger.htm?c=c1"
    );
    // The store's page offers the draft instead.
    let (_, theirs) = get(&mut state, "lin", &format!("{HOST}/doc/QT-1"));
    assert_eq!(
        attr(&theirs, "doc-draft", "action"),
        "/api/documents/QT-1/draft"
    );
    assert!(!has(&theirs, "doc-order"));
    // Nobody else reads it, as a page, as text or as JSON.
    for path in ["/doc/QT-1", "/doc/QT-1.txt", "/api/documents/QT-1"] {
        assert_eq!(
            get(&mut state, "eve", &format!("{HOST}{path}")).0,
            404,
            "{path}"
        );
        assert_eq!(
            get(&mut state, "bo", &format!("{HOST}{path}")).0,
            404,
            "{path}"
        );
    }
    assert_eq!(api(&mut state, "eve", "/api/documents"), json!([]));
    assert_eq!(api(&mut state, "omar", "/api/documents")[0]["id"], "QT-1");
    assert_eq!(
        api(&mut state, "lin", "/api/documents/QT-1")["lead_days"],
        18
    );

    // The download says the same, as text.
    let link = attr(&page, "doc-download", "href");
    assert_eq!(link, "/doc/QT-1.txt");
    let file = raw(
        &mut state,
        "omar",
        3 * DAY,
        &HttpRequest::get(format!("{HOST}{link}")),
    );
    assert_eq!(
        file.headers["content-disposition"],
        "attachment; filename=\"QT-1.txt\""
    );
    assert_eq!(file.headers["content-type"], "text/plain; charset=utf-8");
    assert_eq!(
        String::from_utf8(file.body).unwrap(),
        "QUOTATION QT-1\n\
         Date: Sep 20, 2026\n\
         Valid until: Oct 5, 2026\n\
         \n\
         Supplier: Corvane Motion Technology Co., Ltd. (Jiangsu, CN)\n\
         Issued by: Lin Wei\n\
         Buyer: Omar Haddad, Halyard Robotics (US)\n\
         \n\
         Items\n\
         1. Linear Actuator 12V, 300mm Stroke, 1500N: 100 pieces × $21.50 = $2150.00\n\
         2. Mounting bracket, zinc plated (M8): 100 pairs × $1.20 = $120.00\n\
         \n\
         Subtotal: $2270.00\n\
         Shipping: $85.00\n\
         Total: $2355.00\n\
         \n\
         Terms\n\
         Trade term: FOB: Free On Board: the supplier delivers to the port of loading; the buyer pays the freight from there, duties and taxes\n\
         Lead time: 18 days from the first payment\n\
         Initial payment: 30% ($706.50)\n\
         Balance: $1648.50\n\
         Notes: Cartons of 20.\n"
    );

    // What a quotation refuses.
    let quote = |state: &mut Value, who: &str, body: Value| {
        call(state, who, 3 * DAY, "/api/documents/quotation", &body)
    };
    let line = json!([{"title": "Bracket", "qty": 10, "price": "1.00"}]);
    for (who, body, why) in [
        (
            "omar",
            json!({"conversation": "c1", "lines": line}),
            "a buyer writes none",
        ),
        (
            "bo",
            json!({"conversation": "c1", "lines": line}),
            "another store's conversation",
        ),
        ("lin", json!({"conversation": "c1", "lines": []}), "no line"),
        (
            "lin",
            json!({"conversation": "c1", "lines": [{"title": "Bracket", "qty": 0, "price": "1.00"}]}),
            "no quantity",
        ),
        (
            "lin",
            json!({"conversation": "c1", "lines": [{"qty": 5, "price": "1.00"}]}),
            "no title",
        ),
        (
            "lin",
            json!({"conversation": "c1", "lines": [{"product": "led-driver-60w", "qty": 5, "price": "1.00"}]}),
            "another store's listing",
        ),
        (
            "lin",
            json!({"conversation": "c1", "lines": line, "incoterm": "DAP"}),
            "an unknown trade term",
        ),
        (
            "lin",
            json!({"conversation": "c1", "lines": line, "deposit_percent": 130}),
            "a share over 100",
        ),
        (
            "lin",
            json!({"conversation": "c1", "lines": line, "valid_until": "2026-09-01"}),
            "a past date",
        ),
        (
            "lin",
            json!({"conversation": "c1", "lines": line, "valid_until": "soon"}),
            "not a date",
        ),
        ("lin", json!({"lines": line}), "nobody to quote"),
    ] {
        let (status, answer) = quote(&mut state, who, body);
        assert_eq!(status, 400, "{why}: {answer}");
    }
    assert_eq!(shop(&state).documents.len(), 1);
    // A quotation for a buyer the store has not talked to yet opens the conversation.
    let (status, answer) = quote(
        &mut state,
        "lin",
        json!({"buyer": "eve", "lines": line, "valid_days": 7}),
    );
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["document"]["id"], "QT-2");
    assert_eq!(answer["document"]["valid_until"], 10 * DAY);
    let (_, inbox) = get(&mut state, "eve", CHAT);
    assert!(text(&inbox, "conv-c2-go").ends_with("Quotation QT-2: $10.00"));

    // A proforma invoice from an order: the store picks the order in the conversation.
    let (_, panel) = get(&mut state, "lin", &format!("{CHAT}?c=c1&show=invoice"));
    assert_eq!(
        text(&panel, "invoice-order-5001-go"),
        "Invoice order 5001 ($1220.00)"
    );
    assert!(!has(&panel, "invoice-order-5002"));
    let (status, sent) = post(
        &mut state,
        "lin",
        3 * DAY + HOUR,
        "/api/documents/invoice",
        &[("order", "5001")],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&sent, "msg-m0004-text"),
        "Proforma invoice PI-1 for order 5001: $1220.00"
    );
    let (_, page) = get(&mut state, "omar", &format!("{HOST}/doc/PI-1"));
    assert_eq!(text(&page, "lead"), "Proforma invoice PI-1");
    assert_eq!(text(&page, "doc-order-ref"), "Order: 5001");
    assert_eq!(
        text(&page, "dl-0"),
        "Linear Actuator 12V, 300mm Stroke, 1500N 50 pieces × $22.90 $1145.00"
    );
    assert_eq!(text(&page, "doc-discount"), "Coupon: -$5.00");
    assert_eq!(text(&page, "total"), "Total: $1220.00");
    let order = shop(&state).orders["5001"].clone();
    assert_eq!(order.grand_cents(), 122_000);
    assert_eq!(
        text(&page, "doc-initial"),
        format!("Initial payment: 30% (${}.00)", order.initial_cents() / 100)
    );
    assert_eq!(text(&page, "doc-balance"), "Balance: $854.00");
    assert_eq!(
        text(&page, "wire-beneficiary"),
        "Beneficiary: Alibaba.com Client Funds"
    );
    assert_eq!(text(&page, "wire-bank"), "Bank: Harbor National Bank");
    assert_eq!(text(&page, "wire-routing"), "Routing number: 021000021");
    assert_eq!(text(&page, "wire-account"), "Account number: 000123456789");
    assert!(text(&page, "wire-memo").contains("order 5001"));
    assert_eq!(attr(&page, "doc-order-link", "href"), "/order/5001");
    assert!(!has(&page, "doc-order") && !has(&page, "doc-draft"));
    let file = raw(
        &mut state,
        "lin",
        3 * DAY + HOUR,
        &HttpRequest::get(format!("{HOST}/doc/PI-1.txt")),
    );
    let words = String::from_utf8(file.body).unwrap();
    assert!(words.starts_with("PROFORMA INVOICE PI-1\nDate: Sep 20, 2026\nOrder: 5001\n"));
    assert!(words.contains("\nCoupon: -$5.00\nTotal: $1220.00\n"));
    assert!(words.contains("\nPay by wire transfer (T/T)\nBeneficiary: Alibaba.com Client Funds\n"));
    assert!(words.contains("\nAccount number: 000123456789\n"));
    // Only the order's store invoices it.
    for who in ["omar", "bo", "eve"] {
        let (status, _) = call(
            &mut state,
            who,
            3 * DAY + HOUR,
            "/api/documents/invoice",
            &json!({"order": "5001"}),
        );
        assert_eq!(status, 400, "{who}");
    }
}

/// The buyer orders on a quotation's terms while it is valid; the store drafts an order
/// from one; a quotation makes one order.
#[test]
fn an_order_is_placed_or_drafted_on_a_quotation() {
    let mut state = load();
    let quote = |state: &mut Value, valid: &str| {
        let (status, answer) = call(
            state,
            "lin",
            3 * DAY,
            "/api/documents/quotation",
            &json!({"conversation": "c1", "shipping": "85.00", "incoterm": "CIF", "lead_days": 18,
                    "deposit_percent": 30, "valid_until": valid,
                    "lines": [{"product": "linear-actuator", "qty": 100, "price": "21.50"},
                              {"title": "Mounting bracket", "qty": 100, "unit": "pair", "price_cents": 120}]}),
        );
        assert_eq!(status, 200, "{answer}");
        answer["document"]["id"].as_str().unwrap().to_owned()
    };
    let first = quote(&mut state, "2026-10-05");
    let stock = shop(&state).products["linear-actuator"].stock;
    // Not the store on the buyer's route, nor the buyer on the store's, nor a stranger.
    for (who, step) in [
        ("lin", "order"),
        ("omar", "draft"),
        ("eve", "order"),
        ("bo", "draft"),
    ] {
        let (status, _) = call(
            &mut state,
            who,
            4 * DAY,
            &format!("/api/documents/{first}/{step}"),
            &json!({}),
        );
        assert_eq!(status, 400, "{who} {step}");
    }
    // "Order on this quotation", as the page's button sends it.
    let (status, page) = post(
        &mut state,
        "omar",
        4 * DAY,
        &format!("/api/documents/{first}/order"),
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&page, "lead"), "Order 5003");
    assert_eq!(text(&page, "status"), "Unpaid");
    let s = shop(&state);
    let order = &s.orders["5003"];
    assert_eq!(
        (order.buyer.as_str(), order.supplier.as_str()),
        ("omar", "corvane")
    );
    assert_eq!(order.items.len(), 2);
    assert_eq!(order.total_cents, 227_000);
    assert_eq!(order.grand_cents(), 235_500);
    assert_eq!(order.trade.incoterm, "CIF");
    assert_eq!(order.trade.ship_days, 18);
    assert_eq!(order.trade.deposit_percent, 30);
    assert_eq!(order.initial_cents(), 70_650);
    assert_eq!(order.trade.confirmed, 4 * DAY);
    assert_eq!(
        order.events[0].what,
        format!("Order placed on quotation {first}")
    );
    assert_eq!(s.products["linear-actuator"].stock, stock - 100);
    assert_eq!(s.documents[&first].order, "5003");
    assert_eq!(s.installment(order), Some(("initial", 70_650)));
    // The order is in the thread as a card, and the quotation's page leads to it.
    let (_, thread) = get(&mut state, "lin", &format!("{CHAT}?c=c1"));
    assert_eq!(
        text(&thread, "msg-m0004-card"),
        "Order 5003 · Unpaid · $2355.00"
    );
    let (_, doc) = get(&mut state, "omar", &format!("{HOST}/doc/{first}"));
    assert_eq!(attr(&doc, "doc-order-link", "href"), "/order/5003");
    assert!(!has(&doc, "doc-order"));
    let (status, answer) = call(
        &mut state,
        "omar",
        4 * DAY,
        &format!("/api/documents/{first}/order"),
        &json!({}),
    );
    assert_eq!(status, 400);
    assert_eq!(answer["error"], "order 5003 was already made from QT-1");

    // The store drafts from a second quotation; the buyer confirms the draft.
    let second = quote(&mut state, "2026-10-05");
    let (status, draft) = call(
        &mut state,
        "lin",
        4 * DAY,
        &format!("/api/documents/{second}/draft"),
        &json!({}),
    );
    assert_eq!(status, 200, "{draft}");
    assert_eq!(draft["status"], "To be confirmed");
    assert_eq!(draft["trade"]["drafted_by"], "lin");
    let id = draft["id"].as_str().unwrap().to_owned();
    assert_eq!(shop(&state).products["linear-actuator"].stock, stock - 100);
    let (_, thread) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(
        text(&thread, "msg-m0006-confirm"),
        format!("Confirm the order {id}")
    );
    let (status, confirmed) = call(
        &mut state,
        "omar",
        4 * DAY + HOUR,
        &format!("/api/orders/{id}/confirm"),
        &json!({}),
    );
    assert_eq!(status, 200, "{confirmed}");
    assert_eq!(confirmed["status"], "Unpaid");
    assert_eq!(shop(&state).products["linear-actuator"].stock, stock - 200);

    // A quotation that lapsed takes no order, from either side, and its page says so.
    let third = quote(&mut state, "2026-09-22");
    let (_, page) = get(&mut state, "omar", &format!("{HOST}/doc/{third}"));
    assert!(has(&page, "doc-order"), "valid through Sep 22");
    let late = 6 * DAY;
    let (_, page) = {
        let r = raw(
            &mut state,
            "omar",
            late,
            &HttpRequest::get(format!("{HOST}/doc/{third}")),
        );
        (r.status, String::from_utf8(r.body).unwrap())
    };
    assert_eq!(
        text(&page, "doc-lapsed"),
        "Status: Lapsed: ask the supplier for a new quotation"
    );
    assert!(!has(&page, "doc-order"));
    for (who, step) in [("omar", "order"), ("lin", "draft")] {
        let (status, answer) = call(
            &mut state,
            who,
            late,
            &format!("/api/documents/{third}/{step}"),
            &json!({}),
        );
        assert_eq!(status, 400);
        assert_eq!(
            answer["error"],
            "QT-3 lapsed on Sep 22, 2026; ask the supplier for a new quotation"
        );
    }
    // More than the stock holds: the page offers no order, and the route refuses one.
    let (_, big) = call(
        &mut state,
        "lin",
        4 * DAY,
        "/api/documents/quotation",
        &json!({"conversation": "c1", "lines": [{"product": "linear-actuator", "qty": 5000, "price": "19.00"}]}),
    );
    let big = big["document"]["id"].as_str().unwrap().to_owned();
    let (_, page) = get(&mut state, "omar", &format!("{HOST}/doc/{big}"));
    assert!(!has(&page, "doc-order"));
    assert!(text(&page, "doc-stock").starts_with("Only 1900 of Linear Actuator"));
    let (status, _) = call(
        &mut state,
        "omar",
        4 * DAY,
        &format!("/api/documents/{big}/order"),
        &json!({}),
    );
    assert_eq!(status, 400);
    // An invoice is not ordered on.
    call(
        &mut state,
        "lin",
        4 * DAY,
        "/api/documents/invoice",
        &json!({"order": "5001"}),
    );
    let (status, _) = call(
        &mut state,
        "omar",
        4 * DAY,
        "/api/documents/PI-1/order",
        &json!({}),
    );
    assert_eq!(status, 400);
}

/// The store drafts an order in a conversation; the order is in the thread as a card, and
/// the buyer's card leads to the page where it is confirmed.
#[test]
fn an_order_drafted_in_a_chat_appears_as_a_card_the_buyer_confirms_from() {
    let mut state = load();
    let (_, panel) = get(&mut state, "lin", &format!("{CHAT}?c=c1&show=draft"));
    assert_eq!(
        attr(&panel, "cdraft", "action"),
        "/api/conversations/c1/draft-order"
    );
    for (id, name) in [
        ("cd-product", "product"),
        ("cd-title", "title"),
        ("cd-qty", "qty"),
        ("cd-price", "price"),
        ("cd-incoterm", "incoterm"),
        ("cd-shipping", "shipping"),
        ("cd-deposit", "deposit_percent"),
        ("cd-days", "ship_days"),
    ] {
        assert_eq!(attr(&panel, id, "name"), name);
    }
    let (_, panel) = get(&mut state, "omar", &format!("{CHAT}?c=c1&show=draft"));
    assert!(!has(&panel, "cdraft") && !has(&panel, "chat-draft"));
    let (status, sent) = post(
        &mut state,
        "lin",
        3 * DAY,
        "/api/conversations/c1/draft-order",
        &[
            ("product", "linear-actuator"),
            ("title", ""),
            ("qty", "60"),
            ("price", "22.00"),
            ("incoterm", "DDP"),
            ("shipping", "140.00"),
            ("deposit_percent", "40"),
            ("ship_days", "10"),
        ],
    );
    assert_eq!(status, 200, "{sent}");
    assert_eq!(
        text(&sent, "msg-m0003-text"),
        "Draft order 5003: please confirm it"
    );
    assert_eq!(
        text(&sent, "msg-m0003-card"),
        "Order 5003 · To be confirmed · $1460.00"
    );
    assert!(
        !has(&sent, "msg-m0003-confirm"),
        "the store confirms nothing"
    );
    let order = shop(&state).orders["5003"].clone();
    assert_eq!(order.buyer, "omar");
    assert_eq!(order.trade.drafted_by, "lin");
    assert_eq!(order.trade.incoterm, "DDP");
    assert_eq!(
        (order.trade.deposit_percent, order.trade.ship_days),
        (40, 10)
    );
    // The buyer's card: "Confirm the order" leads to the order page, whose control confirms.
    let (_, thread) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(text(&thread, "msg-m0003-confirm"), "Confirm the order 5003");
    let link = attr(&thread, "msg-m0003-confirm", "href");
    assert_eq!(link, "/order/5003");
    let (status, page) = get(&mut state, "omar", &format!("{HOST}{link}"));
    assert_eq!(status, 200);
    assert_eq!(text(&page, "status"), "To be confirmed");
    let (status, _) = post(
        &mut state,
        "omar",
        3 * DAY + HOUR,
        "/api/orders/5003/confirm",
        &[],
    );
    assert_eq!(status, 200);
    let (_, thread) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(
        text(&thread, "msg-m0003-card"),
        "Order 5003 · Unpaid · $1460.00"
    );
    assert!(!has(&thread, "msg-m0003-confirm"));

    // Through JSON, goods described in words; and what is refused.
    let (status, answer) = call(
        &mut state,
        "lin",
        3 * DAY + 2 * HOUR,
        "/api/conversations/c1/draft-order",
        &json!({"title": "Custom harness, 1.2 m", "qty": 300, "price": "3.10"}),
    );
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["order"]["status"], "To be confirmed");
    assert_eq!(answer["order"]["total_cents"], 93_000);
    assert_eq!(
        answer["message"]["card"],
        json!({"kind": "order", "id": "5004"})
    );
    for (who, body) in [
        (
            "omar",
            json!({"title": "Harness", "qty": 3, "price": "3.10"}),
        ),
        ("bo", json!({"title": "Harness", "qty": 3, "price": "3.10"})),
        (
            "lin",
            json!({"title": "Harness", "qty": 0, "price": "3.10"}),
        ),
        ("lin", json!({"qty": 3, "price": "3.10"})),
        (
            "lin",
            json!({"title": "Harness", "qty": 3, "price": "3.10", "incoterm": "XYZ"}),
        ),
        ("lin", json!({"title": "Harness", "qty": 3})),
    ] {
        let (status, answer) = call(
            &mut state,
            who,
            3 * DAY + 2 * HOUR,
            "/api/conversations/c1/draft-order",
            &body,
        );
        assert_eq!(status, 400, "{who} {body}: {answer}");
    }
    assert_eq!(shop(&state).orders.len(), 4);
}

/// Either end adds a person on its own side. The group has a name, its people read and
/// write and are counted for unread, a line is read once anyone on the other side opened
/// it, an added person leaves, and the two first ends stay.
#[test]
fn a_group_chat_has_a_third_person_on_each_side() {
    let mut state = load();
    let (_, panel) = get(&mut state, "omar", &format!("{CHAT}?c=c1&show=group"));
    assert_eq!(
        attr(&panel, "group-add", "action"),
        "/api/conversations/c1/members"
    );
    assert_eq!(text(&panel, "member-0"), "Omar Haddad (buyer)");
    assert_eq!(
        text(&panel, "member-1"),
        "Corvane Motion Technology Co., Ltd. (supplier)"
    );
    assert!(!has(&panel, "group-title"), "not a group yet");
    assert!(!has(&panel, "group-leave"));
    // Dana does not see the conversation yet.
    let (_, inbox) = get(&mut state, "dana", CHAT);
    assert!(!has(&inbox, "conv-c1"));
    // The buyer adds a colleague; the store adds a test lab.
    let (status, added) = post(
        &mut state,
        "omar",
        3 * DAY,
        "/api/conversations/c1/members",
        &[("person", "dana")],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&added, "member-2"),
        "Dana Cole (added on the buyer's side)"
    );
    assert_eq!(
        text(&added, "remove-dana-go"),
        "Remove Dana Cole from the chat"
    );
    let (status, answer) = call(
        &mut state,
        "lin",
        3 * DAY,
        "/api/conversations/c1/members",
        &json!({"person": "wei"}),
    );
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
        answer["members"],
        json!({"dana": "buyer", "wei": "supplier"})
    );
    // Who cannot be added, and who cannot add.
    for (who, person, why) in [
        ("omar", "dana", "already in"),
        ("omar", "lin", "the store is already in"),
        ("omar", "nobody-here", "no account"),
        ("omar", "", "nobody named"),
        ("eve", "eve", "not in the conversation"),
    ] {
        let (status, answer) = call(
            &mut state,
            who,
            3 * DAY,
            "/api/conversations/c1/members",
            &json!({"person": person}),
        );
        assert_eq!(status, 400, "{why}: {answer}");
    }
    // A member of another store has no account of their own and is known all the same.
    let (status, _) = call(
        &mut state,
        "lin",
        3 * DAY,
        "/api/conversations/c1/members",
        &json!({"person": "bo"}),
    );
    assert_eq!(status, 200);
    let (status, _) = call(
        &mut state,
        "lin",
        3 * DAY,
        "/api/conversations/c1/leave",
        &json!({"person": "bo"}),
    );
    assert_eq!(status, 200);

    // The group has its people's names until it is named, then its name.
    let (_, inbox) = get(&mut state, "dana", CHAT);
    assert_eq!(
        text(&inbox, "conv-c1-go"),
        "Omar Haddad, Corvane Motion Technology Co., Ltd., Dana Cole, Wei Zhang Sep 17, 2026 Group chat Yes, 2,100 pieces."
    );
    let (_, panel) = get(&mut state, "lin", &format!("{CHAT}?c=c1&show=group"));
    assert_eq!(
        attr(&panel, "group-title", "action"),
        "/api/conversations/c1/title"
    );
    let (status, named) = post(
        &mut state,
        "lin",
        3 * DAY,
        "/api/conversations/c1/title",
        &[("title", "Actuator sourcing")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&named, "chat-who"), "Actuator sourcing");
    assert_eq!(
        text(&named, "chat-members"),
        "In this chat: Omar Haddad, Corvane Motion Technology Co., Ltd., Dana Cole, Wei Zhang"
    );
    assert_eq!(
        attr(&named, "group-title-text", "value"),
        "Actuator sourcing"
    );
    let (status, _) = call(
        &mut state,
        "dana",
        3 * DAY,
        "/api/conversations/c1/title",
        &json!({"title": "Actuators, autumn order"}),
    );
    assert_eq!(status, 200, "any member renames it");
    let (_, inbox) = get(&mut state, "wei", CHAT);
    assert!(text(&inbox, "conv-c1-go")
        .starts_with("Actuators, autumn order Sep 17, 2026 Omar Haddad, "));
    assert_eq!(
        call(
            &mut state,
            "eve",
            3 * DAY,
            "/api/conversations/c1/title",
            &json!({"title": "x"})
        )
        .0,
        400
    );

    // Dana writes: both people of the supplier's side have one unread; the buyer's none.
    let (status, sent) = post(
        &mut state,
        "dana",
        3 * DAY + HOUR,
        "/api/messages",
        &[
            ("conversation", "c1"),
            ("text", "Can it be sealed to IP65?"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&sent, "msg-m0003-from"),
        "Dana Cole · Sep 20, 2026, 10:00"
    );
    assert_eq!(text(&sent, "msg-m0003-state"), "Unread");
    assert!(has(&sent, "recall-m0003"));
    for (who, n) in [("lin", 1), ("wei", 1), ("omar", 0), ("dana", 0)] {
        assert_eq!(unread(&mut state, who), n, "{who}");
    }
    let (_, inbox) = get(&mut state, "wei", &format!("{CHAT}?filter=unread"));
    assert!(text(&inbox, "conv-c1-go").starts_with("1 Actuators, autumn order"));
    let (_, home) = get(&mut state, "wei", &format!("{HOST}/"));
    assert_eq!(text(&home, "nav-messages-n"), "1");
    // Omar, on Dana's side, opening it reads nothing; Wei, on the other side, reads it
    // for the whole side.
    let (_, same) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(text(&same, "msg-m0003-state"), "Unread");
    assert!(
        !has(&same, "recall-m0003"),
        "only its writer recalls a line"
    );
    let (_, opened) = get(&mut state, "wei", &format!("{CHAT}?c=c1"));
    assert_eq!(text(&opened, "msg-m0003-text"), "Can it be sealed to IP65?");
    let (_, receipt) = get(&mut state, "dana", &format!("{CHAT}?c=c1"));
    assert_eq!(text(&receipt, "msg-m0003-state"), "Read");
    assert_eq!(unread(&mut state, "lin"), 0);
    // Wei answers; the buyer's side counts it, each of its people.
    let (status, answer) = call(
        &mut state,
        "wei",
        3 * DAY + 2 * HOUR,
        "/api/messages",
        &json!({"conversation": "c1", "text": "IP65 passed in our chamber last week."}),
    );
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["message"]["side"], "supplier");
    for (who, n) in [("lin", 0), ("wei", 0), ("omar", 1), ("dana", 1)] {
        assert_eq!(unread(&mut state, who), n, "{who}");
    }
    assert_eq!(api(&mut state, "wei", "/api/conversations")[0]["id"], "c1");

    // The first buyer and the store stay; an added person leaves, or their own end takes
    // them out, not the other end.
    for (who, person) in [
        ("omar", "omar"),
        ("lin", "lin"),
        ("omar", "lin"),
        ("lin", "omar"),
        ("omar", "wei"),
        ("dana", "wei"),
        ("eve", "dana"),
    ] {
        let (status, answer) = call(
            &mut state,
            who,
            3 * DAY + 3 * HOUR,
            "/api/conversations/c1/leave",
            &json!({"person": person}),
        );
        assert_eq!(status, 400, "{who} removing {person}: {answer}");
    }
    let (_, panel) = get(&mut state, "wei", &format!("{CHAT}?c=c1&show=group"));
    assert_eq!(
        attr(&panel, "group-leave", "action"),
        "/api/conversations/c1/leave"
    );
    assert!(!has(&panel, "remove-dana"));
    let (status, left) = post(
        &mut state,
        "wei",
        3 * DAY + 3 * HOUR,
        "/api/conversations/c1/leave",
        &[],
    );
    assert_eq!(status, 200);
    assert!(!has(&left, "conv-c1"), "the inbox no longer lists it");
    assert_eq!(
        get(&mut state, "wei", &format!("{HOST}/api/conversations/c1")).0,
        404
    );
    let (status, _) = call(
        &mut state,
        "wei",
        3 * DAY + 3 * HOUR,
        "/api/messages",
        &json!({"conversation": "c1", "text": "One more thing"}),
    );
    assert_eq!(status, 400);
    let (status, _) = post(
        &mut state,
        "omar",
        3 * DAY + 3 * HOUR,
        "/api/conversations/c1/leave",
        &[("person", "dana")],
    );
    assert_eq!(status, 200);
    let s = shop(&state);
    assert!(s.conversations["c1"].members.is_empty());
    assert_eq!(s.conversations["c1"].title, "", "a chat of two has no name");
    let (_, inbox) = get(&mut state, "omar", CHAT);
    assert!(text(&inbox, "conv-c1-go").starts_with("1 Tomas Ilves Sep 20, 2026 Corvane"));
}

/// A message answers an earlier one of its conversation, and the thread quotes it.
#[test]
fn a_message_answers_an_earlier_one() {
    let mut state = load();
    let (_, thread) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(
        text(&thread, "msg-m0002-reply"),
        "Reply to Lin Wei's message of Sep 17, 2026, 11:00"
    );
    let link = attr(&thread, "msg-m0002-reply", "href");
    assert_eq!(link, "/message/messenger.htm?c=c1&reply=m0002");
    assert!(!has(&thread, "replying"));
    let (_, page) = get(
        &mut state,
        "omar",
        &format!("http://message.alibaba.com{link}"),
    );
    assert_eq!(
        text(&page, "replying"),
        "Replying to Lin Wei: Yes, 2,100 pieces. Cancel the reply"
    );
    assert_eq!(
        attr(&page, "reply-cancel", "href"),
        "/message/messenger.htm?c=c1"
    );
    assert_eq!(attr(&page, "msg-m0002-reply", "aria-current"), "page");
    let (status, sent) = post(
        &mut state,
        "omar",
        3 * DAY,
        "/api/messages",
        &[
            ("conversation", "c1"),
            ("reply_to", "m0002"),
            ("text", "Then 100, please."),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&sent, "msg-m0003-quote"),
        "Lin Wei: Yes, 2,100 pieces."
    );
    assert_eq!(text(&sent, "msg-m0003-text"), "Then 100, please.");
    assert!(!has(&sent, "replying"), "the next message answers nothing");
    assert_eq!(
        shop(&state).conversations["c1"].messages["m0003"].reply_to,
        "m0002"
    );
    // Through JSON; a message of another conversation, or none, is refused.
    let (status, answer) = call(
        &mut state,
        "lin",
        3 * DAY + HOUR,
        "/api/messages",
        &json!({"conversation": "c1", "reply_to": "m0003", "text": "Noted."}),
    );
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["message"]["reply_to"], "m0003");
    let (status, answer) = call(
        &mut state,
        "lin",
        3 * DAY + HOUR,
        "/api/messages",
        &json!({"conversation": "c1", "reply_to": "m0099", "text": "Noted."}),
    );
    assert_eq!(status, 400);
    assert_eq!(
        answer["error"],
        "the message answered is not in this conversation"
    );
    // The quoted message is recalled: the quote says so and keeps no words.
    let (status, _) = post(
        &mut state,
        "lin",
        3 * DAY + HOUR,
        "/api/messages/recall",
        &[("conversation", "c1"), ("message", "m0004")],
    );
    assert_eq!(status, 200);
    cw_internet::merge(
        &mut state,
        &json!({"conversations": {"c1": {"messages": {"m0005": {
            "id": "m0005", "from": "omar", "side": "buyer", "tick": 4 * DAY, "text": "Thanks.", "reply_to": "m0004"}}}}}),
    );
    let (_, thread) = get(&mut state, "lin", &format!("{CHAT}?c=c1"));
    assert_eq!(
        text(&thread, "msg-m0005-quote"),
        "Lin Wei: This message was recalled."
    );
    // Two lines by one person in one minute are told apart by every control's label.
    cw_internet::merge(
        &mut state,
        &json!({"conversations": {"c1": {"messages": {"m0006": {
            "id": "m0006", "from": "omar", "side": "buyer", "tick": 4 * DAY, "text": "And the brackets."}}}}}),
    );
    let (_, thread) = get(&mut state, "lin", &format!("{CHAT}?c=c1"));
    assert_eq!(
        text(&thread, "msg-m0005-reply"),
        "Reply to Omar Haddad's message of Sep 21, 2026, 09:00"
    );
    assert_eq!(
        text(&thread, "msg-m0006-reply"),
        "Reply to Omar Haddad's message of Sep 21, 2026, 09:00 (2)"
    );
}

/// A reader marks someone else's message helpful or not, changes the mark and takes it
/// back; the buyer rates the service once the store has answered.
#[test]
fn readers_mark_messages_and_the_buyer_rates_the_service() {
    let mut state = load();
    let (_, thread) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(
        attr(&thread, "helpful-m0002", "action"),
        "/api/messages/feedback"
    );
    assert_eq!(
        text(&thread, "helpful-m0002-go"),
        "Helpful: Lin Wei's message of Sep 17, 2026, 11:00"
    );
    assert_eq!(
        text(&thread, "unhelpful-m0002-go"),
        "Not helpful: Lin Wei's message of Sep 17, 2026, 11:00"
    );
    assert!(!has(&thread, "helpful-m0001"), "not one's own message");
    assert!(!has(&thread, "msg-m0002-marks"));
    let mark = |state: &mut Value, who: &str, message: &str, mark: &str| {
        post(
            state,
            who,
            3 * DAY,
            "/api/messages/feedback",
            &[("conversation", "c1"), ("message", message), ("mark", mark)],
        )
    };
    let (status, marked) = mark(&mut state, "omar", "m0002", "helpful");
    assert_eq!(status, 200);
    assert_eq!(
        text(&marked, "msg-m0002-marks"),
        "Helpful 1 · Not helpful 0"
    );
    assert_eq!(
        text(&marked, "helpful-m0002-go"),
        "Take back \"Helpful\": Lin Wei's message of Sep 17, 2026, 11:00"
    );
    // The writer sees the count; a second reader adds theirs; one mark per reader.
    call(
        &mut state,
        "omar",
        3 * DAY,
        "/api/conversations/c1/members",
        &json!({"person": "dana"}),
    );
    let (_, marked) = mark(&mut state, "dana", "m0002", "unhelpful");
    assert_eq!(
        text(&marked, "msg-m0002-marks"),
        "Helpful 1 · Not helpful 1"
    );
    let (_, changed) = mark(&mut state, "omar", "m0002", "unhelpful");
    assert_eq!(
        text(&changed, "msg-m0002-marks"),
        "Helpful 0 · Not helpful 2"
    );
    let (_, theirs) = get(&mut state, "lin", &format!("{CHAT}?c=c1"));
    assert_eq!(
        text(&theirs, "msg-m0002-marks"),
        "Helpful 0 · Not helpful 2"
    );
    assert!(!has(&theirs, "helpful-m0002"));
    assert_eq!(
        shop(&state).conversations["c1"].messages["m0002"].feedback,
        [
            ("dana".to_owned(), "unhelpful".to_owned()),
            ("omar".to_owned(), "unhelpful".to_owned())
        ]
        .into()
    );
    // Taking it back, as the page's own button sends it.
    assert_eq!(
        attr(&changed, "unhelpful-m0002", "action"),
        "/api/messages/feedback"
    );
    let (status, answer) = call(
        &mut state,
        "omar",
        3 * DAY,
        "/api/messages/feedback",
        &json!({"conversation": "c1", "message": "m0002", "mark": "none"}),
    );
    assert_eq!(status, 200);
    assert_eq!(answer["feedback"], json!({"dana": "unhelpful"}));
    for (who, message, what, why) in [
        ("lin", "m0002", "helpful", "one's own message"),
        ("eve", "m0002", "helpful", "not in the conversation"),
        ("omar", "m0002", "brilliant", "not a mark"),
        ("omar", "m0077", "helpful", "no such message"),
    ] {
        assert_eq!(mark(&mut state, who, message, what).0, 400, "{why}");
    }

    // The rating: the buyer's, 1 to 5, once someone of the store has answered.
    let (_, thread) = get(&mut state, "omar", &format!("{CHAT}?c=c1&show=rate"));
    assert_eq!(
        text(&thread, "rating"),
        "You have not rated the service yet."
    );
    assert_eq!(
        attr(&thread, "rate-4", "action"),
        "/api/conversations/c1/rate"
    );
    assert_eq!(text(&thread, "rate-4-go"), "Rate the service 4 of 5");
    let (status, rated) = post(
        &mut state,
        "omar",
        3 * DAY,
        "/api/conversations/c1/rate",
        &[("stars", "4")],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&rated, "rating"),
        "You rated the service 4 of 5 on Sep 20, 2026."
    );
    let s = shop(&state);
    assert_eq!(
        (s.conversations["c1"].rating, s.conversations["c1"].rated),
        (4, 3 * DAY)
    );
    let (_, theirs) = get(&mut state, "lin", &format!("{CHAT}?c=c1"));
    assert_eq!(
        text(&theirs, "chat-rating"),
        "The buyer rated the service 4 of 5"
    );
    assert!(!has(&theirs, "chat-rate"), "the store rates nothing");
    let (status, answer) = call(
        &mut state,
        "omar",
        4 * DAY,
        "/api/conversations/c1/rate",
        &json!({"stars": 2}),
    );
    assert_eq!((status, &answer["rating"]), (200, &json!(2)));
    for (who, stars) in [
        ("omar", 0),
        ("omar", 6),
        ("lin", 5),
        ("dana", 5),
        ("eve", 5),
    ] {
        let (status, _) = call(
            &mut state,
            who,
            4 * DAY,
            "/api/conversations/c1/rate",
            &json!({"stars": stars}),
        );
        assert_eq!(status, 400, "{who} {stars}");
    }
    // A conversation nobody of the store answered in cannot be rated yet.
    let (_, opened) = call(
        &mut state,
        "eve",
        4 * DAY,
        "/api/messages",
        &json!({"supplier": "corvane", "text": "Hello?"}),
    );
    let id = opened["conversation"].as_str().unwrap().to_owned();
    let (_, thread) = get(&mut state, "eve", &format!("{CHAT}?c={id}"));
    assert!(!has(&thread, "chat-rate"));
    let (status, answer) = call(
        &mut state,
        "eve",
        4 * DAY,
        &format!("/api/conversations/{id}/rate"),
        &json!({"stars": 5}),
    );
    assert_eq!(status, 400);
    assert_eq!(answer["error"], "the supplier has not answered yet");
}

/// A store sets a welcome message and an auto-reply. The welcome is the first line of a
/// conversation a buyer opens; the auto-reply answers a buyer's first message once, while
/// nobody of the store has; both are marked automatic.
#[test]
fn a_store_sets_a_welcome_message_and_an_auto_reply() {
    let mut state = load();
    let (status, page) = get(
        &mut state,
        "lin",
        &format!("{HOST}/seller/messenger-settings"),
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "mset-saved"),
        "Welcome message: off. Auto-reply: off."
    );
    assert_eq!(
        attr(&page, "mset", "action"),
        "/api/seller/messenger-settings"
    );
    assert_eq!(attr(&page, "mset-welcome", "name"), "welcome");
    assert_eq!(attr(&page, "mset-auto", "name"), "auto_reply");
    let (_, inbox) = get(&mut state, "lin", CHAT);
    assert_eq!(
        attr(&inbox, "chat-settings", "action"),
        "/seller/messenger-settings"
    );
    let (_, inbox) = get(&mut state, "omar", CHAT);
    assert!(!has(&inbox, "chat-settings"));
    let (status, saved) = post(
        &mut state,
        "lin",
        3 * DAY,
        "/api/seller/messenger-settings",
        &[
            (
                "welcome",
                "Welcome to Corvane. Tell us the motor, the quantity and the port.",
            ),
            (
                "auto_reply",
                "Thank you. We answer within 6 hours on working days.",
            ),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&saved, "mset-saved"),
        "Welcome message: on. Auto-reply: on."
    );
    assert_eq!(
        attr(&saved, "mset-auto", "value"),
        "Thank you. We answer within 6 hours on working days."
    );
    assert_eq!(
        api(&mut state, "lin", "/api/seller/messenger-settings")["welcome"],
        "Welcome to Corvane. Tell us the motor, the quantity and the port."
    );
    // Someone with no store sets nothing and is shown the way to one.
    let (status, _) = post(
        &mut state,
        "omar",
        3 * DAY,
        "/api/seller/messenger-settings",
        &[("welcome", "Hi")],
    );
    assert_eq!(status, 400);
    let (status, page) = get(
        &mut state,
        "omar",
        &format!("{HOST}/seller/messenger-settings"),
    );
    assert_eq!(status, 200);
    assert_eq!(attr(&page, "mset-open", "href"), "/seller/start");

    // Eve opens a conversation: the welcome, her line, the auto-reply.
    let (status, sent) = post(
        &mut state,
        "eve",
        3 * DAY + HOUR,
        "/api/messages",
        &[
            ("supplier", "corvane"),
            ("text", "Do you make a 750 W servo?"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&sent, "msg-m0001-text"),
        "Welcome to Corvane. Tell us the motor, the quantity and the port."
    );
    assert_eq!(
        text(&sent, "msg-m0001-from"),
        "Tomas Ilves · Sep 20, 2026, 10:00"
    );
    assert_eq!(text(&sent, "msg-m0001-auto"), "Automatic message");
    assert_eq!(text(&sent, "msg-m0002-text"), "Do you make a 750 W servo?");
    assert!(!has(&sent, "msg-m0002-auto"));
    assert_eq!(
        text(&sent, "msg-m0003-text"),
        "Thank you. We answer within 6 hours on working days."
    );
    assert_eq!(text(&sent, "msg-m0003-auto"), "Automatic message");
    let s = shop(&state);
    let c = &s.conversations["c2"];
    assert_eq!(
        c.messages
            .values()
            .map(|m| (m.side.as_str(), m.auto, m.from.as_str()))
            .collect::<Vec<_>>(),
        [
            ("supplier", true, ""),
            ("buyer", false, "eve"),
            ("supplier", true, "")
        ]
    );
    // Her second message gets no second auto-reply, and the store still has one to answer.
    let (_, answer) = call(
        &mut state,
        "eve",
        3 * DAY + 2 * HOUR,
        "/api/messages",
        &json!({"conversation": "c2", "text": "For a conveyor."}),
    );
    assert_eq!(answer["message"]["id"], "m0004");
    assert_eq!(shop(&state).conversations["c2"].messages.len(), 4);
    assert_eq!(unread(&mut state, "lin"), 2);
    // An automatic line is no answer: the service cannot be rated on it.
    let (_, thread) = get(&mut state, "eve", &format!("{CHAT}?c=c2"));
    assert!(!has(&thread, "chat-rate"));

    // In a conversation someone of the store already answered in, nothing is automatic;
    // and with the lines turned off, a new conversation starts with the buyer's own.
    let (_, answer) = call(
        &mut state,
        "omar",
        3 * DAY + 2 * HOUR,
        "/api/messages",
        &json!({"conversation": "c1", "text": "One more question."}),
    );
    assert_eq!(answer["message"]["id"], "m0003");
    assert_eq!(shop(&state).conversations["c1"].messages.len(), 3);
    // The store has not written in this one: a buyer's first message there is answered.
    cw_internet::merge(
        &mut state,
        &json!({"conversations": {"c7": {"id": "c7", "buyer": "dana", "supplier": "corvane"}}}),
    );
    call(
        &mut state,
        "dana",
        3 * DAY + 2 * HOUR,
        "/api/messages",
        &json!({"conversation": "c7", "text": "Hello."}),
    );
    let s = shop(&state);
    let lines: Vec<_> = s.conversations["c7"]
        .messages
        .values()
        .map(|m| m.auto)
        .collect();
    assert_eq!(
        lines,
        [false, true],
        "no welcome in a conversation that existed"
    );
    let (status, _) = call(
        &mut state,
        "lin",
        3 * DAY + 3 * HOUR,
        "/api/seller/messenger-settings",
        &json!({"welcome": "", "auto_reply": ""}),
    );
    assert_eq!(status, 200);
    let (_, opened) = call(
        &mut state,
        "wei",
        3 * DAY + 3 * HOUR,
        "/api/messages",
        &json!({"supplier": "corvane", "text": "Hello."}),
    );
    assert_eq!(opened["message"]["id"], "m0001");
    let id = opened["conversation"].as_str().unwrap();
    assert_eq!(shop(&state).conversations[id].messages.len(), 1);
    let long = "x".repeat(501);
    let (status, _) = call(
        &mut state,
        "lin",
        3 * DAY + 3 * HOUR,
        "/api/seller/messenger-settings",
        &json!({"welcome": long}),
    );
    assert_eq!(status, 400);
}

/// A state that uses none of this serialises as it did: no new key appears.
#[test]
fn a_plain_conversation_carries_no_new_fields() {
    let mut state = load();
    post(
        &mut state,
        "omar",
        3 * DAY,
        "/api/messages",
        &[("conversation", "c1"), ("text", "Plain words.")],
    );
    let m = &state["conversations"]["c1"]["messages"]["m0003"];
    for key in ["attachment", "card", "reply_to", "feedback", "auto"] {
        assert!(m.get(key).is_none(), "{key}");
    }
    for key in ["members", "title", "rating", "rated"] {
        assert!(state["conversations"]["c1"].get(key).is_none(), "{key}");
    }
    assert!(state["suppliers"]["corvane"].get("messenger").is_none());
    assert!(state.get("documents").is_none());
}
