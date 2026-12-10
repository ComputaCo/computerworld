//! The people on alibaba.com whom a language model decides for, AI Mode, and the mail the
//! site sends. No model is called here: each reply is a recorded one, told to the site the
//! way the world's owner tells it (`on_told`), which is also how a replay
//! tells it. What is checked is everything the site does around a reply: when a person
//! looks, what they are asked, and what their answer does.
use cw_protocol::{HttpRequest, HttpResponse};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_shop::{ShopService, ShopState};
use serde_json::{json, Value};

const HOST: &str = "http://www.alibaba.com";
const CHAT: &str = "http://message.alibaba.com/message/messenger.htm";
const MINUTE: u64 = 60_000_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

fn ctx(actor: &str, tick: u64) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: format!("{actor}-pc"),
        tick,
        seed: 1,
        instance: "alibaba".into(),
    }
}
/// The site as the internet seeds it, with a buyer (`omar`) and a store run by a person
/// of this world (`lin`, Corvane).
fn load() -> Value {
    load_with(false)
}
/// And, when asked for, one buyer a model decides for, who writes to Lin's store.
fn load_with(buyer: bool) -> Value {
    let seed: Value =
        serde_json::from_str(cw_service_common::reference::reference_site_json("alibaba")).unwrap();
    let mut state = seed["initial_state"].clone();
    cw_internet::merge(
        &mut state,
        &json!({
            "suppliers": {"corvane": {"members": ["lin"]}},
            "accounts": {
                "omar": {"name": "Omar Haddad", "company": "Halyard Robotics", "country": "US",
                         "postcode": "94607", "email": "omar@halyardrobotics.example",
                         "terms_limit_cents": 5000000, "terms_days": 30,
                         "payment_method": "Northwind card ending 4417"},
                "lin": {"name": "Lin Wei", "company": "Corvane Motion Technology Co., Ltd.",
                        "email": "lin.wei@corvane.example"},
                "renata": {"name": "Renata Hollis", "company": "Kestrel Field Robotics", "country": "US",
                           "terms_limit_cents": 5000000, "terms_days": 30}
            },
        }),
    );
    if buyer {
        cw_internet::merge(
            &mut state,
            &json!({"people": {"personas": {"renata": {
                "role": "buyer", "temperament": "Direct and busy.", "honesty": 85,
                "responsiveness": 100, "reliability": 80, "utc_offset_minutes": -300,
                "hours": [9, 17], "workdays": [1, 2, 3, 4, 5], "writes": "en",
                "brief": "You need 40 servo sets (listing servo-motor-400w) at $112 or less.",
                "opens_with": "corvane", "opens_about": "servo-motor-400w", "opens_after_hours": 2
            }}}}),
        );
    }
    ShopService
        .initialize(state, &ctx("omar", 0))
        .expect("the seed loads")
}
fn shop(state: &Value) -> ShopState {
    serde_json::from_value(state.clone()).unwrap()
}
fn post(
    state: &mut Value,
    actor: &str,
    tick: u64,
    path: &str,
    body: Value,
) -> (u16, Value, Vec<ServiceEffect>) {
    let request = HttpRequest::json("POST", format!("{HOST}{path}"), &body).unwrap();
    let t = ShopService
        .handle_with_effects(state, &ctx(actor, tick), &request)
        .unwrap();
    (
        t.response.status,
        serde_json::from_slice(&t.response.body).unwrap_or(Value::Null),
        t.effects,
    )
}
fn page(state: &mut Value, actor: &str, tick: u64, url: &str) -> String {
    let r = ShopService
        .handle(state, &ctx(actor, tick), &HttpRequest::get(url))
        .unwrap();
    assert_eq!(r.status, 200, "{url}");
    let body = String::from_utf8(r.body).unwrap();
    cw_service_common::html::validate_strict(&body).unwrap_or_else(|e| panic!("{e}"));
    body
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
/// What the world's owner tells the site: `wake`, or a model's reply to an ask.
fn tell(state: &mut Value, tick: u64, token: &str, data: Value) -> Vec<ServiceEffect> {
    ShopService
        .on_told(state, &ctx("service:alibaba", tick), token, &data)
        .unwrap()
}
fn wake(state: &mut Value, tick: u64) {
    tell(state, tick, "wake", json!({}));
}
/// The one open question, and its id.
fn asked(state: &Value) -> (String, Value) {
    let asks = state["asks"].as_object().cloned().unwrap_or_default();
    assert_eq!(asks.len(), 1, "one question is open: {:?}", asks.keys());
    let (id, ask) = asks.into_iter().next().unwrap();
    (id, ask)
}
fn answer(state: &mut Value, tick: u64, reply: Value) -> Vec<ServiceEffect> {
    let (id, ask) = asked(state);
    // As the world's owner tells it: on behalf of the person the question names, if any.
    let actor = ask["as"].as_str().unwrap_or("service:alibaba").to_owned();
    ShopService
        .on_told(
            state,
            &ctx(&actor, tick),
            &format!("ask:{id}"),
            &json!({"reply": reply.to_string()}),
        )
        .unwrap()
}
/// The letters among a transition's effects: (mail host, the letter).
fn letters(effects: &[ServiceEffect]) -> Vec<(String, Value)> {
    effects
        .iter()
        .filter_map(|e| match e {
            ServiceEffect::HttpAsService {
                request,
                reply_token,
            } if reply_token.starts_with("mail:") => Some((
                request.url.clone(),
                serde_json::from_slice(&request.body).unwrap(),
            )),
            _ => None,
        })
        .collect()
}
/// A persona's local hour and weekday (0 is Sunday) at a tick: the world's clock starts on
/// Thursday at 09:00, seven hours behind UTC.
fn local_hour(tick: u64, utc_offset_minutes: i64) -> (u64, u64) {
    let minutes = (tick / MINUTE) as i64 + 9 * 60 + utc_offset_minutes + 420;
    (
        (4 + minutes.div_euclid(1440)).rem_euclid(7) as u64,
        (minutes.rem_euclid(1440) / 60) as u64,
    )
}

/// A buyer writes to a supplier a model decides for. The supplier looks during working
/// hours in China after a delay, negotiates, is held to the price the manager signs, and
/// sends a quotation the buyer can order at, with a catalogue and a picture as files; and,
/// once there is an order, its proforma invoice.
#[test]
fn a_supplier_negotiates_and_sends_a_quotation_with_files() {
    let mut state = load();
    // Thursday 19:00 in the world is Friday 10:00 in China: Brightquay's person is at work.
    let t0 = 10 * HOUR;
    let (status, sent, effects) = post(
        &mut state,
        "omar",
        t0,
        "/api/messages",
        json!({"supplier": "brightquay", "product": "led-driver-60w",
               "text": "Hi, what is your best price for 500 of the 60W drivers, and the lead time?"}),
    );
    assert_eq!(status, 200);
    let conversation = sent["conversation"].as_str().unwrap().to_owned();
    assert!(
        letters(&effects).is_empty(),
        "a persona has no mailbox to notify"
    );
    let turn = shop(&state).people.turns["brightquay-sales|omar"].clone();
    assert!(turn.quiet_on.is_empty(), "this message is answered");
    assert!(
        turn.due > t0 + MINUTE && turn.due < t0 + HOUR,
        "a quick person: {}",
        (turn.due - t0) / MINUTE
    );

    // Before the hour comes nothing is asked; when it comes, one question is.
    wake(&mut state, turn.due - MINUTE);
    assert!(state.get("asks").is_none());
    let chat_url = format!("{CHAT}?c={conversation}");
    assert_eq!(
        text(&page(&mut state, "omar", t0, &chat_url), "msg-m0001-state"),
        "Unread"
    );
    wake(&mut state, turn.due);
    let (_, ask) = asked(&state);
    assert_eq!(ask["purpose"], "turn:brightquay-sales|omar");
    let system = ask["messages"][0]["content"].as_str().unwrap();
    let user = ask["messages"][1]["content"].as_str().unwrap();
    assert!(system.starts_with(
        "You are Mei Tanaka-Lowe, in sales at Brightquay Lighting Co., Ltd. (Guangdong, CN)."
    ));
    assert!(system.contains("led-driver-60w | 60W Constant Current LED Driver, IP67, 0-10V Dimmable | unit: piece | minimum order 5 | price by quantity: 5+ at $13.80, 100+ at $12.90, 500+ at $12.30"));
    assert!(system.contains("the lowest unit price your manager signs is 88 percent"));
    assert!(
        system.contains("It is now Fri Sep 18, 2026, 10:"),
        "their own clock: {system}"
    );
    assert!(system.contains("The buyer: Omar Haddad, Halyard Robotics, US."));
    assert!(
        system.contains("{\"action\": \"ship\", \"order\": \"<order id>\""),
        "what a seller may do"
    );
    assert!(
        !system.contains("\"action\": \"pay\""),
        "and not what a buyer may"
    );
    assert!(user.contains("Omar Haddad: Hi, what is your best price for 500"));
    assert!(user.ends_with("Why you are looking now: They wrote to you."));
    assert_eq!(
        text(
            &page(&mut state, "omar", turn.due, &chat_url),
            "msg-m0001-state"
        ),
        "Read",
        "looking is reading"
    );

    // The reply: two lines, a quotation, the catalogue and a picture.
    let t1 = turn.due + 2 * MINUTE;
    let effects = answer(
        &mut state,
        t1,
        json!({
            "say": [{"text": "Hello Omar! For 500 pcs I can do $12.10, 10 days after payment.", "lang": "en", "english": ""},
                    {"text": "Quotation and our catalogue attached.", "lang": "en", "english": ""}],
            "quotation": {"lines": [{"listing": "led-driver-60w", "qty": 500, "unit_price": "12.10"}],
                          "incoterm": "FOB Shenzhen", "shipping": "", "lead_days": 10, "deposit_percent": 30,
                          "valid_days": 7, "notes": "Five-year warranty."},
            "attach": ["catalogue", "photo:led-driver-60w", "photo:no-such-listing"],
            "do": [], "follow_up_hours": 24, "why": "Open near the tier price."
        }),
    );
    let s = shop(&state);
    assert!(s.asks.is_empty());
    let lines: Vec<_> = s.conversations[&conversation].messages.values().collect();
    assert_eq!(
        lines.len(),
        5,
        "his line, her two, the picture, the quotation"
    );
    assert_eq!(
        (lines[1].from.as_str(), lines[1].tick),
        ("brightquay-sales", t1)
    );
    let file = lines[2]
        .attachment
        .as_ref()
        .expect("the last line carries the first file");
    assert_eq!(
        (file.name.as_str(), file.mime.as_str()),
        ("brightquay-Catalogue.pdf", "application/pdf")
    );
    let picture = lines[3]
        .attachment
        .as_ref()
        .expect("the second file follows alone");
    assert_eq!(
        (
            lines[3].text.as_str(),
            picture.name.as_str(),
            picture.mime.as_str()
        ),
        ("", "led-driver-60w.png", "image/png")
    );
    let card = lines[4]
        .card
        .as_ref()
        .expect("the quotation is a card in the chat");
    assert_eq!(
        (card.kind.as_str(), card.id.as_str()),
        ("quotation", "QT-1")
    );
    let doc = &s.documents["QT-1"];
    assert_eq!(
        (doc.by.as_str(), doc.buyer.as_str(), doc.supplier.as_str()),
        ("brightquay-sales", "omar", "brightquay")
    );
    assert_eq!(
        (
            doc.lines[0].product.as_str(),
            doc.lines[0].qty,
            doc.lines[0].price_cents
        ),
        ("led-driver-60w", 500, 1210)
    );
    assert_eq!(
        (doc.incoterm.as_str(), doc.lead_days, doc.deposit_percent),
        ("FOB", 10, 30)
    );
    assert_eq!(
        doc.notes, "FOB Shenzhen. Five-year warranty.",
        "the port stays with the term"
    );
    assert_eq!(doc.valid_until, t1 + 7 * DAY);
    let turn = &s.people.turns["brightquay-sales|omar"];
    assert_eq!(
        turn.problems,
        ["attach: \"photo:no-such-listing\" is not a file of this store"]
    );
    assert_eq!(turn.follow_at, t1 + 24 * HOUR);
    // Omar is told by mail of each message, with what it carries.
    let mail = letters(&effects);
    assert_eq!(mail.len(), 4);
    assert_eq!(mail[0].0, "http://mail.google.com/api/messages");
    assert_eq!(mail[0].1["from"], "no-reply@alibaba.com");
    assert_eq!(mail[0].1["to"], json!(["omar@halyardrobotics.example"]));
    assert!(mail
        .iter()
        .all(|(_, m)| m["subject"] == "New message from Mei Tanaka-Lowe"));
    assert!(mail[1].1["body"]
        .as_str()
        .unwrap()
        .contains("[File: brightquay-Catalogue.pdf]"));
    assert!(mail[3].1["body"]
        .as_str()
        .unwrap()
        .contains("[quotation QT-1]"));

    // The page shows the files and the quotation; the files are real files, for the two ends only.
    let chat = page(&mut state, "omar", t1, &chat_url);
    assert!(text(&chat, "msg-m0003-file").starts_with("brightquay-Catalogue.pdf ("));
    assert_eq!(
        attr(&chat, "msg-m0003-file", "download"),
        "brightquay-Catalogue.pdf"
    );
    assert!(text(&chat, "msg-m0004-file").starts_with("led-driver-60w.png ("));
    assert!(text(&chat, "msg-m0005-card").starts_with("Quotation QT-1 · Total $6050.00"));
    let fetch = |state: &mut Value, actor: &str, message: &str| {
        ShopService
            .handle(
                state,
                &ctx(actor, t1),
                &HttpRequest::get(format!("{HOST}/message/file/{conversation}/{message}")),
            )
            .unwrap()
    };
    let catalogue = fetch(&mut state, "omar", "m0003");
    assert_eq!(catalogue.headers["content-type"], "application/pdf");
    let pdf = String::from_utf8(catalogue.body).unwrap();
    assert!(pdf.starts_with("%PDF-1.4"));
    assert!(pdf.contains("(Brightquay Lighting Co., Ltd. - Product catalogue)"));
    assert!(
        pdf.contains("(Price by quantity \\(USD\\): 5+ at $13.80, 100+ at $12.90, 500+ at $12.30)")
    );
    let photo = fetch(&mut state, "omar", "m0004");
    assert_eq!(photo.headers["content-type"], "image/png");
    assert_eq!(&photo.body[1..4], b"PNG");
    assert_eq!(
        fetch(&mut state, "lin", "m0003").status,
        404,
        "another store's person"
    );

    // Omar pushes far below the floor. The manager sends the first answer back; the second holds.
    let t2 = t1 + 20 * MINUTE;
    post(
        &mut state,
        "omar",
        t2,
        "/api/messages",
        json!({"conversation": conversation, "text": "Too high. $9.00 and I order today."}),
    );
    let s = shop(&state);
    let turn = &s.people.turns["brightquay-sales|omar"];
    assert_eq!(
        turn.follow_at, 0,
        "he answered, so there is nothing to chase"
    );
    let due = turn.due;
    wake(&mut state, due);
    let quote = |price: Value| {
        json!({"lines": [{"listing": "led-driver-60w", "qty": 500, "unit_price": price}], "incoterm": "FOB",
               "lead_days": 10, "deposit_percent": 0, "valid_days": 3, "notes": "Payment in advance."})
    };
    answer(
        &mut state,
        due,
        json!({"say": [{"text": "OK, $9.00 for you.", "lang": "en", "english": ""}], "quotation": quote(json!(9)),
               "attach": [], "do": [], "follow_up_hours": null, "why": "Close it."}),
    );
    let (_, again) = asked(&state);
    assert_eq!(
        again["messages"].as_array().unwrap().len(),
        4,
        "the same question, the refused answer, and why"
    );
    assert_eq!(
        again["messages"][3]["content"],
        "Your manager did not sign that quotation: $9.00 per piece is below what the company accepts for 500 of them. The lowest is $10.82. Answer again in the same form."
    );
    assert_eq!(
        shop(&state).conversations[&conversation].messages.len(),
        6,
        "nothing of the refused answer was sent"
    );
    answer(
        &mut state,
        due + MINUTE,
        json!({"say": [{"text": "Sorry Omar, $9.00 is under our cost. Best is $11.00 with payment in advance.", "lang": "en", "english": ""}],
               "quotation": quote(json!("11.00")), "attach": [], "do": [], "follow_up_hours": null, "why": "Hold above the floor."}),
    );
    let s = shop(&state);
    assert_eq!(s.documents["QT-2"].lines[0].price_cents, 1100);
    assert_eq!(s.documents.len(), 2);

    // The quotation is one the buyer orders at. The supplier hears of the order and of its
    // payment, plans the day it is made, and sends the proforma invoice when asked.
    let t3 = due + HOUR;
    let (status, order, _) = post(
        &mut state,
        "omar",
        t3,
        "/api/documents/QT-2/order",
        json!({}),
    );
    assert_eq!(
        (status, order["total_cents"].as_u64()),
        (200, Some(550_000))
    );
    let id = order["id"].as_str().unwrap().to_owned();
    assert_eq!(
        post(
            &mut state,
            "omar",
            t3,
            &format!("/api/orders/{id}/pay"),
            json!({"method": "terms"})
        )
        .0,
        200
    );
    post(
        &mut state,
        "omar",
        t3,
        "/api/messages",
        json!({"conversation": conversation, "text": "Ordered and paid. Please send the proforma invoice."}),
    );
    let s = shop(&state);
    let turn = &s.people.turns["brightquay-sales|omar"];
    assert!(
        turn.reasons
            .iter()
            .any(|r| r.contains("is now: To be shipped.")),
        "{:?}",
        turn.reasons
    );
    assert!(
        turn.plans[&format!("ship:{id}")] >= t3 + 7 * DAY,
        "the listing's lead time is seven days"
    );
    let due = turn.due;
    wake(&mut state, due);
    let (_, ask) = asked(&state);
    assert!(ask["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains(&format!(
            "- Order {id} of Sep 17, 2026, status To be shipped: "
        )));
    answer(
        &mut state,
        due,
        json!({"say": [{"text": "Thank you Omar, invoice attached.", "lang": "en", "english": ""}], "quotation": null, "attach": [],
               "do": [{"action": "invoice", "order": id}, {"action": "pay", "order": id}], "follow_up_hours": null, "why": ""}),
    );
    let s = shop(&state);
    let invoice = s
        .documents
        .values()
        .find(|d| d.kind == "invoice")
        .expect("the proforma invoice");
    assert_eq!(
        (invoice.order.as_str(), invoice.total_cents()),
        (id.as_str(), 550_000)
    );
    assert_eq!(
        s.people.turns["brightquay-sales|omar"].problems,
        ["do pay: not something this person can do"]
    );
}

