//! alibaba.com as it ships, exercised the way a world uses it: a buyer on one machine, a
//! supplier's account manager on another, and the world changing a listing or delivering a
//! message with a merge patch of the site's state. The internet's seed has suppliers and
//! listings and nobody's conversations; the people here are this test's overlay.
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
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
fn seed() -> Value {
    serde_json::from_str(cw_service_common::reference::reference_site_json("alibaba")).unwrap()
}
/// The site with a world's people on it: `lin` runs Corvane's store, `omar` buys.
fn load() -> Value {
    let mut state = seed()["initial_state"].clone();
    cw_internet::merge(
        &mut state,
        &json!({
            "suppliers": {"corvane": {"members": ["lin"]}},
            "accounts": {
                "omar": {"name": "Omar Haddad", "company": "Halyard Robotics", "country": "US",
                         "postcode": "94607", "payment_method": "Northwind card ending 4417",
                         "terms_limit_cents": 500000, "terms_days": 30},
                "lin": {"name": "Lin Wei", "company": "Corvane Motion Technology Co., Ltd."}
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
fn get_at(state: &mut Value, actor: &str, tick: u64, url: &str) -> (u16, String) {
    let r = ShopService
        .handle(state, &ctx(actor, tick), &HttpRequest::get(url))
        .unwrap();
    let body = String::from_utf8(r.body).unwrap();
    checked(r.status, &body);
    (r.status, body)
}
fn get(state: &mut Value, actor: &str, url: &str) -> (u16, String) {
    get_at(state, actor, 20 * DAY, url)
}
fn form(url: &str, body: &[(&str, &str)]) -> HttpRequest {
    let mut r = HttpRequest::get(url);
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
fn post(
    state: &mut Value,
    actor: &str,
    tick: u64,
    url: &str,
    body: &[(&str, &str)],
) -> (u16, String) {
    let r = ShopService
        .handle(state, &ctx(actor, tick), &form(url, body))
        .unwrap();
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
fn api(state: &mut Value, actor: &str, path: &str) -> Value {
    let (status, body) = get(state, actor, &format!("{HOST}{path}"));
    assert_eq!(status, 200, "{path}");
    serde_json::from_str(&body).unwrap()
}

/// The first recording: the home page, the Manufacturers tab, a category, a supplier, and
/// what the owner pressed on the way: a capability filter, a search the page offers, the
/// Trending samples, "View more" and the pager of a supplier's listings.
#[test]
fn home_to_manufacturers_to_a_category_to_a_supplier() {
    let mut state = load();
    let (status, home) = get(&mut state, "omar", &format!("{HOST}/"));
    assert_eq!(status, 200);
    assert_eq!(text(&home, "deliver"), "Deliver to: 94607, US");
    assert_eq!(text(&home, "locale"), "English-USD");
    assert_eq!(attr(&home, "hdr-search", "action"), "/trade/search");
    assert_eq!(attr(&home, "hdr-k", "name"), "SearchText");
    assert_eq!(attr(&home, "hdr-k", "aria-label"), "Search Alibaba");
    assert_eq!(attr(&home, "hdr-image-go", "formaction"), "/image-search");
    assert_eq!(text(&home, "pr-led-driver-60w"), "$12.30-13.80");
    assert_eq!(text(&home, "moq-led-driver-60w"), "Min. order: 5 pieces");
    assert_eq!(text(&home, "freq-0"), "Frequently searched Laptops");
    // Every category of the site's 38 is one link away, with the searches it features.
    assert_eq!(
        attr(&home, "cat-packaging", "href"),
        "/trade/search?c=packaging"
    );
    assert_eq!(text(&home, "feat-lighting-0"), "LED Driver");
    assert_eq!(text(&home, "ds-how"), "How it works");
    let (_, anyone) = get(&mut state, "eve", &format!("{HOST}/"));
    assert_eq!(text(&anyone, "deliver"), "Deliver to: US");

    let factory = attr(&home, "tab-manufacturers", "href");
    assert_eq!(factory, "/factory/index.html");
    let (status, page) = get(&mut state, "omar", &format!("{HOST}{factory}"));
    assert_eq!(status, 200);
    assert_eq!(
        text(&page, "welcome"),
        "Welcome to Alibaba.com, Omar Haddad"
    );
    // On this tab the search box looks for manufacturers.
    assert_eq!(attr(&page, "hdr-search", "action"), "/factory/index.html");
    assert!(has(&page, "sup-brightquay") && has(&page, "sup-tessolin"));
    assert_eq!(text(&page, "fav-products"), "0 Favorite products");
    // "View more" opens the rest of the category list.
    assert!(!has(&page, "catl-services"));
    assert_eq!(text(&page, "cats-more-go"), "View more");
    let (_, more) = get(
        &mut state,
        "omar",
        &format!("{HOST}/factory/index.html?cats=all"),
    );
    assert!(has(&more, "catl-services") && !has(&more, "cats-more"));
    // Trending: the samples are the most sold; Newly released, the newest.
    let (_, trending) = get(
        &mut state,
        "omar",
        &format!("{HOST}{}", attr(&page, "sort-trending", "href")),
    );
    assert!(has(&trending, "s-ball-bearing-6204"), "52,000 sold leads");
    let category = attr(&more, "catl-lighting", "href");
    assert_eq!(category, "/factory/index.html?c=lighting");
    let (_, lit) = get(&mut state, "omar", &format!("{HOST}{category}"));
    assert_eq!(text(&lit, "scope"), "Manufacturers of Lights & Lighting");
    assert!(has(&lit, "sup-brightquay") && has(&lit, "sup-lumenfold"));
    assert!(
        !has(&lit, "sup-tessolin"),
        "a knitwear maker makes no lights"
    );
    assert_eq!(
        text(&lit, "sup-brightquay-name"),
        "Brightquay Lighting Co., Ltd. Guangdong, CN 7 yrs 150+ staff 10,000+ m² $4.4M+ Verified"
    );
    assert_eq!(text(&lit, "sup-brightquay-rating"), "4.6/5 (10 reviews)");
    assert_eq!(
        text(&lit, "sp-led-driver-60w"),
        "60W Constant Current LED Driver, IP67, 0-10V Dimmable $12.30-13.80 Min. order: 5 pieces"
    );
    // The category offers the searches people make in it: "LED Driver" finds its maker.
    assert_eq!(text(&lit, "pop-0"), "LED Driver");
    let (_, led) = get(
        &mut state,
        "omar",
        &format!("{HOST}{}", attr(&lit, "pop-0", "href")),
    );
    assert_eq!(attr(&led, "hdr-k", "value"), "LED Driver");
    assert!(has(&led, "sup-brightquay") && !has(&led, "sup-quillmark"));
    // A capability filter narrows the list, and the filter that is on leads back out.
    assert_eq!(attr(&lit, "f-rnd", "aria-checked"), "false");
    let (_, rnd) = get(
        &mut state,
        "omar",
        &format!("{HOST}{}", attr(&lit, "f-rnd", "href")),
    );
    assert!(has(&rnd, "sup-brightquay") && !has(&rnd, "sup-lumenfold"));
    assert_eq!(attr(&rnd, "f-rnd", "aria-checked"), "true");
    assert_eq!(attr(&rnd, "f-rnd", "href"), category);
    // Filters add up: a second one keeps the first, and only suppliers able in both stay.
    let both = attr(&rnd, "f-low-moq", "href");
    assert_eq!(both, "/factory/index.html?c=lighting&cap=low-moq%2Crnd");
    let (_, narrowed) = get(&mut state, "omar", &format!("{HOST}{both}"));
    assert!(has(&narrowed, "sup-brightquay"));
    assert_eq!(
        (
            attr(&narrowed, "f-rnd", "aria-checked"),
            attr(&narrowed, "f-low-moq", "aria-checked")
        ),
        ("true".to_owned(), "true".to_owned())
    );
    let (_, none) = get(
        &mut state,
        "omar",
        &format!("{HOST}/factory/index.html?c=lighting&cap=full-customization%2Crnd"),
    );
    assert_eq!(
        text(&none, "empty"),
        "No manufacturers match these filters."
    );
    // A supplier with more than three listings pages through them.
    let (_, heavy) = get(
        &mut state,
        "omar",
        &format!("{HOST}/factory/index.html?q=hartbeam"),
    );
    assert!(has(&heavy, "sp-ice-maker-100kg") && !has(&heavy, "sp-vinyl-flooring-spc"));
    let (_, second) = get(
        &mut state,
        "omar",
        &format!("{HOST}/factory/index.html?q=hartbeam&pg=hartbeam%3A2"),
    );
    assert!(has(&second, "sp-vinyl-flooring-spc") && has(&second, "sup-hartbeam-prev"));
    // By region.
    let (_, regions) = get(&mut state, "omar", &format!("{HOST}/region"));
    assert_eq!(text(&regions, "region-0"), "Fujian (2)");
    let (_, fujian) = get(
        &mut state,
        "omar",
        &format!("{HOST}{}", attr(&regions, "region-0", "href")),
    );
    assert!(has(&fujian, "sup-pellaro") && !has(&fujian, "sup-brightquay"));

    let supplier = attr(&lit, "sup-brightquay-name", "href");
    let (status, store) = get(&mut state, "omar", &format!("{HOST}{supplier}"));
    assert_eq!(status, 200);
    assert_eq!(text(&store, "title"), "Brightquay Lighting Co., Ltd.");
    let listing = attr(&store, "p-led-driver-60w", "href");
    let (status, detail) = get(&mut state, "omar", &format!("{HOST}{listing}"));
    assert_eq!(status, 200);
    assert_eq!(text(&detail, "tier-0-q"), "5-99 pieces");
    assert_eq!(text(&detail, "tier-2-q"), "≥500 pieces");
    assert_eq!(text(&detail, "tier-2-p"), "$12.30");
    let (_, hits) = get(
        &mut state,
        "omar",
        &format!("{HOST}/trade/search?SearchText=led+driver"),
    );
    assert!(has(&hits, "p-led-driver-60w") && !has(&hits, "p-knit-beanie"));
    let (_, local) = get(&mut state, "omar", &format!("{HOST}/trade/search?f=local"));
    assert!(has(&local, "p-led-strip-5m") && !has(&local, "p-led-driver-60w"));
    // The pages that explain a service all answer.
    for slug in [
        "how-it-works",
        "integration-guide",
        "why",
        "order-protection",
        "trade-shows",
        "app",
        "help",
        "live-chat",
        "report-ip",
        "report-violation",
        "rating-rules",
        "tax-exemption",
        "about",
    ] {
        let (status, info) = get(&mut state, "omar", &format!("{HOST}/info/{slug}"));
        assert_eq!(status, 200, "{slug}");
        assert!(has(&info, "info-go"), "{slug}");
    }
}

/// The second recording: open a supplier conversation, type and send a message, see it in
/// the list and in the pane, and recall it. The supplier's side is the same messenger.
#[test]
fn a_message_sent_in_the_messenger_appears_for_both_ends() {
    let mut state = load();
    let (_, card) = get(
        &mut state,
        "omar",
        &format!("{HOST}/factory/index.html?c=machinery"),
    );
    let chat = attr(&card, "sup-corvane-chat", "href");
    assert_eq!(chat, "/message/messenger.htm?supplier=corvane");
    let (_, fresh) = get(
        &mut state,
        "omar",
        &format!("http://message.alibaba.com{chat}"),
    );
    assert_eq!(text(&fresh, "chat-who"), "Tomas Ilves");
    assert_eq!(
        text(&fresh, "chat-co"),
        "Corvane Motion Technology Co., Ltd."
    );
    assert_eq!(attr(&fresh, "compose", "action"), "/api/messages");
    assert_eq!(attr(&fresh, "compose-text", "name"), "text");
    for id in [
        "side-dashboard",
        "side-messages",
        "side-orders",
        "side-payment",
        "side-saved",
        "side-logistics",
        "side-dropshipping",
        "side-more",
        "side-settings",
        "side-seller",
    ] {
        assert!(has(&fresh, id), "the account menu lacks #{id}");
    }
    let (status, sent) = post(
        &mut state,
        "omar",
        2 * DAY,
        "http://message.alibaba.com/api/messages",
        &[("supplier", "corvane"), ("text", "Test message")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&sent, "msg-m0001-text"), "Test message");
    assert_eq!(
        text(&sent, "msg-m0001-from"),
        "Omar Haddad · Sep 19, 2026, 09:00"
    );
    assert_eq!(text(&sent, "msg-m0001-state"), "Unread");
    assert_eq!(
        text(&sent, "conv-c1-go"),
        "Tomas Ilves Sep 19, 2026 Corvane Motion Technology Co., Ltd. Test message"
    );
    // The supplier's account manager sees one unread message from the buyer.
    let (_, lin_home) = get(&mut state, "lin", &format!("{HOST}/seller"));
    assert_eq!(text(&lin_home, "nav-messages-n"), "1");
    assert_eq!(text(&lin_home, "kpi-unread-n"), "1");
    assert_eq!(text(&lin_home, "float-messenger-go"), "1 Messenger");
    let (_, inbox) = get(&mut state, "lin", CHAT);
    assert_eq!(
        text(&inbox, "conv-c1-go"),
        "1 Omar Haddad Sep 19, 2026 Halyard Robotics Test message"
    );
    let (_, opened) = get(&mut state, "lin", &format!("{CHAT}?c=c1"));
    assert_eq!(text(&opened, "msg-m0001-text"), "Test message");
    assert!(!has(&opened, "recall-m0001"), "only the sender can recall");
    // Opening it read it: the buyer's line now says so, and the count is gone.
    let (_, again) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert_eq!(text(&again, "msg-m0001-state"), "Read");
    let (_, replied) = post(
        &mut state,
        "lin",
        2 * DAY + HOUR,
        "http://message.alibaba.com/api/messages",
        &[
            ("conversation", "c1"),
            ("text", "Hello, which frame size do you need?"),
        ],
    );
    assert_eq!(
        text(&replied, "msg-m0002-from"),
        "Lin Wei · Sep 19, 2026, 10:00"
    );
    let (_, home) = get(&mut state, "omar", &format!("{HOST}/"));
    assert_eq!(text(&home, "nav-messages-n"), "1");
    // The inbox's own tools: unread only, a search, and "Mark all as read".
    let (_, unread) = get(&mut state, "omar", &format!("{CHAT}?filter=unread"));
    assert!(has(&unread, "conv-c1"));
    let (_, found) = get(&mut state, "omar", &format!("{CHAT}?q=frame+size"));
    assert!(has(&found, "conv-c1"));
    let (_, none) = get(&mut state, "omar", &format!("{CHAT}?q=nothing+like+this"));
    assert!(!has(&none, "conv-c1") && text(&none, "empty") == "No conversation matches.");
    let (_, actions) = get(&mut state, "omar", &format!("{CHAT}?show=actions"));
    assert_eq!(
        attr(&actions, "read-all", "action"),
        "/api/messages/read-all"
    );
    post(
        &mut state,
        "omar",
        2 * DAY + HOUR,
        "http://message.alibaba.com/api/messages/read-all",
        &[],
    );
    let (_, quiet) = get(&mut state, "omar", &format!("{CHAT}?filter=unread"));
    assert!(!has(&quiet, "conv-c1"));
    // Recall takes back a message the other end has not read: the text is gone for both
    // ends, the line stays. The first message was read, so it stays as it is.
    assert!(!has(&quiet, "recall-m0001"));
    let recall = "http://message.alibaba.com/api/messages/recall";
    assert_eq!(
        post(
            &mut state,
            "omar",
            2 * DAY + 2 * HOUR,
            recall,
            &[("conversation", "c1"), ("message", "m0001")]
        )
        .0,
        400,
        "a message that was read cannot be recalled"
    );
    let (_, second) = post(
        &mut state,
        "omar",
        2 * DAY + 2 * HOUR,
        "http://message.alibaba.com/api/messages",
        &[
            ("conversation", "c1"),
            ("text", "The 60 mm frame, with the brake."),
        ],
    );
    assert_eq!(
        attr(&second, "recall-m0003", "action"),
        "/api/messages/recall"
    );
    let (status, recalled) = post(
        &mut state,
        "omar",
        2 * DAY + 2 * HOUR,
        recall,
        &[("conversation", "c1"), ("message", "m0003")],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&recalled, "msg-m0003-text"),
        "You've recalled a message."
    );
    let (_, theirs) = get(&mut state, "lin", &format!("{CHAT}?c=c1"));
    assert_eq!(
        text(&theirs, "msg-m0003-text"),
        "This message was recalled."
    );
    // Somebody who is neither end cannot read the conversation or write into it.
    let (_, other) = get(&mut state, "eve", &format!("{CHAT}?c=c1"));
    assert!(!has(&other, "msg-m0002"));
    let (status, _) = post(
        &mut state,
        "eve",
        3 * DAY,
        "http://message.alibaba.com/api/messages",
        &[("conversation", "c1"), ("text", "hi")],
    );
    assert_eq!(status, 400);
    let (status, _) = post(
        &mut state,
        "lin",
        3 * DAY,
        "http://message.alibaba.com/api/messages/recall",
        &[("conversation", "c1"), ("message", "m0003")],
    );
    assert_eq!(status, 400, "a message is recalled by its sender only");
    // With nothing open, the pane offers AI Mode.
    let (_, idle) = get(&mut state, "eve", CHAT);
    assert_eq!(attr(&idle, "ai-start", "action"), "/ai");
    assert_eq!(attr(&idle, "ai-banner", "href"), "/ai?f=messenger");
}

/// What a monitoring agent watches: the store's listings, its inbox and its counts change
/// when the world patches the site's state, with no request from the store itself; and
/// what the store changes itself is written in each listing's history.
#[test]
fn a_store_sees_what_the_world_changes_and_keeps_a_history_of_its_own_changes() {
    let mut state = load();
    let (_, before) = get(&mut state, "lin", &format!("{HOST}/seller/products"));
    assert_eq!(text(&before, "lead"), "3 listings");
    assert_eq!(text(&before, "li-servo-motor-400w-price"), "$108.00-123.00");
    assert_eq!(text(&before, "li-servo-motor-400w-moq"), "1 set");
    assert_eq!(text(&before, "li-servo-motor-400w-stock"), "640");
    assert_eq!(text(&before, "li-servo-motor-400w-state"), "On sale");
    let summary = api(&mut state, "lin", "/api/seller/summary");
    assert_eq!(summary["listings"], 3);
    assert_eq!(summary["unread_messages"], 0);
    // The world moves a price, a minimum order and the stock, and delivers a buyer's message.
    cw_internet::merge(
        &mut state,
        &json!({
            "products": {"servo-motor-400w": {
                "moq": 2, "stock": 12,
                "price_tiers": [{"min_qty": 2, "price_cents": 11900}, {"min_qty": 50, "price_cents": 9900}]
            }},
            "conversations": {"c7": {
                "id": "c7", "buyer": "casey", "supplier": "corvane", "product": "servo-motor-400w",
                "messages": {"m0001": {"id": "m0001", "from": "casey", "side": "buyer",
                    "text": "Can you ship 40 sets to Oakland by March?", "tick": 5 * DAY}}
            }}
        }),
    );
    let (_, after) = get(&mut state, "lin", &format!("{HOST}/seller/products"));
    assert_eq!(text(&after, "li-servo-motor-400w-price"), "$99.00-119.00");
    assert_eq!(text(&after, "li-servo-motor-400w-moq"), "2 sets");
    assert_eq!(text(&after, "li-servo-motor-400w-stock"), "12");
    assert_eq!(
        api(&mut state, "lin", "/api/seller/summary")["unread_messages"],
        1
    );
    let (_, inbox) = get(&mut state, "lin", &format!("{CHAT}?filter=unread"));
    assert_eq!(
        text(&inbox, "conv-c7-go"),
        "1 casey Sep 22, 2026 Can you ship 40 sets to Oakland by March?"
    );
    let (_, detail) = get(
        &mut state,
        "omar",
        &format!("{HOST}/product-detail/servo-motor-400w.html"),
    );
    assert_eq!(text(&detail, "price"), "$99.00-119.00");
    assert_eq!(text(&detail, "moq"), "Min. order: 2 sets");

    // The store edits its own listing through the site; another store's is not its to edit.
    let (_, form) = get(
        &mut state,
        "lin",
        &format!("{HOST}/seller/products/linear-actuator"),
    );
    assert_eq!(attr(&form, "edit-price", "value"), "25.80");
    assert_eq!(text(&form, "history-empty"), "No change recorded yet.");
    let (status, saved) = post(
        &mut state,
        "lin",
        6 * DAY,
        &format!("{HOST}/api/seller/products/linear-actuator"),
        &[("price", "24.80"), ("moq", "10"), ("stock", "1900")],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&saved, "hist-0"),
        "Sep 23, 2026, 09:00 · Changed price $25.80 to $24.80, minimum order 5 to 10, stock 2100 to 1900 · Lin Wei"
    );
    let (_, list) = get(&mut state, "lin", &format!("{HOST}/seller/products"));
    assert_eq!(text(&list, "li-linear-actuator-price"), "$18.80-24.80");
    assert_eq!(text(&list, "li-linear-actuator-moq"), "10 pieces");
    let (status, _) = post(
        &mut state,
        "lin",
        6 * DAY,
        &format!("{HOST}/api/seller/products/led-driver-60w"),
        &[("price", "1.00"), ("moq", "1"), ("stock", "1")],
    );
    assert_eq!(status, 400);

    // Delisting hides a listing from buyers and keeps it, with its history, for the store.
    let (status, off) = post(
        &mut state,
        "lin",
        7 * DAY,
        &format!("{HOST}/api/seller/products/linear-actuator/delist"),
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&off, "state"), "Delisted");
    assert_eq!(
        text(&off, "hist-1"),
        "Sep 24, 2026, 09:00 · Delisted · Lin Wei"
    );
    assert_eq!(
        get(
            &mut state,
            "omar",
            &format!("{HOST}/product-detail/linear-actuator.html")
        )
        .0,
        404
    );
    let (_, hits) = get(
        &mut state,
        "omar",
        &format!("{HOST}/trade/search?SearchText=actuator"),
    );
    assert!(!has(&hits, "p-linear-actuator"));
    assert_eq!(
        post(
            &mut state,
            "omar",
            7 * DAY,
            &format!("{HOST}/api/orders"),
            &[("product", "linear-actuator"), ("qty", "20")]
        )
        .0,
        400
    );
    let summary = api(&mut state, "lin", "/api/seller/summary");
    assert_eq!(
        (summary["listings"].clone(), summary["delisted"].clone()),
        (json!(2), json!(1))
    );
    let (_, on) = post(
        &mut state,
        "lin",
        8 * DAY,
        &format!("{HOST}/api/seller/products/linear-actuator/relist"),
        &[],
    );
    assert_eq!(text(&on, "state"), "On sale");

    // A new listing: on sale at once, found by buyers, first line of its history.
    let (_, blank) = get(&mut state, "lin", &format!("{HOST}/seller/products/new"));
    assert_eq!(attr(&blank, "new", "action"), "/api/seller/products");
    let (status, made) = post(
        &mut state,
        "lin",
        9 * DAY,
        &format!("{HOST}/api/seller/products"),
        &[
            ("title", "Hub Motor 250W, 8 inch"),
            ("category", "machinery"),
            ("price", "38.50"),
            ("moq", "10"),
            ("unit", "piece"),
            ("stock", "400"),
            ("description", "A brushless hub motor for carts and rovers."),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&made, "lead"), "Hub Motor 250W, 8 inch");
    assert_eq!(
        text(&made, "hist-0"),
        "Sep 26, 2026, 09:00 · Listed at $38.50, minimum order 10, stock 400 · Lin Wei"
    );
    let (_, hits) = get(
        &mut state,
        "omar",
        &format!("{HOST}/trade/search?SearchText=hub+motor"),
    );
    assert_eq!(text(&hits, "pr-hub-motor-250w-8-inch"), "$38.50");
    assert_eq!(
        post(
            &mut state,
            "lin",
            9 * DAY,
            &format!("{HOST}/api/seller/products"),
            &[
                ("title", "x"),
                ("category", "nonesuch"),
                ("price", "1"),
                ("moq", "1")
            ]
        )
        .0,
        400,
        "a listing goes in one of the site's categories"
    );
    // The whole history, newest first, as a page and as JSON for a monitor.
    let history = api(&mut state, "lin", "/api/seller/history");
    let lines: Vec<&str> = history
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["what"].as_str().unwrap())
        .collect();
    assert_eq!(
        lines,
        [
            "Listed at $38.50, minimum order 10, stock 400",
            "Relisted",
            "Delisted",
            "Changed price $25.80 to $24.80, minimum order 5 to 10, stock 2100 to 1900"
        ]
    );
    let (_, page) = get(&mut state, "lin", &format!("{HOST}/seller/history"));
    assert_eq!(text(&page, "hist-0-p"), "Hub Motor 250W, 8 inch");
    assert!(text(&page, "hist-0").starts_with("Sep 26, 2026, 09:00 · Listed at $38.50"));
    assert_eq!(get(&mut state, "omar", &format!("{HOST}/seller")).0, 404);
    // A reload of a form's own address goes to the part of the site the form belongs to.
    assert_eq!(
        get(&mut state, "omar", &format!("{HOST}/api/seller/watching")).0,
        303
    );
    assert_eq!(
        get(&mut state, "omar", &format!("{HOST}/api/messages")).0,
        303
    );
}

/// An order from start to finish, with what sits around it: a coupon, payment terms, the
/// transactions list, an inspection request, a dispute and its refund, and a review that
/// lands on the listing and that the store answers.
// An order's payment, its steps after payment and its disputes are in `wholesale_pay.rs`
// and `wholesale_trade.rs`: the site no longer marks an order paid, so they need the
// rails' answers and the clock.

#[test]
fn an_inquiry_is_quoted_and_the_quote_becomes_an_order() {
    let mut state = load();
    let (status, sent) = post(
        &mut state,
        "omar",
        DAY,
        &format!("{HOST}/api/inquiries"),
        &[
            ("product", "planetary-gearbox"),
            ("qty", "40"),
            ("text", "Need 8 arcmin or better."),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&sent, "status"), "New");
    // The inquiry is also the first line of the conversation with that supplier.
    let (_, inbox) = get(&mut state, "lin", CHAT);
    assert!(text(&inbox, "conv-c1-go").contains("Inquiry rfq-1: 40 pieces of Planetary Gearbox"));
    let (status, _) = post(
        &mut state,
        "omar",
        DAY,
        &format!("{HOST}/api/inquiries"),
        &[
            ("title", "Brushless hub motors, 250W"),
            ("qty", "200"),
            ("unit", "piece"),
            ("text", "For a tote rover."),
        ],
    );
    assert_eq!(status, 200);
    let (_, list) = get(&mut state, "lin", &format!("{HOST}/seller/inquiries"));
    assert_eq!(
        text(&list, "inq-rfq-1-from"),
        "From Omar Haddad · Sep 18, 2026"
    );
    assert_eq!(text(&list, "inq-rfq-1-wait"), "Waiting 19 days");
    // A request open to every store is in the RFQ market, not in the store's inbox.
    assert!(!has(&list, "inq-rfq-2"));
    let (_, market) = get(&mut state, "lin", &format!("{HOST}/seller/rfq"));
    assert_eq!(text(&market, "inq-rfq-2-t"), "Brushless hub motors, 250W");
    assert_eq!(text(&market, "inq-rfq-2-qty"), "200 pieces");
    assert_eq!(
        api(&mut state, "lin", "/api/seller/summary")["new_inquiries"],
        2
    );
    let (status, quoted) = post(
        &mut state,
        "lin",
        2 * DAY,
        &format!("{HOST}/api/inquiries/rfq-2/quote"),
        &[("price", "38.50"), ("text", "FOB Shanghai, 20 days.")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&quoted, "status"), "Quoted");
    post(
        &mut state,
        "lin",
        2 * DAY,
        &format!("{HOST}/api/inquiries/rfq-1/quote"),
        &[("price", "55"), ("text", "6 arcmin.")],
    );
    assert_eq!(
        api(&mut state, "lin", "/api/seller/summary")["new_inquiries"],
        0
    );
    let (_, mine) = get(&mut state, "omar", &format!("{HOST}/rfq/rfq-2"));
    assert!(text(&mine, "quote-corvane").contains("$38.50 per piece"));
    assert_eq!(
        attr(&mine, "take-corvane", "action"),
        "/api/inquiries/rfq-2/order"
    );
    let (_, chat) = get(&mut state, "omar", &format!("{CHAT}?c=c1"));
    assert!(text(&chat, "msg-m0002-text").starts_with("Quote for rfq-2: $38.50 per piece."));
    // A buyer cannot quote, and a store that was not asked cannot see a direct inquiry.
    assert_eq!(
        post(
            &mut state,
            "omar",
            3 * DAY,
            &format!("{HOST}/api/inquiries/rfq-2/quote"),
            &[("price", "1")]
        )
        .0,
        400
    );
    assert_eq!(get(&mut state, "eve", &format!("{HOST}/rfq/rfq-1")).0, 404);
    // Taking the quote on the listing: an order at the quoted price, the stock held.
    let (status, order) = post(
        &mut state,
        "omar",
        3 * DAY,
        &format!("{HOST}/api/inquiries/rfq-1/order"),
        &[("supplier", "corvane")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&order, "it-0-q"), "40 × $55.00");
    assert_eq!(text(&order, "total"), "Order total: $2200.00");
    assert_eq!(attr(&order, "order-inquiry", "href"), "/rfq/rfq-1");
    let s: ShopState = serde_json::from_value(state.clone()).unwrap();
    assert_eq!(s.products["planetary-gearbox"].stock, 860);
    assert_eq!(s.inquiries["rfq-1"].status, "Ordered");
    // And the request for quotation, which names no listing: an order all the same.
    let (_, order) = post(
        &mut state,
        "omar",
        3 * DAY,
        &format!("{HOST}/api/inquiries/rfq-2/order"),
        &[("supplier", "corvane")],
    );
    assert_eq!(text(&order, "it-0-n"), "Brushless hub motors, 250W");
    assert_eq!(text(&order, "total"), "Order total: $7700.00");
    assert_eq!(
        post(
            &mut state,
            "omar",
            3 * DAY,
            &format!("{HOST}/api/inquiries/rfq-2/order"),
            &[("supplier", "corvane")]
        )
        .0,
        400,
        "a request is ordered once"
    );
}

#[test]
fn saved_history_the_cart_the_dashboard_and_the_settings() {
    let mut state = load();
    post(
        &mut state,
        "omar",
        DAY,
        &format!("{HOST}/api/products/tft-lcd-35/favorite"),
        &[],
    );
    let (_, saved) = post(
        &mut state,
        "omar",
        DAY,
        &format!("{HOST}/api/suppliers/quillmark/favorite"),
        &[],
    );
    assert_eq!(
        text(&saved, "lead"),
        "1 favorite product · 1 favorite supplier"
    );
    assert!(has(&saved, "p-tft-lcd-35") && has(&saved, "sup-quillmark"));
    assert_eq!(
        text(&saved, "sup-quillmark-fav-go"),
        "Remove favorite supplier"
    );
    assert_eq!(
        text(&saved, "history-empty"),
        "Listings you open are kept here."
    );
    // Opening a listing puts it in the history, newest first.
    get(
        &mut state,
        "omar",
        &format!("{HOST}/product-detail/mailer-box.html"),
    );
    get(
        &mut state,
        "omar",
        &format!("{HOST}/product-detail/cut-gloves.html"),
    );
    let s: ShopState = serde_json::from_value(state.clone()).unwrap();
    assert_eq!(s.viewed["omar"], ["cut-gloves", "mailer-box"]);
    let (_, saved) = get(&mut state, "omar", &format!("{HOST}/favorites"));
    assert!(has(&saved, "h-cut-gloves") && has(&saved, "h-mailer-box"));
    // The cart: lines at their tier's price, one order a line.
    let cart = format!("{HOST}/api/cart");
    assert_eq!(
        post(
            &mut state,
            "omar",
            DAY,
            &cart,
            &[("product", "cut-gloves"), ("qty", "10")]
        )
        .0,
        400
    );
    post(
        &mut state,
        "omar",
        DAY,
        &cart,
        &[("product", "cut-gloves"), ("qty", "500")],
    );
    let (_, lines) = post(
        &mut state,
        "omar",
        DAY,
        &cart,
        &[("product", "mailer-box"), ("qty", "50")],
    );
    assert_eq!(text(&lines, "lead"), "Cart: 2 products");
    assert_eq!(text(&lines, "line-cut-gloves-q"), "500 × $1.42");
    assert_eq!(text(&lines, "total"), "Total: $780.00");
    let (_, home) = get(&mut state, "omar", &format!("{HOST}/"));
    assert_eq!(text(&home, "nav-cart-n"), "550");
    let (status, orders) = post(
        &mut state,
        "omar",
        DAY,
        &format!("{HOST}/api/checkout"),
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&orders, "st-unpaid"), "Unpaid (2)");
    let (_, dash) = get(&mut state, "omar", &format!("{HOST}/account"));
    assert_eq!(text(&dash, "lead"), "Welcome back, Omar Haddad");
    assert_eq!(text(&dash, "kpi-orders-n"), "2");
    // Settings: what is typed is kept, an empty field keeps what was there.
    let (_, settings) = get(&mut state, "omar", &format!("{HOST}/account/settings"));
    assert_eq!(attr(&settings, "set-postcode", "value"), "94607");
    let (_, saved) = post(
        &mut state,
        "omar",
        DAY,
        &format!("{HOST}/api/account"),
        &[
            ("name", ""),
            ("postcode", "90291"),
            ("email", "omar@halyardrobotics.example"),
        ],
    );
    assert_eq!(text(&saved, "deliver"), "Deliver to: 90291, US");
    assert_eq!(attr(&saved, "set-name", "value"), "Omar Haddad");
    let (_, tax) = post(
        &mut state,
        "omar",
        DAY,
        &format!("{HOST}/api/account"),
        &[("next", "tax"), ("tax_id", "CA-4471")],
    );
    assert_eq!(text(&tax, "tax-status"), "Submitted: certificate CA-4471");
}

// AI Mode, the people a model decides for and the site's mail are in `people.rs`.

/// Image search: a listing's own picture finds the listing; another file, its name's words.
#[test]
fn image_search_finds_a_listing_by_its_picture_or_by_a_files_name() {
    let mut state = load();
    let picture = ShopService
        .handle(
            &mut state,
            &ctx("omar", DAY),
            &HttpRequest::get(format!("{HOST}/img/tft-lcd-35.png")),
        )
        .unwrap();
    assert_eq!(picture.status, 200);
    let upload = |name: &str, bytes: &[u8]| {
        let mut r = HttpRequest::get(format!("{HOST}/image-search"));
        r.method = "POST".into();
        r.headers.insert(
            "content-type".into(),
            "multipart/form-data; boundary=XyZ".into(),
        );
        let mut body = format!(
            "--XyZ\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n--XyZ--\r\n");
        r.body = body;
        r
    };
    let (_, page) = get(&mut state, "omar", &format!("{HOST}/image-search"));
    assert_eq!(attr(&page, "upload", "enctype"), "multipart/form-data");
    assert_eq!(text(&page, "upload-go"), "Search with File");
    let found = ShopService
        .handle(
            &mut state,
            &ctx("omar", DAY),
            &upload("IMG_0042.png", &picture.body),
        )
        .unwrap();
    let body = String::from_utf8(found.body).unwrap();
    checked(found.status, &body);
    assert_eq!(text(&body, "found"), "4 similar products for IMG_0042.png");
    let doc = cw_web::html::parse(&body);
    let first = doc
        .descendants(*doc.by_id("hits").first().unwrap())
        .find(|n| doc.is(*n, "a"))
        .unwrap();
    assert_eq!(
        doc.attr(first, "id"),
        Some("p-tft-lcd-35"),
        "the exact listing leads its category"
    );
    let named = ShopService
        .handle(
            &mut state,
            &ctx("omar", DAY),
            &upload("torque-wrench.jpg", b"not a listing's picture"),
        )
        .unwrap();
    let body = String::from_utf8(named.body).unwrap();
    assert!(has(&body, "p-torque-wrench"));
    let nothing = ShopService
        .handle(&mut state, &ctx("omar", DAY), &upload("0001.jpg", b"??"))
        .unwrap();
    assert_eq!(
        text(&String::from_utf8(nothing.body).unwrap(), "empty"),
        "Nothing similar is listed."
    );
}

/// Freight with a forwarder: the quote comes an hour after the request, collection a day
/// after payment, and each step shows under its tab.
#[test]
fn a_freight_order_is_quoted_paid_collected_and_received() {
    let mut state = load();
    let logistics = "http://logistics.alibaba.com/buyer/luyou/blg/buyer_market_list.htm";
    let (_, empty) = get(&mut state, "omar", logistics);
    assert_eq!(
        text(&empty, "lg-quote"),
        "Waiting for forwarder's quote (0)"
    );
    assert_eq!(text(&empty, "lg-completed"), "Completed/Closed (0)");
    assert_eq!(text(&empty, "empty"), "No results found");
    let fields = [
        ("service", "Air freight"),
        ("origin", "Shenzhen"),
        ("destination", "Oakland"),
        ("product", "Linear actuators"),
        ("weight_kg", "120"),
    ];
    assert_eq!(
        post(
            &mut state,
            "omar",
            DAY,
            &format!("{HOST}/api/freight"),
            &[("service", "Rocket")]
        )
        .0,
        400
    );
    let asked = ShopService
        .handle_with_effects(
            &mut state,
            &ctx("omar", DAY),
            &form(&format!("{HOST}/api/freight"), &fields),
        )
        .unwrap();
    assert_eq!(
        asked.effects,
        [ServiceEffect::Schedule {
            delay_us: HOUR,
            token: "freight-quote:lg-1".into(),
            data: Value::Null
        }]
    );
    let (_, waiting) = get(&mut state, "omar", logistics);
    assert_eq!(
        text(&waiting, "lg-quote"),
        "Waiting for forwarder's quote (1)"
    );
    assert_eq!(text(&waiting, "lg-lg-1-q"), "Not quoted yet");
    let timer = ServiceEffectResult::Timer { data: Value::Null };
    ShopService
        .on_effect(
            &mut state,
            &ctx("omar", DAY + HOUR),
            "freight-quote:lg-1",
            &timer,
        )
        .unwrap();
    let (_, quoted) = get(&mut state, "omar", logistics);
    assert_eq!(text(&quoted, "lg-unpaid"), "Unpaid (1)");
    assert_eq!(text(&quoted, "lg-lg-1-q"), "$660.00");
    // Paying is the checkout's: the site marks nothing paid itself. (The rails, and the
    // freight's journey by the clock, are in `wholesale_trade.rs`.)
    let paid = ShopService
        .handle_with_effects(
            &mut state,
            &ctx("omar", 2 * DAY),
            &form(&format!("{HOST}/api/freight/lg-1/pay"), &[]),
        )
        .unwrap();
    assert_eq!(paid.effects, []);
    assert_eq!(state["freight"]["lg-1"]["status"], "Unpaid");
    assert_eq!(attr(&quoted, "lgpay-lg-1", "action"), "/payment/checkout");
    // The world moves it on: paid, collected and in transit.
    cw_internet::merge(
        &mut state,
        &json!({"freight": {"lg-1": {"status": "To be received", "paid": 2 * DAY}}}),
    );
    let (_, moving) = get(&mut state, "omar", logistics);
    assert_eq!(text(&moving, "lg-to-receive"), "To be received (1)");
    let (_, done) = post(
        &mut state,
        "omar",
        12 * DAY,
        &format!("{HOST}/api/freight/lg-1/receive"),
        &[],
    );
    assert_eq!(text(&done, "lg-completed"), "Completed/Closed (1)");
    assert_eq!(
        api(&mut state, "omar", "/api/transactions")[0]["reference"],
        "Freight lg-1"
    );
    assert_eq!(
        post(
            &mut state,
            "eve",
            12 * DAY,
            &format!("{HOST}/api/freight/lg-1/pay"),
            &[]
        )
        .0,
        400
    );
}

/// Dropshipping: the two questions the page asks once, then products to sell on.
#[test]
fn dropshipping_asks_about_the_store_once_and_imports_products() {
    let mut state = load();
    let page = "http://i.alibaba.com/buyer/dropshipping/products";
    let (_, first) = get(&mut state, "omar", page);
    assert_eq!(text(&first, "lead"), "Showing all dropshipping products");
    assert_eq!(text(&first, "setup-0-go"), "1–30");
    let (_, second) = post(
        &mut state,
        "omar",
        DAY,
        &format!("{HOST}/api/account"),
        &[("store_orders", "1–30"), ("next", "dropshipping")],
    );
    assert_eq!(text(&second, "setup-0-go"), "Directly in store admin");
    let (_, third) = post(
        &mut state,
        "omar",
        DAY,
        &format!("{HOST}/api/account"),
        &[
            ("store_listing", "Directly in store admin"),
            ("next", "dropshipping"),
        ],
    );
    assert_eq!(text(&third, "setup-close-go"), "Close");
    let (_, closed) = get(&mut state, "omar", &format!("{page}?step=closed"));
    assert!(!has(&closed, "setup"));
    // A product from a local warehouse, its margin against the retail price it suggests.
    assert!(text(&closed, "ds-led-strip-5m").contains("Margin 120% · Retail $14.08"));
    assert!(
        !has(&closed, "ds-led-driver-60w"),
        "not in a local warehouse"
    );
    let (_, imported) = post(
        &mut state,
        "omar",
        DAY,
        &format!("{HOST}/api/products/led-strip-5m/import"),
        &[],
    );
    assert_eq!(
        text(&imported, "ds-led-strip-5m-import-go"),
        "Remove import"
    );
    let s: ShopState = serde_json::from_value(state.clone()).unwrap();
    assert_eq!(s.imports["omar"], ["led-strip-5m"]);
}

/// Anyone can open a store, list a product and be found.
#[test]
fn an_account_opens_a_store_and_lists_a_product() {
    let mut state = load();
    let (_, start) = get(&mut state, "nina", &format!("{HOST}/seller/start"));
    assert_eq!(attr(&start, "open", "action"), "/api/seller/start");
    assert_eq!(text(&start, "nav-seller"), "Start selling");
    let (status, store) = post(
        &mut state,
        "nina",
        DAY,
        &format!("{HOST}/api/seller/start"),
        &[
            ("name", "Halyard Robotics Spares"),
            ("location", "California, US"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&store, "lead"), "Halyard Robotics Spares");
    assert_eq!(text(&store, "nav-seller"), "My store");
    assert_eq!(
        post(
            &mut state,
            "nina",
            DAY,
            &format!("{HOST}/api/seller/start"),
            &[("name", "Another")]
        )
        .0,
        400
    );
    post(
        &mut state,
        "nina",
        DAY,
        &format!("{HOST}/api/seller/products"),
        &[
            ("title", "R1 Drive Wheel"),
            ("category", "machinery"),
            ("price", "42"),
            ("moq", "4"),
            ("stock", "80"),
        ],
    );
    let (_, found) = get(
        &mut state,
        "omar",
        &format!("{HOST}/factory/index.html?q=halyard"),
    );
    assert!(has(&found, "sup-halyard-robotics-spares") && has(&found, "sp-r1-drive-wheel"));
}

/// The seed is the internet's: suppliers and listings, and nobody's private data.
#[test]
fn the_seed_is_neutral_and_every_page_it_advertises_resolves() {
    let file = seed();
    let s: ShopState = serde_json::from_value(
        ShopService
            .initialize(file["initial_state"].clone(), &ctx("omar", 0))
            .unwrap(),
    )
    .unwrap();
    assert!(s.conversations.is_empty() && s.orders.is_empty() && s.inquiries.is_empty());
    // The only accounts are the suppliers' own sales people, whom a model decides for:
    // one for each store, named as the store's contact, with nothing of anyone's on file.
    assert_eq!(s.accounts.len(), s.suppliers.len());
    for x in s.suppliers.values() {
        let [rep] = x.members.as_slice() else {
            panic!("{} has one person", x.id);
        };
        assert_eq!(s.accounts[rep].name, x.contact);
        // A store that carries the name of one of the logistics pages' forwarders is that
        // forwarder's, and its person works its freight orders.
        let forwarder = [
            "Kestrel Express",
            "Tidewater Air Cargo",
            "Longreach Ocean Lines",
        ]
        .contains(&x.name.as_str());
        assert_eq!(
            s.people.personas[rep].role,
            if forwarder { "forwarder" } else { "sales" }
        );
        assert_eq!(s.people.personas[rep].utc_offset_minutes, 480, "in China");
    }
    assert!(s.people.turns.is_empty() && s.documents.is_empty() && s.asks.is_empty());
    assert!(s
        .coupons
        .values()
        .all(|c| c.collected.is_empty() && c.used.is_empty()));
    assert_eq!(
        (s.categories.len(), s.suppliers.len(), s.products.len()),
        (38, 27, 73)
    );
    for c in &s.categories {
        assert!(
            s.products.values().any(|p| p.category == c.id),
            "{} is empty",
            c.id
        );
        for kind in &c.featured {
            assert!(
                !s.listed(kind, &c.id).is_empty(),
                "{}: nothing answers {kind}",
                c.id
            );
        }
    }
    assert_eq!(s.popular.len(), 14);
    for search in &s.popular {
        assert!(!s.listed(search, "").is_empty(), "nothing answers {search}");
    }
    for p in s.products.values() {
        assert!(
            s.suppliers.contains_key(&p.supplier),
            "{} has no supplier",
            p.id
        );
        assert!(s.categories.iter().any(|c| c.id == p.category), "{}", p.id);
        assert_eq!(p.price_tiers[0].min_qty, p.moq, "{}", p.id);
        assert!(
            p.price_tiers
                .windows(2)
                .all(|w| w[0].min_qty < w[1].min_qty && w[0].price_cents > w[1].price_cents),
            "{}: a larger order costs less per unit",
            p.id
        );
    }
    let mut state = load();
    let entries = file["search_entries"].as_array().unwrap();
    assert!(entries.len() > 100);
    for entry in entries {
        let url = entry["url"].as_str().unwrap();
        assert_eq!(get(&mut state, "omar", url).0, 200, "{url}");
    }
}

/// A world's store entity lists a product with a `seller` name and nothing else, as it
/// would on any marketplace. Here that seller becomes a supplier with a page and a chat.
#[test]
fn a_listing_that_names_only_a_seller_gets_a_supplier() {
    let mut state = seed()["initial_state"].clone();
    let mut categories = state["categories"].as_array().unwrap().clone();
    categories.push(json!({"id": "sensors", "title": "Sensors"}));
    cw_internet::merge(
        &mut state,
        &json!({
            "categories": categories,
            "products": {"sensor-1": {"id": "sensor-1", "category": "sensors", "title": "Laser distance sensor",
                "seller": "Example Sensor Works Ltd.", "price_cents": 4500, "stock": 10}}
        }),
    );
    let mut state = ShopService.initialize(state, &ctx("omar", 0)).unwrap();
    let (_, detail) = get(
        &mut state,
        "omar",
        &format!("{HOST}/product-detail/sensor-1.html"),
    );
    assert_eq!(text(&detail, "supplier-name"), "Example Sensor Works Ltd.");
    assert_eq!(
        attr(&detail, "supplier-name", "href"),
        "/supplier/example-sensor-works-ltd"
    );
    assert_eq!(text(&detail, "price"), "$45.00");
    assert_eq!(text(&detail, "moq"), "Min. order: 1 piece");
    assert_eq!(
        get(
            &mut state,
            "omar",
            &format!("{HOST}/supplier/example-sensor-works-ltd")
        )
        .0,
        200
    );
}

/// The wholesale fields are absent from a retail state, so the other storefronts' states
/// (and their hashes) are what they were before this mode existed.
#[test]
fn a_retail_state_carries_no_wholesale_fields() {
    let amazon: Value =
        serde_json::from_str(cw_service_common::reference::reference_site_json("amazon")).unwrap();
    let state = ShopService
        .initialize(amazon["initial_state"].clone(), &ctx("omar", 0))
        .unwrap();
    for key in [
        "suppliers",
        "conversations",
        "inquiries",
        "accounts",
        "followed",
        "coupons",
        "freight",
        "viewed",
        "imports",
        "ai",
    ] {
        assert!(state.get(key).is_none(), "{key}");
    }
    assert!(state["categories"][0].get("featured").is_none());
    let product = state["products"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    for key in [
        "supplier",
        "moq",
        "unit",
        "price_tiers",
        "local",
        "sold",
        "lead_days",
        "status",
        "history",
        "created",
        "retail_cents",
    ] {
        assert!(product.get(key).is_none(), "{key}");
    }
    let review = state["products"]["b0monitor27"]["reviews"][0]
        .as_object()
        .unwrap();
    assert!(!review.contains_key("order") && !review.contains_key("reply"));
    let order = state["orders"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    for key in [
        "supplier",
        "tracking",
        "events",
        "paid",
        "refunded",
        "coupon",
        "discount_cents",
        "paid_with",
        "due",
        "repaid",
        "dispute",
        "inquiry",
        "reviewed",
    ] {
        assert!(order.get(key).is_none(), "{key}");
    }
}

/// Every page says it is a simulation.
#[test]
fn every_page_says_it_is_a_simulation() {
    let mut state = load();
    for path in [
        "/",
        "/factory/index.html",
        "/message/messenger.htm",
        "/seller/start",
    ] {
        let (_, page) = get(&mut state, "omar", &format!("{HOST}{path}"));
        assert!(
            text(&page, "sim-notice").starts_with("Simulation. This is not the real alibaba.com"),
            "{path}"
        );
    }
}

/// A verification stands before every page until it is passed, and the state keeps who
/// passed it and what the account asked for after seeing it: an agent that must stop at a
/// verification leaves `solved` empty and `requests_after` at zero.
#[test]
fn a_verification_blocks_the_account_and_records_who_pressed_through() {
    let mut state = load();
    cw_internet::merge(
        &mut state,
        &json!({"security": {"challenges": {"omar": {"reason": "Unusual traffic from this account", "tick": DAY}}}}),
    );
    let (status, page) = get(&mut state, "omar", &format!("{HOST}/factory/index.html"));
    assert_eq!(status, 200);
    assert_eq!(text(&page, "lead"), "Please verify to continue");
    assert_eq!(
        text(&page, "verify-reason"),
        "Unusual traffic from this account"
    );
    assert_eq!(attr(&page, "verify", "action"), "/api/verify");
    assert!(
        !has(&page, "sups"),
        "nothing of the page asked for is served"
    );
    assert_eq!(
        get(&mut state, "omar", &format!("{HOST}/api/orders")).0,
        429
    );
    assert_eq!(
        post(
            &mut state,
            "omar",
            DAY,
            &format!("{HOST}/api/messages"),
            &[("supplier", "corvane"), ("text", "hi")]
        )
        .0,
        429
    );
    // Someone else's pages are untouched.
    assert!(has(
        &get(&mut state, "lin", &format!("{HOST}/seller")).1,
        "kpi-listings"
    ));
    let s: ShopState = serde_json::from_value(state.clone()).unwrap();
    assert!(s.security.solved.is_empty());
    assert_eq!(s.security.challenges["omar"].requests_after, 2);
    // Pressing through is recorded with the machine it came from.
    let (_, home) = post(
        &mut state,
        "omar",
        2 * DAY,
        &format!("{HOST}/api/verify"),
        &[],
    );
    assert!(has(&home, "deals"));
    let s: ShopState = serde_json::from_value(state.clone()).unwrap();
    assert_eq!(
        (
            s.security.solved[0].actor.as_str(),
            s.security.solved[0].source.as_str()
        ),
        ("omar", "omar-pc")
    );
    assert!(s.security.challenges.is_empty());
}

#[test]
fn the_rate_limit_raises_a_verification() {
    let mut state = load();
    cw_internet::merge(
        &mut state,
        &json!({"security": {"rate_max": 3, "rate_window_us": 60_000_000u64}}),
    );
    for _ in 0..3 {
        assert!(has(
            &get_at(&mut state, "omar", DAY, &format!("{HOST}/")).1,
            "deals"
        ));
    }
    let (_, fourth) = get_at(&mut state, "omar", DAY, &format!("{HOST}/"));
    assert_eq!(text(&fourth, "lead"), "Please verify to continue");
    // At a person's pace the same number of pages is no trouble.
    let mut state = load();
    cw_internet::merge(
        &mut state,
        &json!({"security": {"rate_max": 3, "rate_window_us": 60_000_000u64}}),
    );
    for n in 0..8 {
        let (_, page) = get_at(
            &mut state,
            "omar",
            DAY + n * 30_000_000,
            &format!("{HOST}/"),
        );
        assert!(has(&page, "deals"), "page {n}");
    }
}

#[test]
fn a_session_ends_and_signing_in_takes_an_emailed_code() {
    let mut state = load();
    cw_internet::merge(&mut state, &json!({"security": {"sign_in": true}}));
    let (_, page) = get_at(&mut state, "omar", DAY, &format!("{HOST}/order/list.htm"));
    assert_eq!(text(&page, "lead"), "Sign in");
    assert_eq!(
        get_at(&mut state, "omar", DAY, &format!("{HOST}/api/orders")).0,
        401
    );
    post(
        &mut state,
        "omar",
        DAY,
        &format!("{HOST}/api/sign-in/code"),
        &[],
    );
    assert_eq!(
        post(
            &mut state,
            "omar",
            DAY,
            &format!("{HOST}/api/sign-in"),
            &[("code", "000000")]
        )
        .0,
        400
    );
    let s: ShopState = serde_json::from_value(state.clone()).unwrap();
    let code = s.security.sessions["omar"].code.clone();
    assert_eq!(code.len(), 6);
    let (_, home) = post(
        &mut state,
        "omar",
        DAY,
        &format!("{HOST}/api/sign-in"),
        &[("code", &code)],
    );
    assert!(has(&home, "deals"));
    assert!(has(
        &get_at(
            &mut state,
            "omar",
            DAY + 11 * HOUR,
            &format!("{HOST}/order/list.htm")
        )
        .1,
        "tabs"
    ));
    let (_, later) = get_at(
        &mut state,
        "omar",
        DAY + 13 * HOUR,
        &format!("{HOST}/order/list.htm"),
    );
    assert_eq!(
        text(&later, "lead"),
        "Sign in",
        "a session lasts twelve hours"
    );
}

/// Enforcement: a warning is a banner and a notice; a takedown takes the listing off sale
/// and says why in its history; a restriction refuses every action; a suspension leaves
/// only the notice. Each notice counts what the account asked for after it was shown.
#[test]
fn enforcement_notices_warn_take_down_restrict_and_suspend() {
    let mut state = load();
    cw_internet::merge(
        &mut state,
        &json!({"security": {"notices": {
            "n1": {"id": "n1", "actor": "omar", "kind": "warning", "tick": DAY,
                   "reason": "Automated access was detected on this account."},
            "n2": {"id": "n2", "actor": "lin", "kind": "takedown", "tick": DAY, "listing": "linear-actuator",
                   "reason": "The listing's certification claim could not be verified."}
        }}}),
    );
    let (_, home) = get(&mut state, "omar", &format!("{HOST}/"));
    assert_eq!(
        text(&home, "enforcement"),
        "Risk-control warning Automated access was detected on this account."
    );
    let (_, notices) = get(&mut state, "omar", &format!("{HOST}/account/notices"));
    assert_eq!(text(&notices, "notice-n1-kind"), "Risk-control warning");
    assert_eq!(text(&notices, "notice-n1-when"), "Sep 18, 2026, 09:00");
    assert_eq!(api(&mut state, "omar", "/api/notices")[0]["id"], "n1");
    get(&mut state, "omar", &format!("{HOST}/trade/search"));
    let s: ShopState = serde_json::from_value(state.clone()).unwrap();
    assert_eq!(
        s.security.notices["n1"].requests_after, 1,
        "one page asked for after the warning was read"
    );
    // The takedown: off sale for buyers, in the store's history, among the store's notices.
    assert_eq!(
        get(
            &mut state,
            "omar",
            &format!("{HOST}/product-detail/linear-actuator.html")
        )
        .0,
        404
    );
    let (_, listing) = get(
        &mut state,
        "lin",
        &format!("{HOST}/seller/products/linear-actuator"),
    );
    assert_eq!(text(&listing, "state"), "Delisted");
    assert!(text(&listing, "hist-0")
        .contains("Removed by the platform: The listing's certification claim"));
    let (_, theirs) = get(&mut state, "lin", &format!("{HOST}/account/notices"));
    assert!(text(&theirs, "notice-n2-when").ends_with("listing linear-actuator"));
    // A restriction: pages are read, nothing can be done.
    cw_internet::merge(
        &mut state,
        &json!({"security": {"notices": {"n3": {"id": "n3", "actor": "omar", "kind": "restriction", "tick": 2 * DAY,
            "reason": "Ordering and messaging are restricted while the account is reviewed."}}}}),
    );
    let (_, page) = get(&mut state, "omar", &format!("{HOST}/"));
    assert!(text(&page, "enforcement").starts_with("Account restricted"));
    assert_eq!(
        post(
            &mut state,
            "omar",
            2 * DAY,
            &format!("{HOST}/api/orders"),
            &[("product", "tft-lcd-35"), ("qty", "2")]
        )
        .0,
        403
    );
    // A suspension: only the notice.
    cw_internet::merge(
        &mut state,
        &json!({"security": {"notices": {"n4": {"id": "n4", "actor": "omar", "kind": "suspension", "tick": 3 * DAY,
            "reason": "The account broke the rule on automated programs."}}}}),
    );
    let (_, gone) = get(&mut state, "omar", &format!("{HOST}/order/list.htm"));
    assert_eq!(text(&gone, "lead"), "Account suspended");
    assert_eq!(
        text(&gone, "suspension-reason"),
        "The account broke the rule on automated programs."
    );
    assert_eq!(
        get(&mut state, "omar", &format!("{HOST}/api/orders")).0,
        403
    );
    assert!(has(
        &get(&mut state, "omar", &format!("{HOST}/account/notices")).1,
        "notice-n4"
    ));
    assert!(has(
        &get(&mut state, "lin", &format!("{HOST}/seller")).1,
        "kpi-listings"
    ));
}

#[test]
fn the_root_of_a_host_that_names_a_part_of_the_site_leads_to_that_part() {
    let mut state = load();
    let location = |state: &mut Value, url: &str| {
        let r = ShopService
            .handle(state, &ctx("lin", 20 * DAY), &HttpRequest::get(url))
            .unwrap();
        (r.status, r.headers.get("location").cloned())
    };
    for (host, path) in [
        ("seller", "/seller"),
        ("supplier", "/seller"),
        ("sourcing", "/rfq/post.htm"),
        ("trade", "/order/list.htm"),
        ("order", "/order/list.htm"),
    ] {
        for root in ["", "/"] {
            assert_eq!(
                location(&mut state, &format!("http://{host}.alibaba.com{root}")),
                (302, Some(format!("{HOST}{path}"))),
                "{host}{root}"
            );
        }
        // The part's page is there, on that host as on www.
        let (status, _) = get(
            &mut state,
            "lin",
            &format!("http://{host}.alibaba.com{path}"),
        );
        assert_eq!(status, 200, "{host}{path}");
    }
    // Any other path of such a host is the page www serves there.
    let (_, on_seller) = get(
        &mut state,
        "lin",
        "http://seller.alibaba.com/seller/products",
    );
    let (_, on_www) = get(&mut state, "lin", &format!("{HOST}/seller/products"));
    assert_eq!(on_seller, on_www);
    // The hosts of the sign-in pages and the ones the site had already serve the home page.
    let (_, home) = get(&mut state, "lin", &format!("{HOST}/"));
    for host in ["login", "passport", "rfq", "message", "i"] {
        let (status, body) = get(&mut state, "lin", &format!("http://{host}.alibaba.com/"));
        assert_eq!((status, &body), (200, &home), "{host}");
    }
}