/// A person who writes Chinese: the site's Translate shows the English the person meant,
/// and a message nobody translated is translated when Translate is pressed.
#[test]
fn chinese_text_and_translate() {
    let mut state = load();
    // Tessolin's person writes Chinese and answers slowly.
    let t0 = 10 * HOUR;
    let mut sent = None;
    // A slow person lets some messages pass; write until one is taken up.
    for n in 0..6 {
        let (_, v, _) = post(
            &mut state,
            "omar",
            t0 + n,
            "/api/messages",
            json!({"supplier": "tessolin", "product": "", "text": "Do you make merino beanies with a woven label? 300 pieces."}),
        );
        sent = Some(v["conversation"].as_str().unwrap().to_owned());
        if shop(&state).people.turns["tessolin-sales|omar"].due > 0 {
            break;
        }
    }
    let conversation = sent.unwrap();
    let due = shop(&state).people.turns["tessolin-sales|omar"].due;
    assert!(
        due > t0 + 30 * MINUTE,
        "a slow person takes their time: {} minutes",
        (due - t0) / MINUTE
    );
    let (weekday, hour) = local_hour(due, 480);
    assert!(
        (9..17).contains(&hour) && (1..=6).contains(&weekday),
        "at work in China: day {weekday}, {hour}h"
    );
    wake(&mut state, due);
    let (_, ask) = asked(&state);
    assert!(ask["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("You write in Simplified Chinese; you read English well enough."));
    answer(
        &mut state,
        due,
        json!({"say": [{"text": "您好，可以做。300件含织唛，单价4.80美元，交期20天。", "lang": "zh",
                         "english": "Hello, yes we can. 300 pieces with a woven label, $4.80 each, 20 days lead time."},
                        {"text": "Sample 3 days.", "lang": "en", "english": ""}],
               "quotation": null, "proforma": false, "attach": [], "do": [], "follow_up_hours": null, "why": "Answer the question."}),
    );
    let s = shop(&state);
    let theirs: Vec<_> = s.conversations[&conversation]
        .messages
        .values()
        .filter(|m| m.side == "supplier")
        .cloned()
        .collect();
    assert_eq!(theirs[0].lang, "zh");
    assert_eq!(
        theirs[0].translation,
        "Hello, yes we can. 300 pieces with a woven label, $4.80 each, 20 days lead time."
    );
    assert!(theirs[1].translation.is_empty());
    let (zh, en) = (theirs[0].id.clone(), theirs[1].id.clone());
    let chat = page(&mut state, "omar", due, &format!("{CHAT}?c={conversation}"));
    assert_eq!(
        text(&chat, &format!("msg-{zh}-text")),
        "您好，可以做。300件含织唛，单价4.80美元，交期20天。"
    );
    assert!(
        !has(&chat, &format!("msg-{zh}-tr")),
        "the translation shows when it is asked for"
    );
    let shown = page(
        &mut state,
        "omar",
        due,
        &format!(
            "{CHAT}{}",
            attr(&chat, &format!("msg-{zh}-translate"), "href")
                .trim_start_matches("/message/messenger.htm")
        ),
    );
    assert_eq!(
        text(&shown, &format!("msg-{zh}-tr")),
        "Hello, yes we can. 300 pieces with a woven label, $4.80 each, 20 days lead time."
    );

    // The English line has no translation: Translate asks for one.
    assert_eq!(
        attr(&chat, &format!("translate-{en}"), "action"),
        "/api/messages/translate"
    );
    let (status, _, _) = post(
        &mut state,
        "omar",
        due,
        "/api/messages/translate",
        json!({"conversation": conversation, "message": en}),
    );
    assert_eq!(status, 200);
    let (id, ask) = asked(&state);
    assert_eq!(ask["purpose"], format!("translate:{conversation}/{en}"));
    assert_eq!(ask["messages"][1]["content"], "Sample 3 days.");
    let waiting = page(&mut state, "omar", due, &format!("{CHAT}?c={conversation}"));
    assert_eq!(
        text(&waiting, &format!("msg-{en}-translating")),
        "Translating. Reload to see it."
    );
    // Asking twice asks once.
    post(
        &mut state,
        "omar",
        due,
        "/api/messages/translate",
        json!({"conversation": conversation, "message": en}),
    );
    assert_eq!(state["asks"].as_object().unwrap().len(), 1);
    tell(
        &mut state,
        due + MINUTE,
        &format!("ask:{id}"),
        json!({"reply": "{\"translation\": \"样品3天。\"}"}),
    );
    let done = page(
        &mut state,
        "omar",
        due + MINUTE,
        &format!("{CHAT}?c={conversation}&t={en}"),
    );
    assert_eq!(text(&done, &format!("msg-{en}-tr")), "样品3天。");
    // Someone who is not in the conversation cannot have it translated.
    assert_eq!(
        post(
            &mut state,
            "lin",
            due,
            "/api/messages/translate",
            json!({"conversation": conversation, "message": zh})
        )
        .0,
        400
    );
}

/// A slow supplier sometimes lets a message pass: no question is asked for it, and the
/// buyer's message stays unread. A reliable draw: the same seed, the same silence.
#[test]
fn a_supplier_goes_quiet_and_keeps_working_hours() {
    let run = || {
        let mut state = load();
        // Northmere answers in bursts: 25 of 100 for responsiveness.
        let mut quiet = Vec::new();
        let mut taken = Vec::new();
        for n in 0..24u64 {
            let buyer = format!("buyer{n}");
            // Around the clock, so some arrive in the night and at the weekend.
            let t = n * 7 * HOUR;
            let (status, sent, _) = post(
                &mut state,
                &buyer,
                t,
                "/api/messages",
                json!({"supplier": "northmere", "text": "Are the M8 anchor bolts in stock?"}),
            );
            assert_eq!(status, 200);
            let turn = shop(&state).people.turns[&format!("northmere-sales|{buyer}")].clone();
            if turn.quiet_on.is_empty() {
                assert!(turn.due > t);
                let (weekday, hour) = local_hour(turn.due, 480);
                assert!((10..17).contains(&hour), "{buyer}: looks at {hour}h");
                assert!(
                    (1..=6).contains(&weekday),
                    "{buyer}: looks on day {weekday}"
                );
                taken.push((buyer, turn.due));
            } else {
                assert_eq!(turn.due, 0);
                quiet.push((buyer, sent["conversation"].as_str().unwrap().to_owned()));
            }
        }
        // Two weeks on, every message that was taken up was asked about, and no other.
        wake(&mut state, 14 * DAY);
        let s = shop(&state);
        assert_eq!(s.asks.len(), taken.len());
        for (buyer, conversation) in &quiet {
            assert!(!s
                .asks
                .values()
                .any(|a| a.purpose == format!("turn:northmere-sales|{buyer}")));
            assert!(
                !s.conversations[conversation].messages["m0001"].read,
                "{buyer}'s message was never opened"
            );
        }
        (
            quiet.into_iter().map(|q| q.0).collect::<Vec<_>>(),
            taken,
            state,
        )
    };
    let (quiet, taken, state) = run();
    assert!(
        !quiet.is_empty() && quiet.len() < 12,
        "some pass, most do not: {quiet:?}"
    );
    let (again_quiet, again_taken, again) = run();
    assert_eq!((quiet, taken), (again_quiet, again_taken));
    assert_eq!(state, again, "the same seed gives the same people");
    // A reply that is nothing leaves the buyer without an answer, and the person at rest.
    let mut state = state;
    let (id, ask) = {
        let asks = state["asks"].as_object().unwrap();
        let (id, ask) = asks.iter().next().unwrap();
        (id.clone(), ask.clone())
    };
    let key = ask["purpose"]
        .as_str()
        .unwrap()
        .trim_start_matches("turn:")
        .to_owned();
    tell(
        &mut state,
        14 * DAY,
        &format!("ask:{id}"),
        json!({"reply": "{\"say\": [], \"why\": \"Not worth my time.\"}"}),
    );
    let s = shop(&state);
    let turn = &s.people.turns[&key];
    assert_eq!((turn.due, turn.follow_at, turn.ask.as_str()), (0, 0, ""));
    assert_eq!(
        s.conversations
            .values()
            .find(|c| c.buyer == turn.other)
            .unwrap()
            .messages
            .len(),
        1
    );
}

/// A person who wrote last and hears nothing writes again, twice at most.
#[test]
fn a_supplier_follows_up_after_silence() {
    let mut state = load();
    let t0 = 10 * HOUR;
    post(
        &mut state,
        "omar",
        t0,
        "/api/messages",
        json!({"supplier": "vantor", "text": "Price for 200 speakers?"}),
    );
    let due = shop(&state).people.turns["vantor-sales|omar"].due;
    wake(&mut state, due);
    let say = |text: &str, hours: u64| {
        json!({"say": [{"text": text, "lang": "en", "english": ""}], "quotation": null,
        "proforma": false, "attach": [], "do": [], "follow_up_hours": hours, "why": ""})
    };
    answer(
        &mut state,
        due,
        say("Hi Omar, $21.40 at 200. Shall I send a quotation?", 20),
    );
    let mut at = due + 20 * HOUR;
    for round in 1..=2 {
        wake(&mut state, at - HOUR);
        assert!(state.get("asks").is_none(), "not before its time");
        wake(&mut state, at);
        let turn = shop(&state).people.turns["vantor-sales|omar"].clone();
        assert_eq!(turn.follow_ups, round);
        let look = turn.due.max(at);
        wake(&mut state, look);
        let (_, ask) = asked(&state);
        assert!(ask["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("They have not answered your last message."));
        answer(
            &mut state,
            look,
            say(
                "Hello Omar, still interested? I can add free grilles this week.",
                24,
            ),
        );
        at = look + 24 * HOUR;
    }
    // A third time is once too many.
    wake(&mut state, at);
    wake(&mut state, at + DAY);
    assert!(state.get("asks").is_none());
    assert_eq!(
        shop(&state)
            .conversations
            .values()
            .next()
            .unwrap()
            .messages
            .len(),
        4
    );
}

/// A buyer a model decides for opens a conversation with a store a person runs, sends a
/// request, takes the quote, pays, and confirms receipt when the goods arrive.
#[test]
fn a_buyer_persona_opens_orders_and_receives() {
    let mut state = load_with(true);
    // Two hours in, at the buyer's desk: Thursday 11:00 world time is 13:00 in New York.
    wake(&mut state, HOUR);
    assert!(state.get("asks").is_none(), "her hour has not come");
    wake(&mut state, 2 * HOUR + 40 * MINUTE);
    let (_, ask) = asked(&state);
    let system = ask["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("You are Renata Hollis, a buyer at Kestrel Field Robotics (US)."));
    assert!(system.contains("What you are after (private, never quote it): You need 40 servo sets"));
    assert!(
        system.contains("\"action\": \"accept_quote\"") && !system.contains("\"action\": \"ship\"")
    );
    assert!(ask["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains("You have not written to this supplier yet."));
    let t = 3 * HOUR;
    let effects = answer(
        &mut state,
        t,
        json!({"say": [{"text": "Hello, I need 40 of your 400W servo sets. What can you do on price?", "lang": "en", "english": ""}],
               "do": [{"action": "request", "product": "servo-motor-400w", "qty": 40, "text": "Delivery in four weeks.", "target": 112}],
               "follow_up_hours": 24, "why": "Open with the quantity."}),
    );
    let s = shop(&state);
    let conversation = s
        .conversations
        .values()
        .find(|c| c.buyer == "renata")
        .unwrap()
        .clone();
    assert_eq!(conversation.supplier, "corvane");
    assert_eq!(
        conversation.messages.len(),
        2,
        "her line, and the request's own"
    );
    let inquiry = s
        .inquiries
        .values()
        .find(|i| i.buyer == "renata")
        .unwrap()
        .clone();
    assert_eq!(
        (inquiry.qty, inquiry.product.as_str(), inquiry.target_cents),
        (40, "servo-motor-400w", 11_200)
    );
    // Lin, who runs the store, is told by mail.
    let mail = letters(&effects);
    assert_eq!(mail.len(), 2);
    assert!(mail
        .iter()
        .all(|(_, m)| m["to"] == json!(["lin.wei@corvane.example"])
            && m["subject"] == "New message from Renata Hollis"));

    // Lin quotes; the buyer looks, takes the quote and, when she next looks, pays.
    let (status, _, _) = post(
        &mut state,
        "lin",
        t + HOUR,
        &format!("/api/inquiries/{}/quote", inquiry.id),
        json!({"price": "111.00", "text": "FOB Shanghai, 15 days.", "lead_days": 15}),
    );
    assert_eq!(status, 200);
    let due = shop(&state).people.turns["renata|corvane"].due;
    assert!(due > t + HOUR);
    wake(&mut state, due);
    let (_, ask) = asked(&state);
    let user = ask["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains(&format!("- Request {}: 40 set of 400W AC Servo Motor with Driver, 60mm Frame (Quoted), the buyer hopes for $112.00 each. The supplier quoted $111.00 per set: ", inquiry.id)), "{user}");
    assert!(user.contains("Lin Wei: Quote for rfq-1: $111.00 per set. FOB Shanghai, 15 days."));
    answer(
        &mut state,
        due,
        json!({"say": [{"text": "Deal. Ordering now.", "lang": "en", "english": ""}],
        "do": [{"action": "accept_quote", "inquiry": inquiry.id}], "follow_up_hours": null, "why": "Under my target."}),
    );
    let s = shop(&state);
    let order = s
        .orders
        .values()
        .find(|o| o.buyer == "renata")
        .unwrap()
        .clone();
    assert_eq!(
        (order.total_cents, order.status.as_str()),
        (444_000, "Unpaid")
    );
    assert_eq!(
        s.people.turns["renata|corvane"].due, 0,
        "her own order is not news to her"
    );
    post(
        &mut state,
        "lin",
        due + HOUR,
        "/api/messages",
        json!({"conversation": conversation.id, "text": "Thank you. We start when the payment is in."}),
    );
    let due = shop(&state).people.turns["renata|corvane"].due;
    wake(&mut state, due);
    let effects = answer(
        &mut state,
        due,
        json!({"say": [], "do": [{"action": "pay", "order": order.id, "method": "terms"}, {"action": "ship", "order": order.id}], "follow_up_hours": null, "why": "Pay."}),
    );
    let s = shop(&state);
    assert_eq!(s.orders[&order.id].status, "To be shipped");
    assert_eq!(
        s.payments.values().next().map(|p| (
            p.payer.as_str(),
            p.method.as_str(),
            p.status.as_str()
        )),
        Some(("renata", "terms", "paid"))
    );
    assert_eq!(
        s.people.turns["renata|corvane"].problems,
        ["do ship: not something this person can do"]
    );
    let mail = letters(&effects);
    assert_eq!(mail.len(), 1, "Lin hears that it is paid");
    assert_eq!(
        mail[0].1["subject"],
        format!("Order {}: To be shipped", order.id)
    );

    // Lin ships. The goods take days; when they arrive she is asked what she does.
    let shipped = due + 3 * DAY;
    let (status, _, _) = post(
        &mut state,
        "lin",
        shipped,
        &format!("/api/orders/{}/ship", order.id),
        json!({"tracking": "KX-771204"}),
    );
    assert_eq!(status, 200);
    let turn = shop(&state).people.turns["renata|corvane"].clone();
    let arrives = turn.plans[&format!("arrive:{}", order.id)];
    assert!((shipped + 3 * DAY..=shipped + 9 * DAY).contains(&arrives));
    // The news that it shipped is hers to read first.
    wake(&mut state, turn.due);
    answer(
        &mut state,
        turn.due,
        json!({"say": [{"text": "Thanks, got the tracking.", "lang": "en", "english": ""}], "do": [], "follow_up_hours": null, "why": ""}),
    );
    // Hour by hour from the day they arrive, until she is at her desk (a weekend may lie between).
    let mut at = arrives;
    while state.get("asks").is_none() {
        wake(&mut state, at);
        at += HOUR;
        assert!(at < arrives + 4 * DAY, "she never looked");
    }
    let (_, ask) = asked(&state);
    let user = ask["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains(&format!(
        "The shipment of order {} was delivered to you.",
        order.id
    )));
    assert!(
        user.contains(&format!("The goods of order {} arrived", order.id)),
        "what she found in the boxes: {user}"
    );
    answer(
        &mut state,
        at,
        json!({"say": [], "do": [{"action": "receive", "order": order.id},
        {"action": "review", "order": order.id, "stars": 5, "title": "As ordered", "body": "On time, well packed."}], "follow_up_hours": null, "why": ""}),
    );
    let s = shop(&state);
    assert_eq!(s.orders[&order.id].status, "Completed");
    assert!(s.orders[&order.id].reviewed);
    assert!(
        s.people.turns["renata|corvane"].problems.is_empty(),
        "{:?}",
        s.people.turns["renata|corvane"].problems
    );
}

/// AI Mode: the model calls the site's listing search, its supplier lookup and the web's
/// search engine, reads what each returns, and answers. The page shows the answer, what it
/// looked up, and the listings and suppliers it cites.
#[test]
fn ai_mode_answers_with_tool_calls() {
    let mut state = load();
    let t = 4 * DAY;
    let (status, asked_json, effects) = post(
        &mut state,
        "omar",
        t,
        "/api/ai",
        json!({"q": "200 servo motor sets for a rover, who is the supplier?"}),
    );
    assert_eq!((status, asked_json["turn"].as_u64()), (200, Some(0)));
    assert!(
        effects.is_empty(),
        "nothing leaves the site until the model asks for it"
    );
    let thinking = page(&mut state, "omar", t, &format!("{HOST}/ai"));
    assert_eq!(
        text(&thinking, "turn-0-state"),
        "Thinking. Reload the page to see the answer."
    );
    let (id, ask) = asked(&state);
    assert_eq!(ask["purpose"], "ai:omar:0");
    assert!(ask["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("{\"tool\": \"search_listings\""));
    assert!(ask["messages"][1]["content"]
        .as_str()
        .unwrap()
        .ends_with("The buyer asks: 200 servo motor sets for a rover, who is the supplier?"));
    assert!(ask["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains("The buyer: Halyard Robotics (US)."));

    // First tool: the site's listing search.
    tell(
        &mut state,
        t,
        &format!("ask:{id}"),
        json!({"reply": "{\"tool\": \"search_listings\", \"query\": \"servo motor\", \"category\": \"\"}"}),
    );
    let (id, ask) = asked(&state);
    let result = ask["messages"][3]["content"].as_str().unwrap();
    assert!(result.starts_with("Result of search_listings:\n{\"listings\":[{"));
    assert!(
        result.contains("\"id\":\"servo-motor-400w\"")
            && result.contains("\"supplier\":\"corvane\"")
    );
    assert!(
        result.contains("{\"from_qty\":100,\"unit_price\":\"$108.00\"}"),
        "{result}"
    );
    assert!(result.ends_with("Call another tool, or answer."));
    // Second: the supplier lookup.
    tell(
        &mut state,
        t,
        &format!("ask:{id}"),
        json!({"reply": "{\"tool\": \"supplier\", \"query\": \"corvane\"}"}),
    );
    let (id, ask) = asked(&state);
    let result = ask["messages"][5]["content"].as_str().unwrap();
    assert!(
        result.contains("\"name\":\"Corvane Motion Technology Co., Ltd.\"")
            && result.contains("\"location\":\"Jiangsu, CN\"")
    );
    // Third: the web. The request goes to the internet's search engine, and its answer comes back in.
    let effects = tell(
        &mut state,
        t,
        &format!("ask:{id}"),
        json!({"reply": "{\"tool\": \"web_search\", \"query\": \"servo sizing mobile robot\"}"}),
    );
    assert!(
        state.get("asks").is_none(),
        "the site waits for the search engine"
    );
    let [ServiceEffect::Http {
        request,
        reply_token,
    }] = effects.as_slice()
    else {
        panic!("one request to the search engine: {effects:?}");
    };
    assert_eq!(
        request.url,
        "http://google.com/api/search?q=servo+sizing+mobile+robot"
    );
    assert_eq!(reply_token, "aiweb:omar:0");
    let found = HttpResponse::json(200, &json!({"results": [
        {"title": "Choosing a servo for a mobile robot", "url": "http://medium.com/servo-notes", "snippet": "Torque, encoders and frame sizes."}
    ]}))
    .unwrap();
    ShopService
        .on_effect(
            &mut state,
            &ctx("service:alibaba", t),
            "aiweb:omar:0",
            &ServiceEffectResult::Http { result: Ok(found) },
        )
        .unwrap();
    let (id, ask) = asked(&state);
    assert!(ask["messages"][7]["content"]
        .as_str()
        .unwrap()
        .contains("Choosing a servo for a mobile robot"));
    // The answer cites what was found; an id that does not exist is dropped.
    tell(
        &mut state,
        t + MINUTE,
        &format!("ask:{id}"),
        json!({"reply": json!({
        "answer": "For 200 sets, Corvane's 400W servo set is $108.00 each ($21,600.00 in all), 640 in stock, 15 days lead time.",
        "listings": ["servo-motor-400w", "made-up-listing"], "suppliers": ["corvane"]}).to_string()}),
    );
    assert!(state.get("asks").is_none());
    let done = page(&mut state, "omar", t + MINUTE, &format!("{HOST}/ai"));
    assert_eq!(text(&done, "turn-0-a"), "For 200 sets, Corvane's 400W servo set is $108.00 each ($21,600.00 in all), 640 in stock, 15 days lead time.");
    assert_eq!(
        attr(&done, "turn-0-p-servo-motor-400w", "href"),
        "/product-detail/servo-motor-400w.html"
    );
    assert!(has(&done, "turn-0-s-corvane") && !has(&done, "turn-0-p-made-up-listing"));
    assert!(text(&done, "turn-0-step-0").starts_with("Searched listings for \"servo motor\": "));
    assert_eq!(
        text(&done, "turn-0-step-1"),
        "Looked up suppliers for \"corvane\": 1 found"
    );
    assert_eq!(
        text(&done, "turn-0-step-2"),
        "Searched the web for \"servo sizing mobile robot\": 1 found"
    );
    assert_eq!(
        attr(&done, "turn-0-w-0", "href"),
        "http://medium.com/servo-notes"
    );
    let turn = &shop(&state).ai["omar"][0];
    assert!(
        turn.thread.is_empty(),
        "the exchange is not kept once it is answered"
    );
    assert_eq!(turn.answered, t + MINUTE);

    // The next question carries the last answer; a reply that is no JSON fails the turn; a
    // model that never answers is stopped; another person sees none of it.
    post(
        &mut state,
        "omar",
        t + HOUR,
        "/api/ai",
        json!({"q": "And for 90,000?"}),
    );
    let (id, ask) = asked(&state);
    assert!(ask["messages"][1]["content"].as_str().unwrap().contains("- They asked: 200 servo motor sets for a rover, who is the supplier?\n  You answered: For 200 sets"));
    tell(
        &mut state,
        t + HOUR,
        &format!("ask:{id}"),
        json!({"reply": "I think..."}),
    );
    assert_eq!(
        text(
            &page(&mut state, "omar", t + HOUR, &format!("{HOST}/ai")),
            "turn-1-state"
        ),
        "The assistant could not answer this. Ask again in other words."
    );
    post(
        &mut state,
        "omar",
        t + HOUR,
        "/api/ai",
        json!({"q": "zeppelin mooring masts"}),
    );
    for _ in 0..6 {
        let (id, _) = asked(&state);
        tell(
            &mut state,
            t + HOUR,
            &format!("ask:{id}"),
            json!({"reply": "{\"tool\": \"search_listings\", \"query\": \"zeppelin mast\"}"}),
        );
    }
    let (id, ask) = asked(&state);
    assert!(
        ask["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap()
            .ends_with("You have used your tool calls. Answer now with {\"answer\": ...}.")
    );
    tell(
        &mut state,
        t + HOUR,
        &format!("ask:{id}"),
        json!({"reply": "{\"tool\": \"search_listings\", \"query\": \"mast\"}"}),
    );
    assert!(state.get("asks").is_none());
    assert_eq!(shop(&state).ai["omar"][2].state, "failed");
    assert!(
        !has(
            &page(&mut state, "eve", t + HOUR, &format!("{HOST}/ai")),
            "turn-0"
        ),
        "a question is its asker's"
    );
    assert_eq!(
        post(&mut state, "omar", t + HOUR, "/ai", json!({"q": " "})).0,
        400
    );
}

/// The site's own mail: a sign-in code, an order's steps, a payment and an enforcement
/// notice go to the account's address; a mail service that does not serve it passes the
/// letter on.
#[test]
fn the_site_mails_codes_orders_and_notices() {
    let mut state = load();
    cw_internet::merge(&mut state, &json!({"security": {"sign_in": true}}));
    let (status, _, effects) = post(&mut state, "omar", HOUR, "/api/sign-in/code", json!({}));
    assert_eq!(status, 200);
    let code = shop(&state).security.sessions["omar"].code.clone();
    assert_eq!(code.len(), 6);
    let mail = letters(&effects);
    assert_eq!(mail.len(), 1);
    assert_eq!(
        mail[0].1["subject"],
        format!("{code} is your Alibaba.com verification code")
    );
    assert!(mail[0].1["body"]
        .as_str()
        .unwrap()
        .starts_with(&format!("Your verification code is {code}.")));
    // Gmail does not serve the address; Outlook does.
    let pass = |state: &mut Value, token: &str, status: u16| {
        ShopService
            .on_effect(
                state,
                &ctx("service:alibaba", HOUR),
                token,
                &ServiceEffectResult::Http {
                    result: HttpResponse::json(status, &json!({})),
                },
            )
            .unwrap()
    };
    let next = pass(&mut state, "mail:l1:0", 400);
    let [(host, letter)] = letters(&next).try_into().unwrap();
    assert_eq!(host, "http://outlook.com/api/messages");
    assert_eq!(letter["subject"], mail[0].1["subject"]);
    assert!(pass(&mut state, "mail:l1:1", 200).is_empty());
    let s = shop(&state);
    assert_eq!(
        (s.mail.delivered, s.mail.undelivered, s.mail.outbox.len()),
        (1, 0, 0)
    );
    // A letter nobody takes is counted and dropped.
    post(&mut state, "omar", HOUR + 1, "/api/sign-in/code", json!({}));
    for host in 0..3 {
        pass(&mut state, &format!("mail:l2:{host}"), 400);
    }
    assert_eq!(shop(&state).mail.undelivered, 1);
    let code = shop(&state).security.sessions["omar"].code.clone();
    post(
        &mut state,
        "omar",
        HOUR + 2,
        "/api/sign-in",
        json!({"code": code}),
    );

    // An order to Lin's store: Lin is told it was placed and paid, Omar that his payment
    // went through and that it shipped.
    let (_, order, effects) = post(
        &mut state,
        "omar",
        2 * HOUR,
        "/api/orders",
        json!({"product": "servo-motor-400w", "qty": 10}),
    );
    let id = order["id"].as_str().unwrap().to_owned();
    let mail = letters(&effects);
    assert_eq!(mail.len(), 1, "the buyer knows what the buyer did");
    assert_eq!(mail[0].1["to"], json!(["lin.wei@corvane.example"]));
    assert_eq!(mail[0].1["subject"], format!("Order {id}: Unpaid"));
    let (status, _, effects) = post(
        &mut state,
        "omar",
        2 * HOUR,
        &format!("/api/orders/{id}/pay"),
        json!({"method": "terms"}),
    );
    assert_eq!(status, 200);
    let mail = letters(&effects);
    assert_eq!(mail.len(), 2);
    assert_eq!(
        (&mail[0].1["to"], &mail[0].1["subject"]),
        (
            &json!(["lin.wei@corvane.example"]),
            &json!(format!("Order {id}: To be shipped"))
        )
    );
    assert_eq!(
        (&mail[1].1["to"], &mail[1].1["subject"]),
        (
            &json!(["omar@halyardrobotics.example"]),
            &json!(format!("Payment, order {id}: paid"))
        )
    );
    assert!(mail[1].1["body"].as_str().unwrap().starts_with(&format!(
        "Payment, order {id} of $1150.00 on Pay Later is paid."
    )));
    cw_internet::merge(
        &mut state,
        &json!({"security": {"sessions": {"lin": {"until": 9 * DAY}}}}),
    );
    let (status, _, effects) = post(
        &mut state,
        "lin",
        3 * HOUR,
        &format!("/api/orders/{id}/ship"),
        json!({"tracking": "KX-1"}),
    );
    assert_eq!(status, 200);
    let mail = letters(&effects);
    assert_eq!(mail.len(), 1);
    assert_eq!(mail[0].1["to"], json!(["omar@halyardrobotics.example"]));
    assert_eq!(mail[0].1["subject"], format!("Order {id}: To be received"));
    assert!(mail[0].1["body"].as_str().unwrap().contains("KX-1"));

    // A notice the world writes into the state is mailed with the next thing that happens, once.
    cw_internet::merge(
        &mut state,
        &json!({"security": {"notices": {"n1": {"id": "n1", "actor": "omar", "kind": "warning",
        "reason": "Messages sent faster than a person types.", "tick": 3 * HOUR}}}}),
    );
    let effects = tell(&mut state, 4 * HOUR, "wake", json!({}));
    let mail = letters(&effects);
    assert_eq!(mail.len(), 1);
    assert_eq!(mail[0].1["subject"], "Risk-control warning on your account");
    assert!(mail[0].1["body"]
        .as_str()
        .unwrap()
        .contains("Reason: Messages sent faster than a person types."));
    assert!(letters(&tell(&mut state, 5 * HOUR, "wake", json!({}))).is_empty());
}

/// A supplier that is not reliable: for some quotations the price no longer holds a few
/// hours later, and some orders are not ready when the lead time is over. Which ones is
/// drawn from the seed; what the person then says about it is the model's.
#[test]
fn an_unreliable_supplier_changes_a_price_and_misses_a_date() {
    let mut state = load();
    let buyers: Vec<String> = (0..8).map(|n| format!("buyer{n}")).collect();
    let terms: serde_json::Map<String, Value> = buyers
        .iter()
        .map(|b| {
            (
                b.clone(),
                json!({"terms_limit_cents": 5_000_000, "terms_days": 30}),
            )
        })
        .collect();
    cw_internet::merge(
        &mut state,
        &json!({"people": {"personas": {"gleamstone-sales": {"reliability": 0, "responsiveness": 100}}},
                "accounts": terms}),
    );
    let listing = shop(&state)
        .products
        .values()
        .find(|p| p.supplier == "gleamstone")
        .unwrap()
        .clone();
    let (qty, price) = (listing.min_order(), listing.unit_price(listing.min_order()));
    // Friday morning in China: each buyer asks, and each gets a quotation.
    let t0 = 10 * HOUR;
    for buyer in &buyers {
        post(
            &mut state,
            buyer,
            t0,
            "/api/messages",
            json!({"supplier": "gleamstone", "product": listing.id, "text": "Please quote your minimum order."}),
        );
    }
    let t1 = t0 + HOUR;
    wake(&mut state, t1);
    let quote = json!({"say": [{"text": "Quotation attached.", "lang": "en", "english": ""}],
        "quotation": {"lines": [{"listing": listing.id, "qty": qty, "unit_price": format!("{}.{:02}", price / 100, price % 100)}],
                      "incoterm": "CIF", "lead_days": 0, "deposit_percent": 0, "valid_days": 14, "notes": ""},
        "attach": [], "do": [], "follow_up_hours": null, "why": ""});
    let tell_all = |state: &mut Value, tick: u64, reply: &Value| {
        let ids: Vec<String> = state["asks"]
            .as_object()
            .map(|a| a.keys().cloned().collect())
            .unwrap_or_default();
        for id in &ids {
            tell(
                state,
                tick,
                &format!("ask:{id}"),
                json!({"reply": reply.to_string()}),
            );
        }
        ids.len()
    };
    assert_eq!(tell_all(&mut state, t1, &quote), 8);
    assert_eq!(shop(&state).documents.len(), 8);

    // Seven hours on (still her working day) each buyer writes again. For some, the price has moved.
    let t2 = t1 + 7 * HOUR;
    for buyer in &buyers {
        let conversation = shop(&state)
            .conversations
            .values()
            .find(|c| &c.buyer == buyer)
            .unwrap()
            .id
            .clone();
        post(
            &mut state,
            buyer,
            t2,
            "/api/messages",
            json!({"conversation": conversation, "text": "Thanks, we will order."}),
        );
    }
    wake(&mut state, t2 + HOUR);
    let s = shop(&state);
    assert_eq!(
        s.people.repriced.len(),
        8,
        "each quotation was looked at once"
    );
    let moved: Vec<&str> = s
        .documents
        .values()
        .filter(|d| s.people.repriced[&d.id] > 1)
        .map(|d| d.buyer.as_str())
        .collect();
    assert!(
        !moved.is_empty() && moved.len() < 8,
        "some prices moved, not all: {moved:?}"
    );
    for ask in s.asks.values() {
        let buyer = ask.purpose.rsplit('|').next().unwrap();
        let told = ask.messages[1].content.contains(
            "your material cost went up. The lowest you can now do for those quantities is",
        );
        assert_eq!(told, moved.contains(&buyer), "{buyer}");
    }
    let hold = json!({"say": [{"text": "Noted.", "lang": "en", "english": ""}], "quotation": null, "attach": [], "do": [], "follow_up_hours": null, "why": ""});
    tell_all(&mut state, t2 + HOUR, &hold);
    let before = shop(&state).people.repriced.clone();

    // Every buyer orders at the quotation and pays. Some orders will be late.
    let t3 = t2 + 2 * HOUR;
    let mut orders = Vec::new();
    for buyer in &buyers {
        let doc = shop(&state)
            .documents
            .values()
            .find(|d| &d.buyer == buyer)
            .unwrap()
            .id
            .clone();
        let (status, order, _) = post(
            &mut state,
            buyer,
            t3,
            &format!("/api/documents/{doc}/order"),
            json!({}),
        );
        assert_eq!(status, 200, "{order}");
        let id = order["id"].as_str().unwrap().to_owned();
        let (status, paid, _) = post(
            &mut state,
            buyer,
            t3,
            &format!("/api/orders/{id}/pay"),
            json!({"method": "terms"}),
        );
        assert_eq!(status, 200, "{paid}");
        orders.push((buyer.clone(), id));
    }
    let s = shop(&state);
    assert_eq!(s.people.repriced, before, "the draw is made once");
    let lead = listing.lead_days.max(1) * DAY;
    let late: Vec<&(String, String)> = orders
        .iter()
        .filter(|(buyer, id)| {
            s.people.turns[&format!("gleamstone-sales|{buyer}")]
                .plans
                .contains_key(&format!("late:{id}"))
        })
        .collect();
    assert!(
        !late.is_empty() && late.len() < 8,
        "some orders run late, not all: {}",
        late.len()
    );
    for (buyer, id) in &orders {
        let turn = &s.people.turns[&format!("gleamstone-sales|{buyer}")];
        let ship = turn.plans[&format!("ship:{id}")];
        if turn.plans.contains_key(&format!("late:{id}")) {
            assert!(
                (t3 + lead + 2 * DAY..=t3 + lead + 8 * DAY).contains(&ship),
                "two to eight days late"
            );
        } else {
            assert_eq!(ship, t3 + lead);
        }
    }
    // The answers to "you have an order" come first; then, a day before a late order is due,
    // its person is told what the factory knows.
    wake(&mut state, t3 + DAY);
    tell_all(&mut state, t3 + DAY, &hold);
    let (buyer, order) = late[0].clone();
    let key = format!("gleamstone-sales|{buyer}");
    // Hour by hour until she is at her desk and asked (a night or a Sunday may lie between).
    let asked_at = |state: &mut Value, from: u64| -> (u64, String, String) {
        for hour in 0..72 {
            let tick = from + hour * HOUR;
            wake(state, tick);
            if let Some(ask) = shop(state)
                .asks
                .values()
                .find(|a| a.purpose == format!("turn:{key}"))
            {
                return (tick, ask.id.clone(), ask.messages[1].content.clone());
            }
        }
        panic!("she never looked");
    };
    let (tick, id, user) = asked_at(&mut state, t3 + lead - DAY);
    assert!(
        user.contains(&format!(
            "Production of order {order} is behind: it will be ready"
        )),
        "{user}"
    );
    assert!(user.contains(&format!("Order {order} will not be ready on time.")));
    tell(
        &mut state,
        tick,
        &format!("ask:{id}"),
        json!({"reply": hold.to_string()}),
    );
    assert_eq!(shop(&state).orders[&order].status, "To be shipped");
    // When it is made she ships it, with what the model gives as the tracking number.
    let ready = shop(&state).people.turns[&key].plans[&format!("ship:{order}")];
    let (tick, id, user) = asked_at(&mut state, ready);
    assert!(user.contains(&format!(
        "Order {order} is made and packed. Report it ready; ship it now if shipping is yours"
    )));
    let shipped = json!({"say": [{"text": "Shipped today, sorry for the delay.", "lang": "en", "english": ""}], "quotation": null, "attach": [],
        "do": [{"action": "production", "order": order, "stage": "Ready to ship", "note": "Packed in 4 cartons."},
               {"action": "ship", "order": order, "tracking": "SF1029384756"}], "follow_up_hours": null, "why": ""});
    tell(
        &mut state,
        tick,
        &format!("ask:{id}"),
        json!({"reply": shipped.to_string()}),
    );
    let s = shop(&state);
    assert_eq!(
        (
            s.orders[&order].status.as_str(),
            s.orders[&order].tracking.as_str()
        ),
        ("To be received", "SF1029384756")
    );
    assert!(
        s.people.turns[&key].problems.is_empty(),
        "{:?}",
        s.people.turns[&key].problems
    );
}

/// A buyer a model decides for pays through the rails: the card is theirs and the site
/// passes it to the network; a wire leaves their own bank and a wallet payment their own
/// wallet, as a request of theirs, when the reply was told on their behalf. The site says
/// when something is next due, so whoever serves it moves the clock there.
#[test]
fn a_buyer_persona_pays_by_card_wire_and_wallet() {
    let mut state = load_with(true);
    cw_internet::merge(
        &mut state,
        &json!({
            "accounts": {"renata": {"terms_limit_cents": 0}},
            "people": {"personas": {"renata": {"pays": {
                "bank": "northwind.example", "account": "nw-renata", "card": "4147200044000018",
                "expiry": "09/29", "cvc": "411", "name": "KESTREL FIELD ROBOTICS", "wallet": "pp-renata"}}}},
            "rails": {"host": "www.alibaba.com", "merchant": "Alibaba.com",
                "bank": {"host": "pinecrest.example", "account": "alibaba-client-funds", "routing": "321080408",
                         "number": "7700500001", "holder": "ALIBABA.COM CLIENT FUNDS", "bank": "Pinecrest"},
                "wallet": {"host": "paypal.com", "account": "alibaba-merchant", "number": "alibaba-merchant",
                           "holder": "Alibaba.com"},
                "cardnet": {"host": "keystone-network.example", "node": "keystone"}}
        }),
    );
    // The site says when her opening is due, before anything else has happened.
    post(
        &mut state,
        "omar",
        0,
        "/api/messages",
        json!({"supplier": "corvane", "text": "Hello."}),
    );
    assert_eq!(state["wake_at"], 2 * HOUR, "her opening, two hours in");
    wake(&mut state, 2 * HOUR);
    assert!(
        state.get("wake_at").is_none(),
        "asked, and nothing else planned"
    );
    let (_, ask) = asked(&state);
    assert_eq!(ask["as"], "renata", "the answer is hers to carry out");
    let system = ask["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("How you can pay on the site, each by its name in an action's \"method\": \"card\" (your company card, charged at once); \"wire\" (a wire from your bank, which arrives within the banking day); \"paypal\" (your PayPal wallet)."), "{system}");
    let t = 2 * HOUR;
    answer(
        &mut state,
        t,
        json!({"say": [{"text": "Hello, 40 servo sets please.", "lang": "en", "english": ""}],
        "do": [{"action": "order", "product": "servo-motor-400w", "qty": 40}], "follow_up_hours": null, "why": ""}),
    );
    let order = shop(&state)
        .orders
        .values()
        .find(|o| o.buyer == "renata")
        .unwrap()
        .clone();
    assert_eq!(order.status, "Unpaid");
    // Lin writes; she looks, and the question says what the order asks of her now.
    let conversation = shop(&state)
        .conversations
        .values()
        .find(|c| c.buyer == "renata")
        .unwrap()
        .id
        .clone();
    let say = |state: &mut Value, tick: u64| {
        post(
            state,
            "lin",
            tick,
            "/api/messages",
            json!({"conversation": conversation, "text": "Thank you, we start when it is paid."}),
        );
        let due = shop(state).people.turns["renata|corvane"].due;
        assert_eq!(state["wake_at"], due);
        wake(state, due);
        due
    };
    let due = say(&mut state, t + HOUR);
    let (_, ask) = asked(&state);
    assert!(ask["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains(&format!(
            "- Order {} of Sep 17, 2026, status Unpaid: Payable by the buyer now: $4600.00 (full).",
            order.id
        )));
    let pay = |method: &str| json!({"say": [], "do": [{"action": "pay", "order": order.id, "method": method}], "follow_up_hours": null, "why": ""});

    // By wire: the site asks for the payment, and her bank is asked to send it, as her.
    let effects = answer(&mut state, due, pay("wire"));
    let s = shop(&state);
    let payment = s.payments.values().last().unwrap().clone();
    assert_eq!(
        (
            payment.payer.as_str(),
            payment.method.as_str(),
            payment.status.as_str()
        ),
        ("renata", "wire", "awaiting")
    );
    let wire = effects.iter().find_map(|e| match e {
        ServiceEffect::Http {
            request,
            reply_token,
        } if reply_token.starts_with("bank:") => Some((request.clone(), reply_token.clone())),
        _ => None,
    });
    let (request, token) = wire.expect("a wire from her bank");
    assert_eq!(request.url, "http://northwind.example/api/wires");
    assert_eq!(token, format!("bank:{}:renata|corvane", payment.id));
    let sent: Value = serde_json::from_slice(&request.body).unwrap();
    let charge = payment.amount_cents + payment.fee_cents;
    assert_eq!(
        sent,
        json!({"account": "nw-renata", "routing": "321080408", "account_number": "7700500001",
               "name": "ALIBABA.COM CLIENT FUNDS", "amount": format!("{}.{:02}", charge / 100, charge % 100), "memo": payment.code})
    );
    assert!(s.people.turns["renata|corvane"].problems.is_empty());
    // A bank that refuses is hers to hear of.
    ShopService
        .on_effect(
            &mut state,
            &ctx("renata", due),
            &token,
            &ServiceEffectResult::Http {
                result: HttpResponse::json(400, &json!({"error": "insufficient available funds"})),
            },
        )
        .unwrap();
    let turn = shop(&state).people.turns["renata|corvane"].clone();
    assert_eq!(
        turn.problems,
        [format!("pay {}: insufficient available funds", payment.id)]
    );
    assert!(turn.reasons[0].contains("did not go through: insufficient available funds"));
    wake(&mut state, turn.due);

    // By wallet: the same, to the wallet provider.
    let effects = answer(&mut state, turn.due, pay("paypal"));
    let payment = shop(&state).payments.values().last().unwrap().clone();
    let request = effects
        .iter()
        .find_map(|e| match e {
            ServiceEffect::Http {
                request,
                reply_token,
            } if reply_token.starts_with("bank:") => Some(request.clone()),
            _ => None,
        })
        .expect("a payment from her wallet");
    assert_eq!(request.url, "http://paypal.com/api/send");
    let sent: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(
        (
            sent["account"].as_str(),
            sent["to"].as_str(),
            sent["memo"].as_str()
        ),
        (
            Some("pp-renata"),
            Some("alibaba-merchant"),
            Some(payment.code.as_str())
        )
    );

    // Told as the site and not on her behalf, a wire is asked for and nobody sends it.
    let due = say(&mut state, turn.due + HOUR);
    let (id, _) = asked(&state);
    let effects = tell(
        &mut state,
        due,
        &format!("ask:{id}"),
        json!({"reply": pay("wire").to_string()}),
    );
    assert!(!effects.iter().any(
        |e| matches!(e, ServiceEffect::Http { reply_token, .. } if reply_token.starts_with("bank:"))
    ));
    assert_eq!(
        shop(&state).people.turns["renata|corvane"].problems,
        ["do pay: the payment is asked for, and nobody was told on this person's behalf to send it"]
    );
    // What the site refused is hers to see at her next look, which is planned.
    let turn = shop(&state).people.turns["renata|corvane"].clone();
    assert_eq!(
        turn.reasons,
        ["The site did not do what you tried: pay: the payment is asked for, and nobody was told on this person's behalf to send it."]
    );
    assert!(turn.due > 0 && turn.retries == 1);
    // By card: the site passes her card to the network; the model never wrote its number.
    let due = say(&mut state, due + HOUR);
    let effects = answer(&mut state, due, pay("card"));
    let payment = shop(&state).payments.values().last().unwrap().clone();
    assert_eq!(
        (
            payment.method.as_str(),
            payment.last4.as_str(),
            payment.status.as_str()
        ),
        ("card", "0018", "processing")
    );
    assert!(
        effects.iter().any(|e| matches!(e, ServiceEffect::Http { request, reply_token }
            if request.url == "http://keystone-network.example/authorize" && reply_token.starts_with("pay:auth:"))),
        "the site asks the network to authorize her card"
    );
}

/// An order between Omar and Lin's store on FOB, paid and waiting to ship: the freight is
/// Omar's to arrange.
fn fob_order(state: &mut Value, tick: u64) -> String {
    let (status, drafted, _) = post(
        state,
        "lin",
        tick,
        "/api/seller/orders",
        json!({"buyer": "omar", "product": "servo-motor-400w", "qty": 40, "price": "110.00",
               "incoterm": "FOB", "ship_method": "Air freight", "ship_days": 9}),
    );
    assert_eq!(status, 200, "{drafted}");
    let id = drafted["id"].as_str().unwrap().to_owned();
    let (status, body, _) = post(
        state,
        "omar",
        tick,
        &format!("/api/orders/{id}/confirm"),
        json!({}),
    );
    assert_eq!(status, 200, "{body}");
    let (status, body, _) = post(
        state,
        "omar",
        tick,
        &format!("/api/orders/{id}/pay"),
        json!({"method": "terms"}),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(shop(state).orders[&id].status, "To be shipped");
    id
}

/// A forwarder of the site's logistics is a person a model decides for: a freight request
/// opens the conversation with their store, they quote it (held to what their manager
/// signs), and once it is paid and the supplier reports the goods ready they collect
/// them, which ships the order under their waybill.
#[test]
fn a_forwarder_quotes_collects_and_hands_over_tracking() {
    let mut state = load();
    let order = fob_order(&mut state, HOUR);
    const DESK: &str = "tidewater-air-cargo-desk";
    const KEY: &str = "tidewater-air-cargo-desk|omar";
    let (status, f, effects) = post(
        &mut state,
        "omar",
        2 * HOUR,
        "/api/freight",
        json!({"order": order, "service": "Air freight", "weight_kg": 120}),
    );
    assert_eq!(status, 200, "{f}");
    assert_eq!(f["forwarder"], "Tidewater Air Cargo");
    assert!(effects.iter().any(
        |e| matches!(e, ServiceEffect::Schedule { token, .. } if token == "freight-quote:lg-1")
    ));
    // The request is a line of Omar's in the forwarder's messenger.
    let s = shop(&state);
    let conv = s
        .conversations
        .values()
        .find(|c| c.buyer == "omar" && c.supplier == "tidewater-air-cargo")
        .expect("a conversation with the forwarder's store");
    let line = conv.messages.values().next().unwrap();
    assert!(
        line.text
            .starts_with("Freight request lg-1: Air freight, 120 kg of "),
        "{}",
        line.text
    );
    assert!(
        line.text.ends_with(&format!(", for order {order}.")),
        "{}",
        line.text
    );
    // Their person looks in their own working hours, and is asked with the rate card.
    let due = s.people.turns[KEY].due;
    assert!(due > 2 * HOUR);
    let (_, hour) = local_hour(due, 480);
    assert!((9..18).contains(&hour), "at work in China: {hour}");
    wake(&mut state, due);
    let (_, ask) = asked(&state);
    assert_eq!(ask["as"], DESK);
    let system = ask["messages"][0]["content"].as_str().unwrap();
    assert!(
        system.contains("at the freight forwarder Tidewater Air Cargo (Guangdong, CN)"),
        "{system}"
    );
    assert!(
        system.contains(
            "- Air freight: $5.50 a kilogram, $45.00 at the least, about 9 days in transit"
        ),
        "{system}"
    );
    assert!(
        system.contains("the lowest quote your manager signs is 85 percent of the rate card"),
        "{system}"
    );
    assert!(
        system.contains(r#"{"action": "freight_quote""#)
            && system.contains(r#"{"action": "collect""#)
    );
    assert!(
        !system.contains(r#"{"action": "ship""#),
        "a store's actions are not a forwarder's"
    );
    let user = ask["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("- Freight order lg-1 of Sep 17, 2026, status Waiting for forwarder's quote: Air freight, 120 kg of "), "{user}");
    assert!(
        user.contains("the rate card asks $660.00, the quote is not made yet."),
        "{user}"
    );
    assert!(
        user.contains("Your rate card asks $660.00 for it"),
        "{user}"
    );
    // A quote under the floor goes out at the floor, and the person is told.
    answer(
        &mut state,
        due,
        json!({"say": [{"text": "We can fly it Friday. $500 all in.", "lang": "en", "english": ""}],
               "do": [{"action": "freight_quote", "freight": "lg-1", "price": "500.00"}],
               "follow_up_hours": null, "why": ""}),
    );
    let s = shop(&state);
    let f = &s.freight["lg-1"];
    assert_eq!((f.status.as_str(), f.quote_cents), ("Unpaid", 56_100));
    assert_eq!(f.events.last().unwrap().by, DESK);
    assert_eq!(f.events.last().unwrap().what, "Quoted $561.00");
    assert!(
        s.people.turns[KEY].problems.is_empty(),
        "{:?}",
        s.people.turns[KEY].problems
    );
    assert_eq!(
        s.people.turns[KEY].facts,
        ["Your manager did not sign $500.00 for freight order lg-1: your quote went out at $561.00, the lowest the company takes."]
    );
    // The rate card's own quote, an hour after the request, changes nothing now.
    ShopService
        .on_effect(
            &mut state,
            &ctx("service:alibaba", 3 * HOUR),
            "freight-quote:lg-1",
            &ServiceEffectResult::Timer { data: Value::Null },
        )
        .unwrap();
    assert_eq!(shop(&state).freight["lg-1"].quote_cents, 56_100);
    // Nobody else works the forwarder's desk, and nothing is collected before it is paid
    // and the goods are ready.
    let (status, body, _) = post(
        &mut state,
        "omar",
        due,
        "/api/forwarder/freight/lg-1/quote",
        json!({"price": "1.00"}),
    );
    assert_eq!(
        (status, body["error"].as_str()),
        (400, Some("unknown freight order"))
    );
    let (status, body, _) = post(
        &mut state,
        DESK,
        due,
        "/api/forwarder/freight/lg-1/collect",
        json!({"tracking": "TWAC-1"}),
    );
    assert_eq!(status, 400);
    assert_eq!(
        body["error"],
        "the freight order is unpaid: the buyer has not booked and paid it"
    );
    // Paid (the rails' part is the world tests'), then the supplier reports the goods ready.
    cw_internet::merge(
        &mut state,
        &json!({"freight": {"lg-1": {"status": "To be shipped", "paid": due + HOUR}}}),
    );
    let (status, body, _) = post(
        &mut state,
        DESK,
        due + HOUR,
        "/api/forwarder/freight/lg-1/collect",
        json!({"tracking": "TWAC-1"}),
    );
    assert_eq!(status, 400);
    assert_eq!(
        body["error"],
        format!("the supplier has not reported the goods of order {order} ready to ship")
    );
    let ready = due + 2 * DAY;
    let (status, body, _) = post(
        &mut state,
        "lin",
        ready,
        &format!("/api/orders/{order}/production"),
        json!({"stage": "Ready to ship", "note": "Packed in 4 cartons."}),
    );
    assert_eq!(status, 200, "{body}");
    let turn = shop(&state).people.turns[KEY].clone();
    assert_eq!(
        turn.plans[&format!("collect:{order}")],
        ready + HOUR,
        "a reliable enough forwarder comes the same day: {:?}",
        turn.plans
    );
    // Their look when the plan is ripe: the question says what is theirs to do.
    wake(&mut state, ready + HOUR);
    let due = shop(&state).people.turns[KEY].due;
    wake(&mut state, due);
    let (_, ask) = asked(&state);
    let user = ask["messages"][1]["content"].as_str().unwrap();
    assert!(
        user.contains(&format!(
            "The goods of order {order} are ready at the supplier in "
        )),
        "{user}"
    );
    assert!(
        user.contains("your freight order lg-1 for them is paid. Collect them"),
        "{user}"
    );
    assert!(
        user.contains("reported ready to ship by the supplier"),
        "{user}"
    );
    answer(
        &mut state,
        due,
        json!({"say": [{"text": "Collected today. Waybill TWAC-20260921-07.", "lang": "en", "english": ""}],
               "do": [{"action": "collect", "freight": "lg-1", "tracking": "TWAC-20260921-07"}],
               "follow_up_hours": null, "why": ""}),
    );
    let s = shop(&state);
    assert!(
        s.people.turns[KEY].problems.is_empty(),
        "{:?}",
        s.people.turns[KEY].problems
    );
    let o = &s.orders[&order];
    assert_eq!(
        (o.status.as_str(), o.tracking.as_str()),
        ("To be received", "TWAC-20260921-07")
    );
    let shipment = o.trade.shipment.as_ref().unwrap();
    assert_eq!(
        (
            shipment.carrier.as_str(),
            shipment.method.as_str(),
            shipment.freight.as_str()
        ),
        ("Tidewater Air Cargo", "Air freight", "lg-1")
    );
    let f = &s.freight["lg-1"];
    assert_eq!(f.status, "To be received");
    assert!(f.events.iter().any(|e| e.what
        == "Collected from the supplier, waybill TWAC-20260921-07"
        && e.by == DESK));
    // The desk lists what is booked with the store, to whoever runs it.
    let r = ShopService
        .handle(
            &mut state,
            &ctx(DESK, due),
            &HttpRequest::get(format!("{HOST}/api/forwarder/freight")),
        )
        .unwrap();
    let listed: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!((r.status, listed.as_array().map(Vec::len)), (200, Some(1)));
    let r = ShopService
        .handle(
            &mut state,
            &ctx("lin", due),
            &HttpRequest::get(format!("{HOST}/api/forwarder/freight")),
        )
        .unwrap();
    assert_eq!(r.status, 400);
}

/// A buyer persona on a term that leaves the freight to the buyer books a forwarder and
/// pays it; and pays by online bank payment and with a card in a device wallet, which
/// they add at their bank and confirm on the network's sheet, each as themselves.
#[test]
fn a_buyer_persona_books_a_forwarder_and_pays_by_debit_and_device_wallet() {
    let mut state = load_with(true);
    cw_internet::merge(
        &mut state,
        &json!({
            "accounts": {"renata": {"terms_limit_cents": 0}},
            "people": {"personas": {"renata": {"pays": {
                "bank": "northwind.example", "account": "nw-renata", "card": "4147200044000018",
                "expiry": "09/29", "cvc": "411", "name": "KESTREL FIELD ROBOTICS", "wallet": "pp-renata",
                "routing": "125000105", "number": "4400118801", "card_id": "card-renata",
                "devices": ["apple"]}}}},
        }),
    );
    const KEY: &str = "renata|corvane";
    wake(&mut state, 2 * HOUR);
    let (_, ask) = asked(&state);
    let system = ask["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains(r#""ach" (an online bank payment: the site debits your bank account, and it counts a few days after it settles); "applepay" (Apple Pay on your phone, with your company card)"#), "{system}");
    assert!(!system.contains("googlepay"), "she has no Android phone");
    answer(
        &mut state,
        2 * HOUR,
        json!({"say": [{"text": "Hello, 40 servo sets on FOB please.", "lang": "en", "english": ""}], "do": [], "follow_up_hours": null, "why": ""}),
    );
    // Lin drafts on FOB with 30% first; Renata confirms and pays the first part by debit.
    let (status, drafted, _) = post(
        &mut state,
        "lin",
        3 * HOUR,
        "/api/seller/orders",
        json!({"buyer": "renata", "product": "servo-motor-400w", "qty": 40, "price": "110.00",
               "incoterm": "FOB", "ship_method": "Air freight", "ship_days": 9, "deposit_percent": 30}),
    );
    assert_eq!(status, 200, "{drafted}");
    let order = drafted["id"].as_str().unwrap().to_owned();
    let look = |state: &mut Value| -> u64 {
        let due = shop(state).people.turns[KEY].due;
        assert!(due > 0, "she has a reason to look");
        wake(state, due);
        due
    };
    let due = look(&mut state);
    let effects = answer(
        &mut state,
        due,
        json!({"say": [], "do": [{"action": "confirm", "order": order}, {"action": "pay", "order": order, "method": "ach"}], "follow_up_hours": null, "why": ""}),
    );
    let s = shop(&state);
    assert!(
        s.people.turns[KEY].problems.is_empty(),
        "{:?}",
        s.people.turns[KEY].problems
    );
    let payment = s.payments.values().last().unwrap().clone();
    assert_eq!(
        (
            payment.method.as_str(),
            payment.status.as_str(),
            payment.last4.as_str()
        ),
        ("ach", "processing", "8801")
    );
    // The site collects by ACH as itself, from the account she named; she sends nothing.
    let debit = effects
        .iter()
        .find_map(|e| match e {
            ServiceEffect::HttpAsService {
                request,
                reply_token,
            } if reply_token.starts_with("pay:ach:") => {
                Some(serde_json::from_slice::<Value>(&request.body).unwrap())
            }
            _ => None,
        })
        .expect("the site's debit");
    assert_eq!(
        (
            debit["routing"].as_str(),
            debit["account_number"].as_str(),
            debit["name"].as_str()
        ),
        (
            Some("125000105"),
            Some("4400118801"),
            Some("KESTREL FIELD ROBOTICS")
        )
    );
    assert!(!effects.iter().any(
        |e| matches!(e, ServiceEffect::Http { reply_token, .. } if reply_token.starts_with("bank:"))
    ));
    // The first part counted (the bank's part is the world tests'): the order waits to
    // ship, and the freight is hers to arrange.
    cw_internet::merge(
        &mut state,
        &json!({"payments": {payment.id.clone(): {"status": "cancelled"}}}),
    );
    let (status, body, _) = post(
        &mut state,
        "renata",
        due + HOUR,
        &format!("/api/orders/{order}/pay"),
        json!({"method": "card", "card": "4147200044000018", "expiry": "09/29", "cvc": "411", "name": "KESTREL FIELD ROBOTICS"}),
    );
    assert_eq!(status, 200, "{body}");
    let card = shop(&state).payments.values().last().unwrap().id.clone();
    let approved = HttpRequest::json(
        "POST",
        format!("{HOST}/network/authorization"),
        &json!({"network_ref": "nw0000000001", "acquirer_ref": card, "approved": true, "code": "00", "auth_code": "A1B2C3"}),
    )
    .unwrap();
    let network = ServiceContext {
        source: "keystone".into(),
        ..ctx("service:keystone", due + HOUR)
    };
    let t = ShopService
        .handle_with_effects(&mut state, &network, &approved)
        .unwrap();
    assert_eq!(t.response.status, 200);
    assert_eq!(
        shop(&state).orders[&order].status,
        "To be shipped",
        "{:?}",
        shop(&state).payments[&card]
    );
    let due = look(&mut state);
    let (_, ask) = asked(&state);
    let user = ask["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains(&format!("Order {order} is on FOB: the main freight is yours to arrange. Book one of the site's forwarders for it (action \"freight\")")), "{user}");
    answer(
        &mut state,
        due,
        json!({"say": [], "do": [{"action": "freight", "order": order, "service": "Air freight", "weight_kg": 96}], "follow_up_hours": null, "why": ""}),
    );
    let s = shop(&state);
    assert!(
        s.people.turns[KEY].problems.is_empty(),
        "{:?}",
        s.people.turns[KEY].problems
    );
    let f = s
        .freight
        .values()
        .next()
        .expect("her freight order")
        .clone();
    assert_eq!(
        (
            f.buyer.as_str(),
            f.order.as_str(),
            f.weight_kg,
            f.status.as_str()
        ),
        (
            "renata",
            order.as_str(),
            96,
            "Waiting for forwarder's quote"
        )
    );
    // The forwarder's person quotes; she hears of it in her conversation with their store.
    const DESK_KEY: &str = "tidewater-air-cargo-desk|renata";
    let at = shop(&state).people.turns[DESK_KEY].due;
    wake(&mut state, at);
    let id = state["people"]["turns"][DESK_KEY]["ask"]
        .as_str()
        .unwrap()
        .to_owned();
    ShopService
        .on_told(
            &mut state,
            &ctx("tidewater-air-cargo-desk", at),
            &format!("ask:{id}"),
            &json!({"reply": json!({"say": [{"text": "Quoted on the site.", "lang": "en", "english": ""}],
                "do": [{"action": "freight_quote", "freight": f.id, "price": "540.00"}], "follow_up_hours": null, "why": ""}).to_string()}),
        )
        .unwrap();
    const FREIGHT_KEY: &str = "renata|tidewater-air-cargo";
    let turn = shop(&state).people.turns[FREIGHT_KEY].clone();
    assert!(turn.due > 0);
    assert!(
        turn.reasons
            .iter()
            .any(|r| r.contains("is now: Unpaid. Quoted $540.00. Pay it to book the forwarder")),
        "{:?}",
        turn.reasons
    );
    wake(&mut state, turn.due);
    let id = state["people"]["turns"][FREIGHT_KEY]["ask"]
        .as_str()
        .unwrap()
        .to_owned();
    let ask = state["asks"][&id].clone();
    let system = ask["messages"][0]["content"].as_str().unwrap();
    assert!(
        system.contains("You are writing to a freight forwarder in the messenger"),
        "{system}"
    );
    assert!(
        system.contains("The forwarder: Tidewater Air Cargo, Guangdong, CN."),
        "{system}"
    );
    // She pays the quote with Apple Pay: the site registers what she is about to confirm,
    // and her bank is asked, as her, to put her card in the wallet.
    let effects = ShopService
        .on_told(
            &mut state,
            &ctx("renata", turn.due),
            &format!("ask:{id}"),
            &json!({"reply": json!({"say": [{"text": "Booked, paying now.", "lang": "en", "english": ""}],
                "do": [{"action": "pay_freight", "freight": f.id, "method": "applepay"}], "follow_up_hours": null, "why": ""}).to_string()}),
        )
        .unwrap();
    let s = shop(&state);
    assert!(
        s.people.turns[FREIGHT_KEY].problems.is_empty(),
        "{:?}",
        s.people.turns[FREIGHT_KEY].problems
    );
    let payment = s.payments.values().last().unwrap().clone();
    assert_eq!(
        (
            payment.freight.as_str(),
            payment.method.as_str(),
            payment.status.as_str()
        ),
        (f.id.as_str(), "applepay", "awaiting")
    );
    assert!(effects.iter().any(|e| matches!(e, ServiceEffect::Http { request, reply_token }
        if reply_token == &format!("pay:intent:{}", payment.id) && request.url == "http://keystone-network.example/wallet/intents")));
    let (request, token) = effects
        .iter()
        .find_map(|e| match e {
            ServiceEffect::Http {
                request,
                reply_token,
            } if reply_token.starts_with("wadd:") => Some((request.clone(), reply_token.clone())),
            _ => None,
        })
        .expect("her card goes into the wallet at her bank");
    assert_eq!(
        request.url,
        "http://northwind.example/api/cards/card-renata/wallets"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&request.body).unwrap(),
        json!({"wallet": "apple"})
    );
    let rest = token.strip_prefix("wadd:").unwrap().to_owned();
    assert_eq!(rest, format!("{}:{FREIGHT_KEY}", payment.id));
    // The bank answered; a minute later she opens the network's sheet, and presses Pay
    // with the card it offers her.
    let step =
        |state: &mut Value, token: &str, result: ServiceEffectResult| -> Vec<ServiceEffect> {
            ShopService
                .on_effect(state, &ctx("renata", turn.due), token, &result)
                .unwrap()
        };
    let effects = step(
        &mut state,
        &token,
        ServiceEffectResult::Http {
            result: HttpResponse::json(
                200,
                &json!({"card": "card-renata", "wallet": "apple", "status": "requested"}),
            ),
        },
    );
    assert!(
        matches!(&effects[..], [ServiceEffect::Schedule { delay_us, token, .. }] if *delay_us == MINUTE && token == &format!("wsheet:{rest}")),
        "{effects:?}"
    );
    let effects = step(
        &mut state,
        &format!("wsheet:{rest}"),
        ServiceEffectResult::Timer { data: Value::Null },
    );
    let opened = match &effects[..] {
        [ServiceEffect::Http {
            request,
            reply_token,
        }] if reply_token == &format!("wopen:{rest}") => request.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        (opened.method.as_str(), opened.url.as_str()),
        (
            "GET",
            format!(
                "http://keystone-network.example/wallet/pay?acquirer=alibaba.com&ref={}",
                payment.id
            )
            .as_str()
        )
    );
    let sheet = HttpResponse {
        status: 200,
        headers: Default::default(),
        body: br#"<form id="sheet-tok-7" action="/wallet/pay" method="post"><input type="hidden" name="acquirer" value="alibaba.com"><input type="hidden" name="token" value="tok-7"><button>Pay</button></form>"#.to_vec(),
    };
    let effects = step(
        &mut state,
        &format!("wopen:{rest}"),
        ServiceEffectResult::Http { result: Ok(sheet) },
    );
    let pressed = match &effects[..] {
        [ServiceEffect::Http {
            request,
            reply_token,
        }] if reply_token == &format!("bank:{rest}") => request.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(pressed.url, "http://keystone-network.example/wallet/pay");
    assert_eq!(
        serde_json::from_slice::<Value>(&pressed.body).unwrap(),
        json!({"acquirer": "alibaba.com", "ref": payment.id, "token": "tok-7", "return": ""})
    );
    // A sheet that offers no card of hers is hers to hear of.
    let empty = HttpResponse {
        status: 200,
        headers: Default::default(),
        body: b"<p id=\"sheet-none\">You have no card in Apple Pay.</p>".to_vec(),
    };
    let effects = step(
        &mut state,
        &format!("wopen:{rest}"),
        ServiceEffectResult::Http { result: Ok(empty) },
    );
    assert!(effects.is_empty());
    let turn = shop(&state).people.turns[FREIGHT_KEY].clone();
    assert_eq!(
        turn.problems,
        [format!(
            "pay {}: the wallet's sheet offered no card of yours: the bank did not add it",
            payment.id
        )]
    );
    assert!(
        turn.reasons[0].starts_with("The money you sent for that payment did not go through"),
        "{:?}",
        turn.reasons
    );
}

/// A buyer posts a request for quotation to the open market. The sales people of the
/// stores that sell in its category find it there, each when they next look, and quote on
/// its page with nobody having written to them; a store in another category never hears
/// of it. A quote is held to the price the manager signs, as a quotation is.
#[test]
fn an_open_request_is_found_and_quoted_by_the_stores_that_sell_it() {
    let mut state = load();
    // Friday 10:00 in China.
    let t0 = 10 * HOUR;
    let (status, sent, _) = post(
        &mut state,
        "renata",
        t0,
        "/api/inquiries",
        json!({"title": "60W dimmable LED driver", "category": "lighting", "qty": 500,
               "unit": "piece", "target": "9.50", "destination": "Austin, TX",
               "incoterm": "FOB", "text": "IP67, UL listed, 0-10V dimming."}),
    );
    assert_eq!(status, 200, "{sent}");
    let id = sent["id"].as_str().unwrap().to_owned();
    assert_eq!(sent["supplier"], "", "open to every store: {sent}");

    // The two stores with lighting listings plan a look; nobody else has a turn.
    let s = shop(&state);
    let plan = format!("rfq:{id}");
    let planned: Vec<&str> = s
        .people
        .turns
        .values()
        .filter(|t| t.plans.contains_key(&plan))
        .map(|t| t.persona.as_str())
        .collect();
    assert_eq!(planned, ["brightquay-sales", "lumenfold-sales"]);
    assert_eq!(s.people.turns.len(), 2, "{:?}", s.people.turns.keys());
    assert!(s.conversations.is_empty());
    let due = |who: &str| s.people.turns[&format!("{who}|renata")].plans[&plan];
    let (first, second) = (due("brightquay-sales"), due("lumenfold-sales"));
    assert!(t0 < first && first < second, "{first} {second}");
    assert_eq!(
        state["wake_at"],
        json!(first),
        "the site says when to wake it"
    );

    // Before the first one looks nothing is asked; then Brightquay's person is.
    wake(&mut state, first - MINUTE);
    assert!(state.get("asks").is_none());
    wake(&mut state, first);
    let (_, ask) = asked(&state);
    assert_eq!(ask["purpose"], "turn:brightquay-sales|renata");
    let system = ask["messages"][0]["content"].as_str().unwrap();
    let user = ask["messages"][1]["content"].as_str().unwrap();
    assert!(system.contains(r#""action": "quote_request""#), "{system}");
    for part in [
        format!("- Request {id}: 500 piece of 60W dimmable LED driver (Open), open to every supplier, 0 of 10 quotes so far, the buyer hopes for $9.50 each; the buyer wrote: IP67, UL listed, 0-10V dimming.; deliver to: Austin, TX; trade term: FOB. Not quoted yet."),
        "(No messages yet.)".to_owned(),
        format!("You found request for quotation {id} in the site's request market"),
        "Renata Hollis asks for 500 pieces of 60W dimmable LED driver".to_owned(),
    ] {
        assert!(user.contains(&part), "{part}\n{user}");
    }

    // The listed price at 500 is $12.30 and the manager signs 88 percent of it: $10.82.
    // A quote under it goes back once, with nothing sent.
    let quote = |price: &str| {
        json!({"say": [{"text": "Hello Renata, we make this driver with UL and IP67.", "lang": "en"}],
               "do": [{"action": "quote_request", "inquiry": id, "listing": "led-driver-60w",
                       "price": price, "moq": 100, "lead_days": 15, "incoterm": "FOB",
                       "deposit_percent": 30, "text": "FOB Shenzhen, UL file on request."}],
               "follow_up_hours": null, "why": "a request we can fill"})
    };
    answer(&mut state, first + MINUTE, quote("9.50"));
    let s = shop(&state);
    assert!(s.inquiries[&id].quotes.is_empty());
    assert!(s.conversations.is_empty());
    let (_, again) = asked(&state);
    let word = again["messages"][3]["content"].as_str().unwrap();
    assert_eq!(
        word,
        format!("Your manager did not sign that quote on request {id}: $9.50 per piece is below what the company accepts for 500 of them. The lowest is $10.82. Answer again in the same form.")
    );
    // Insisting does not get under it: the quote goes out at the manager's price, and the
    // person's line opens the conversation the quote is also a message of.
    answer(&mut state, first + 2 * MINUTE, quote("9.50"));
    assert!(state.get("asks").is_none());
    let s = shop(&state);
    let q = &s.inquiries[&id].quotes["brightquay"];
    assert_eq!(
        (q.price_cents, q.moq, q.lead_days, q.incoterm.as_str()),
        (1082, 100, 15, "FOB")
    );
    assert_eq!(q.by, "brightquay-sales");
    assert_eq!(s.inquiries[&id].status, "Quoted");
    assert_eq!(s.suppliers["brightquay"].quotes_used(first), 1);
    let turn = &s.people.turns["brightquay-sales|renata"];
    assert!(turn.problems.is_empty(), "{:?}", turn.problems);
    let conversation = s
        .conversations
        .values()
        .find(|x| x.buyer == "renata" && x.supplier == "brightquay")
        .expect("the conversation is open");
    let lines: Vec<&str> = conversation
        .messages
        .values()
        .map(|m| m.text.as_str())
        .collect();
    assert_eq!(
        lines,
        [
            "Hello Renata, we make this driver with UL and IP67.",
            &format!("Quote for {id}: $10.82 per piece. FOB Shenzhen, UL file on request."),
        ]
    );

    // The second store's person looks later, sees one quote is in, and quotes without a
    // word and without naming a listing: the store's cheapest lighting listing holds the
    // price, and $9.80 is far above it.
    wake(&mut state, second);
    let (_, ask) = asked(&state);
    assert_eq!(ask["purpose"], "turn:lumenfold-sales|renata");
    let user = ask["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("1 of 10 quotes so far"), "{user}");
    assert!(
        !user.contains("$10.82"),
        "another store's price is not shown"
    );
    answer(
        &mut state,
        second + MINUTE,
        json!({"say": [], "do": [{"action": "quote_request", "inquiry": id, "price": "9.80",
               "lead_days": 25, "text": "Can do, 25 days."}], "why": "worth a try"}),
    );
    let s = shop(&state);
    assert_eq!(s.inquiries[&id].quotes["lumenfold"].price_cents, 980);
    assert!(s.people.turns["lumenfold-sales|renata"].problems.is_empty());
    assert_eq!(s.people.turns.len(), 2, "no other store was asked");

    // The buyer compares the two on the request's page; the lowest total is marked.
    let body = page(
        &mut state,
        "renata",
        second + HOUR,
        &format!("{HOST}/rfq/{id}"),
    );
    assert!(text(&body, "quote-brightquay").contains("$10.82"));
    assert!(text(&body, "quote-lumenfold").contains("$9.80"));
    assert!(attr(&body, "quote-lumenfold", "class").contains("best"));
    // And the stores read it as quoted in their request market.
    let market = page(
        &mut state,
        "brightquay-sales",
        second + HOUR,
        &format!("{HOST}/seller/rfq"),
    );
    assert!(has(&market, &format!("inq-{id}-mine")));
}

/// A request that was closed before a store's person came to look is not asked about, and
/// a store that has used its quotes of the month does not look at all.
#[test]
fn a_closed_request_and_a_spent_quota_ask_nobody() {
    let mut state = load();
    let quota = shop(&state).suppliers["brightquay"].quote_quota();
    state["suppliers"]["brightquay"]["membership"]["quotes"]["2026-09"] = json!(quota);
    let t0 = 10 * HOUR;
    let (_, sent, _) = post(
        &mut state,
        "renata",
        t0,
        "/api/inquiries",
        json!({"title": "LED strip, 5 m", "category": "lighting", "qty": 200}),
    );
    let id = sent["id"].as_str().unwrap().to_owned();
    let s = shop(&state);
    assert_eq!(s.suppliers["brightquay"].quotes_used(t0), quota);
    let keys: Vec<&String> = s.people.turns.keys().collect();
    assert_eq!(keys, ["lumenfold-sales|renata"]);
    let due = s.people.turns["lumenfold-sales|renata"].plans[&format!("rfq:{id}")];
    let (status, _, _) = post(
        &mut state,
        "renata",
        t0 + MINUTE,
        &format!("/api/inquiries/{id}/close"),
        json!({}),
    );
    assert_eq!(status, 200);
    wake(&mut state, due);
    assert!(state.get("asks").is_none());
    assert!(shop(&state).people.turns["lumenfold-sales|renata"]
        .plans
        .is_empty());
}

/// Telling the site that time has passed is also when its monitor looks: a price a world
/// wrote into a listing is recorded at the tick of the wake, with no page asked for.
#[test]
fn a_wake_records_a_listing_change_at_its_tick() {
    let mut state = load();
    let before = shop(&state).monitor.events.len();
    state["products"]["led-driver-60w"]["price_tiers"][0]["price_cents"] = json!(1450);
    let tick = 3 * DAY + 17 * MINUTE;
    wake(&mut state, tick);
    let s = shop(&state);
    let new: Vec<_> = s.monitor.events.iter().skip(before).collect();
    assert_eq!(new.len(), 1, "{new:?}");
    let e = new[0];
    assert_eq!(
        (
            e.tick,
            e.product.as_str(),
            e.kind.as_str(),
            e.supplier.as_str()
        ),
        (tick, "led-driver-60w", "price", "brightquay")
    );
    assert_ne!(e.from, e.to);
    // A second wake with nothing changed adds nothing.
    wake(&mut state, tick + HOUR);
    assert_eq!(shop(&state).monitor.events.len(), before + 1);
}

/// A request with no category goes to the stores that sell the thing it names, by the
/// site's own search of their listings: a store that sells nothing like it does not look.
#[test]
fn a_request_with_no_category_is_looked_at_by_the_stores_that_sell_the_thing() {
    let mut state = load();
    let t0 = 10 * HOUR;
    let (status, sent, _) = post(
        &mut state,
        "renata",
        t0,
        "/api/inquiries",
        json!({"title": "60W Constant Current LED Driver, IP67", "qty": 500}),
    );
    assert_eq!(status, 200, "{sent}");
    let plan = format!("rfq:{}", sent["id"].as_str().unwrap());
    let s = shop(&state);
    let planned: Vec<&str> = s
        .people
        .turns
        .values()
        .filter(|t| t.plans.contains_key(&plan))
        .map(|t| t.persona.as_str())
        .collect();
    assert!(planned.contains(&"brightquay-sales"), "{planned:?}");
    // Every store that looks has a listing the request's words find.
    for persona in &planned {
        let store = persona.trim_end_matches("-sales");
        assert!(
            s.search("60W Constant Current LED Driver, IP67", "")
                .iter()
                .any(|p| p.supplier == store),
            "{store} sells nothing like it"
        );
    }
    assert!(planned.len() < 10, "{planned:?}");
}

/// A request posted under a category its thing is not in is still found by the stores
/// that sell the thing, as a sales person searches the request market by words too; the
/// category's own stores look at it as before.
#[test]
fn a_request_in_another_category_is_looked_at_by_the_stores_that_sell_the_thing() {
    let mut state = load();
    let t0 = 10 * HOUR;
    let (status, sent, _) = post(
        &mut state,
        "renata",
        t0,
        "/api/inquiries",
        json!({"title": "60W Constant Current LED Driver, IP67", "qty": 500, "category": "personal-care"}),
    );
    assert_eq!(status, 200, "{sent}");
    let plan = format!("rfq:{}", sent["id"].as_str().unwrap());
    let s = shop(&state);
    let planned: Vec<&str> = s
        .people
        .turns
        .values()
        .filter(|t| t.plans.contains_key(&plan))
        .map(|t| t.persona.as_str())
        .collect();
    assert!(planned.contains(&"brightquay-sales"), "{planned:?}");
}
