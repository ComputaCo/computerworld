//! Sourcing on alibaba.com, the way a buyer's and a store's agents use it: a request for
//! quotation with its terms, files, ten quote slots and expiry; a store's quotation and
//! its monthly quota; the comparison; an order on a quote; sample orders; variants; the
//! form a store drafts an order on; buying again; and dropshipping. Each through the
//! pages' forms and through JSON, on the world clock.
use cw_protocol::{HttpRequest, HttpResponse};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_shop::{ShopService, ShopState};
use serde_json::{json, Value};

const HOST: &str = "http://www.alibaba.com";
/// One day of the world clock, which starts at 09:00 on Sep 17, 2026.
const DAY: u64 = 86_400_000_000;
const MINUTE: u64 = 60_000_000;

fn ctx(actor: &str, tick: u64) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: format!("{actor}-pc"),
        tick,
        seed: 1,
        instance: "alibaba".into(),
    }
}
/// The site with a world's people on it. `omar` and `eve` buy; `lin` runs Corvane, `bea`
/// Brightquay and `quinn` Quillmark (verified suppliers); `olive` runs Oakhollow (no
/// membership), `nora` Northmere (Gold Supplier), `gus` Greenhollow (Gold Supplier Plus).
fn load() -> Value {
    let mut state: Value =
        serde_json::from_str(cw_service_common::reference::reference_site_json("alibaba")).unwrap();
    let mut state = state["initial_state"].take();
    cw_internet::merge(
        &mut state,
        &json!({
            "suppliers": {
                "corvane": {"members": ["lin"]},
                "brightquay": {"members": ["bea"]},
                "quillmark": {"members": ["quinn"]},
                "oakhollow": {"members": ["olive"]},
                "northmere": {"members": ["nora"], "membership": {"tier": "gold"}},
                "greenhollow": {"members": ["gus"], "membership": {"tier": "gold-plus"}}
            },
            "accounts": {
                "omar": {"name": "Omar Haddad", "company": "Halyard Robotics", "country": "US",
                         "postcode": "94607"},
                "eve": {"name": "Eve Moreau", "company": "Moreau Supply"},
                "lin": {"name": "Lin Wei", "company": "Corvane Motion Technology Co., Ltd."}
            }
        }),
    );
    ShopService
        .initialize(state, &ctx("omar", 0))
        .expect("the seed loads")
}
fn checked(r: HttpResponse) -> (u16, String) {
    let body = String::from_utf8(r.body).unwrap_or_default();
    if r.status == 200 && body.starts_with("<!DOCTYPE html>") {
        cw_service_common::html::validate_strict(&body).unwrap_or_else(|e| panic!("{e}"));
    }
    (r.status, body)
}
fn get(state: &mut Value, actor: &str, tick: u64, path: &str) -> (u16, String) {
    checked(
        ShopService
            .handle(
                state,
                &ctx(actor, tick),
                &HttpRequest::get(format!("{HOST}{path}")),
            )
            .unwrap(),
    )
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
/// A browser's form with files: `multipart/form-data`.
fn multipart(path: &str, fields: &[(&str, &str)], files: &[(&str, &str, &[u8])]) -> HttpRequest {
    const BOUNDARY: &str = "----sourcing-test";
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    for (filename, mime, bytes) in files {
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; \
                 filename=\"{filename}\"\r\nContent-Type: {mime}\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    let mut r = HttpRequest::get(format!("{HOST}{path}"));
    r.method = "POST".into();
    r.headers.insert(
        "content-type".into(),
        format!("multipart/form-data; boundary={BOUNDARY}"),
    );
    r.body = body;
    r
}
/// A form pressed in a browser: the answer is the next page.
fn post(
    state: &mut Value,
    actor: &str,
    tick: u64,
    path: &str,
    body: &[(&str, &str)],
) -> (u16, String) {
    checked(
        ShopService
            .handle(state, &ctx(actor, tick), &form(path, body))
            .unwrap(),
    )
}
/// A program's call: JSON in, the record out.
fn call(state: &mut Value, actor: &str, tick: u64, path: &str, body: Value) -> (u16, Value) {
    let mut r = HttpRequest::get(format!("{HOST}{path}"));
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(&body).unwrap();
    let reply = ShopService.handle(state, &ctx(actor, tick), &r).unwrap();
    (
        reply.status,
        serde_json::from_slice(&reply.body).unwrap_or(Value::Null),
    )
}
fn api(state: &mut Value, actor: &str, tick: u64, path: &str) -> Value {
    let (status, body) = get(state, actor, tick, path);
    assert_eq!(status, 200, "{path}: {body}");
    serde_json::from_str(&body).unwrap()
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
/// The fields a form on a page would send, as the page filled them.
fn fields(body: &str, form: &str) -> Vec<(String, String)> {
    let doc = cw_web::html::parse(body);
    let node = *doc
        .by_id(form)
        .first()
        .unwrap_or_else(|| panic!("no #{form}"));
    let mut out = Vec::new();
    for field in doc.descendants(node) {
        let Some(name) = doc.attr(field, "name") else {
            continue;
        };
        let value = match doc.tag(field) {
            Some("input") => doc.attr(field, "value").unwrap_or_default().to_owned(),
            Some("select") => doc
                .descendants(field)
                .find(|o| doc.is(*o, "option") && doc.has_attr(*o, "selected"))
                .or_else(|| doc.descendants(field).find(|o| doc.is(*o, "option")))
                .and_then(|o| doc.attr(o, "value"))
                .unwrap_or_default()
                .to_owned(),
            _ => continue,
        };
        out.push((name.to_owned(), value));
    }
    out
}
/// Presses a form of a page with what the page put in it, and `more` typed over it.
fn press(
    state: &mut Value,
    actor: &str,
    tick: u64,
    page: &str,
    form_id: &str,
    more: &[(&str, &str)],
) -> (u16, String) {
    let mut sent = fields(page, form_id);
    for (k, v) in more {
        match sent.iter_mut().find(|(name, _)| name == k) {
            Some(slot) => slot.1 = (*v).to_owned(),
            None => sent.push(((*k).to_owned(), (*v).to_owned())),
        }
    }
    let pairs: Vec<(&str, &str)> = sent.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    post(state, actor, tick, &attr(page, form_id, "action"), &pairs)
}
fn shop(state: &Value) -> ShopState {
    serde_json::from_value(state.clone()).unwrap()
}
fn timer(state: &mut Value, tick: u64, token: &str) {
    ShopService
        .on_effect(
            state,
            &ctx("omar", tick),
            token,
            &ServiceEffectResult::Timer { data: Value::Null },
        )
        .unwrap();
}
/// A request for hub motors, open to every store.
fn hub_motors(state: &mut Value, tick: u64) -> String {
    let (status, i) = call(
        state,
        "omar",
        tick,
        "/api/inquiries",
        json!({"title": "Brushless hub motors, 250W", "category": "machinery", "qty": 200,
               "unit": "piece", "target": "40.00", "destination": "Oakland, US",
               "incoterm": "FOB", "text": "For a tote rover. IP54 or better."}),
    );
    assert_eq!(status, 200, "{i}");
    i["id"].as_str().unwrap().to_owned()
}

#[test]
fn a_request_for_quotation_carries_its_terms_its_files_and_its_expiry() {
    let mut state = load();
    let (status, page) = get(&mut state, "omar", DAY, "/rfq/post.htm");
    assert_eq!(status, 200);
    assert_eq!(attr(&page, "rfq", "action"), "/api/inquiries");
    assert_eq!(attr(&page, "rfq", "enctype"), "multipart/form-data");
    // The category's first choice is none: a form posted as it stands names no category.
    let select = &page[page.find("id=\"rfq-category\"").unwrap()..];
    let first = &select[select.find("<option").unwrap()..];
    assert!(
        first.starts_with("<option value selected>Any category</option>"),
        "{}",
        &first[..80]
    );
    for (id, name) in [
        ("rfq-title", "title"),
        ("rfq-category", "category"),
        ("rfq-qty", "qty"),
        ("rfq-unit", "unit"),
        ("rfq-target", "target"),
        ("rfq-destination", "destination"),
        ("rfq-incoterm", "incoterm"),
        ("rfq-text", "text"),
        ("rfq-expires", "expires"),
        ("rfq-file", "file"),
    ] {
        assert_eq!(attr(&page, id, "name"), name);
    }
    // Thirty days by default; the trade terms are the four the site trades on.
    assert_eq!(attr(&page, "rfq-expires", "value"), "2026-10-18");
    let sent = fields(&page, "rfq");
    assert!(sent.contains(&("incoterm".to_owned(), "FOB".to_owned())));
    // The form as a browser sends it, with a drawing attached.
    let drawing = b"%PDF-1.4 hub motor drawing";
    let request = multipart(
        "/api/inquiries",
        &[
            ("title", "Brushless hub motors, 250W"),
            ("category", "machinery"),
            ("qty", "200"),
            ("unit", "piece"),
            ("target", "40.00"),
            ("destination", "Oakland, US"),
            ("incoterm", "CIF"),
            ("text", "For a tote rover."),
            ("expires", "2026-09-25"),
        ],
        &[("hub-motor.pdf", "application/pdf", drawing)],
    );
    let posted = ShopService
        .handle_with_effects(&mut state, &ctx("omar", DAY), &request)
        .unwrap();
    // It closes at the end of the day named: a timer is set for then.
    let expires = cw_service_common::civil::parse("2026-09-25 23:59").unwrap();
    assert_eq!(
        posted.effects,
        [ServiceEffect::Schedule {
            delay_us: expires - DAY,
            token: "source:rfq-expire:rfq-1".into(),
            data: Value::Null
        }]
    );
    let (status, shown) = checked(posted.response);
    assert_eq!(status, 200);
    assert_eq!(text(&shown, "lead"), "Brushless hub motors, 250W");
    assert_eq!(text(&shown, "status"), "Open");
    assert_eq!(
        text(&shown, "rfq-category"),
        "Category: Industrial Machinery"
    );
    assert_eq!(
        text(&shown, "rfq-target"),
        "Target unit price: $40.00 per piece"
    );
    assert_eq!(text(&shown, "rfq-destination"), "Deliver to: Oakland, US");
    assert_eq!(text(&shown, "rfq-incoterm"), "Trade term: CIF");
    assert_eq!(
        text(&shown, "rfq-expires"),
        "Takes quotes until Sep 25, 2026"
    );
    assert_eq!(text(&shown, "rfq-slots"), "10 of 10 quote slots left");
    assert_eq!(text(&shown, "rfq-file-0"), "hub-motor.pdf (1 KB)");
    let s = shop(&state);
    let i = &s.inquiries["rfq-1"];
    assert_eq!(
        (i.category.as_str(), i.target_cents, i.expires, i.closed),
        ("machinery", 4000, expires, 0)
    );
    assert_eq!(i.attachments[0].size, drawing.len() as u64);
    // The file comes back byte for byte, to the buyer and to a store that may answer.
    let link = attr(&shown, "rfq-file-0", "href");
    assert_eq!(link, "/rfq/rfq-1/file/0");
    for actor in ["omar", "lin"] {
        let file = ShopService
            .handle(
                &mut state,
                &ctx(actor, DAY),
                &HttpRequest::get(format!("{HOST}{link}")),
            )
            .unwrap();
        assert_eq!(file.status, 200);
        assert_eq!(file.body, drawing);
        assert_eq!(file.header("content-type"), Some("application/pdf"));
    }
    assert_eq!(get(&mut state, "eve", DAY, &link).0, 404);
    // The same through JSON: the file in base64, the date as written.
    let (status, i) = call(
        &mut state,
        "omar",
        DAY,
        "/api/inquiries",
        json!({"title": "Wheel encoders", "qty": 50, "expires": "2026-10-01",
               "attachments": [{"name": "spec.txt", "mime": "text/plain", "data": "MTAyNCBQUFI="}]}),
    );
    assert_eq!(status, 200);
    assert_eq!(i["status"], "Open");
    assert_eq!(i["attachments"][0]["size"], 8);
    let (_, spec) = get(&mut state, "omar", DAY, "/rfq/rfq-2/file/0");
    assert_eq!(spec, "1024 PPR");
    let read = api(&mut state, "omar", DAY, "/api/inquiries/rfq-2");
    assert_eq!(read["state"], "Open");
    assert_eq!(read["slots_left"], 10);
    // What is refused, and why.
    for (body, why) in [
        (json!({"qty": 5}), "say what you are looking for"),
        (json!({"title": "Motors"}), "a quantity is required"),
        (
            json!({"title": "Motors", "qty": 5, "category": "starships"}),
            "choose one of the site's categories",
        ),
        (
            json!({"title": "Motors", "qty": 5, "incoterm": "DAP"}),
            "the trade term is one of EXW, FOB, CIF and DDP",
        ),
        (
            json!({"title": "Motors", "qty": 5, "expires": "next week"}),
            "\"next week\" is not a date: write it as 2026-10-17",
        ),
    ] {
        let (status, answer) = call(&mut state, "omar", DAY, "/api/inquiries", body);
        assert_eq!((status, answer["error"].as_str()), (400, Some(why)));
    }
    let (status, answer) = call(
        &mut state,
        "omar",
        5 * DAY,
        "/api/inquiries",
        json!({"title": "Motors", "qty": 5, "expires": "2026-09-20"}),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (400, Some("the request must stay open past today"))
    );
    let big = vec![b'x'; 64 * 1024 + 1];
    let too_big = multipart(
        "/api/inquiries",
        &[("title", "Motors"), ("qty", "5")],
        &[("big.bin", "application/octet-stream", &big)],
    );
    let refused = ShopService
        .handle(&mut state, &ctx("omar", DAY), &too_big)
        .unwrap();
    assert_eq!(refused.status, 400);
    assert_eq!(shop(&state).inquiries.len(), 2);
}

#[test]
fn a_store_quotes_with_full_terms_and_revising_costs_nothing() {
    let mut state = load();
    let rfq = hub_motors(&mut state, DAY);
    let (_, list) = get(&mut state, "lin", 2 * DAY, "/seller/requests");
    assert_eq!(text(&list, "inq-rfq-1-s"), "Open");
    assert_eq!(text(&list, "inq-rfq-1-slots"), "0 of 10 quotes");
    assert_eq!(
        text(&list, "quota"),
        "Quotes on requests for quotation this month: 0 of 60 used"
    );
    let (_, page) = get(&mut state, "lin", 2 * DAY, &format!("/rfq/{rfq}"));
    assert_eq!(attr(&page, "quote", "action"), "/api/inquiries/rfq-1/quote");
    assert_eq!(text(&page, "quote-go"), "Send quote");
    // The request's own trade term and thirty days of validity are offered.
    assert_eq!(attr(&page, "quote-valid", "value"), "2026-10-19");
    assert!(fields(&page, "quote").contains(&("incoterm".to_owned(), "FOB".to_owned())));
    let (status, quoted) = press(
        &mut state,
        "lin",
        2 * DAY,
        &page,
        "quote",
        &[
            ("price", "38.50"),
            ("moq", "100"),
            ("lead_days", "20"),
            ("incoterm", "CIF"),
            ("shipping", "300"),
            ("deposit_percent", "30"),
            ("valid_until", "2026-10-05"),
            ("sample", "45.00"),
            ("text", "IP55, hall sensors."),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&quoted, "status"), "Quoted");
    assert_eq!(text(&quoted, "q-corvane-price"), "$38.50 per piece");
    assert_eq!(text(&quoted, "q-corvane-total"), "$8000.00");
    assert_eq!(text(&quoted, "q-corvane-moq"), "100 pieces");
    assert_eq!(text(&quoted, "q-corvane-lead"), "20 days");
    assert_eq!(text(&quoted, "q-corvane-term"), "CIF");
    assert_eq!(text(&quoted, "q-corvane-shipping"), "$300.00");
    assert_eq!(text(&quoted, "q-corvane-pay"), "30% first, 70% balance");
    assert_eq!(text(&quoted, "q-corvane-sample"), "$45.00");
    assert_eq!(text(&quoted, "q-corvane-valid"), "Until Oct 5, 2026");
    assert_eq!(
        text(&quoted, "q-corvane-note"),
        "IP55, hall sensors. · Sep 19, 2026"
    );
    assert_eq!(
        text(&quoted, "quota"),
        "Quotes on requests for quotation this month: 1 of 60 used"
    );
    // A store does not order, and does not see which quote is lowest.
    assert!(!has(&quoted, "take-corvane") && !has(&quoted, "q-corvane-best"));
    let s = shop(&state);
    let q = &s.inquiries[&rfq].quotes["corvane"];
    assert_eq!(
        (
            q.price_cents,
            q.moq,
            q.lead_days,
            q.shipping_cents,
            q.deposit_percent,
            q.sample_cents
        ),
        (3850, 100, 20, 30000, 30, 4500)
    );
    assert_eq!(
        q.valid_until,
        cw_service_common::civil::parse("2026-10-05 23:59").unwrap()
    );
    assert_eq!(s.suppliers["corvane"].membership.quotes["2026-09"], 1);
    // The quote is in the messenger too.
    let (_, chat) = get(
        &mut state,
        "omar",
        2 * DAY,
        "/message/messenger.htm?supplier=corvane",
    );
    assert!(chat.contains("Quote for rfq-1: $38.50 per piece. IP55, hall sensors."));
    // Revising: the form holds the quote, the new one replaces it, the quota is untouched.
    let (_, again) = get(&mut state, "lin", 3 * DAY, &format!("/rfq/{rfq}"));
    assert_eq!(text(&again, "quote-go"), "Revise quote");
    assert_eq!(attr(&again, "quote-price", "value"), "38.50");
    assert_eq!(attr(&again, "quote-moq", "value"), "100");
    assert_eq!(attr(&again, "quote-valid", "value"), "2026-10-05");
    let (status, revised) = press(
        &mut state,
        "lin",
        3 * DAY,
        &again,
        "quote",
        &[("price", "37")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&revised, "q-corvane-price"), "$37.00 per piece");
    assert_eq!(text(&revised, "q-corvane-lead"), "20 days");
    let s = shop(&state);
    assert_eq!(s.suppliers["corvane"].membership.quotes["2026-09"], 1);
    assert_eq!(s.inquiries[&rfq].quotes.len(), 1);
    // Through JSON, and what a store reads back: its own quote, never another's.
    let (status, _) = call(
        &mut state,
        "bea",
        3 * DAY,
        "/api/inquiries/rfq-1/quote",
        json!({"price": "39.00", "lead_days": 12, "valid_until": "2026-09-22"}),
    );
    assert_eq!(status, 200);
    let read = api(&mut state, "lin", 3 * DAY, "/api/inquiries/rfq-1");
    assert_eq!(read["quotes"], 2);
    assert_eq!(read["slots_left"], 8);
    assert_eq!(read["comparison"].as_array().unwrap().len(), 1);
    assert_eq!(read["comparison"][0]["supplier"], "corvane");
    assert_eq!(read["comparison"][0]["lowest"], false);
    assert!(read["inquiry"]["quotes"].get("brightquay").is_none());
    let (_, theirs) = get(&mut state, "lin", 3 * DAY, &format!("/rfq/{rfq}"));
    assert!(has(&theirs, "quote-corvane") && !has(&theirs, "quote-brightquay"));
    // Refusals.
    for (actor, body, why) in [
        ("omar", json!({"price": "1"}), "only a supplier can quote"),
        ("lin", json!({"price": ""}), "\"\" is not a price"),
        ("lin", json!({"price": "0"}), "a unit price is required"),
        (
            "lin",
            json!({"price": "30", "deposit_percent": 140}),
            "the initial payment is a share of 100",
        ),
        (
            "lin",
            json!({"price": "30", "incoterm": "DAP"}),
            "the trade term is one of EXW, FOB, CIF and DDP",
        ),
        (
            "lin",
            json!({"price": "30", "valid_until": "2026-09-18"}),
            "the quote must be valid past today",
        ),
    ] {
        let (status, answer) = call(
            &mut state,
            actor,
            3 * DAY,
            "/api/inquiries/rfq-1/quote",
            body,
        );
        assert_eq!((status, answer["error"].as_str()), (400, Some(why)));
    }
}

#[test]
fn a_request_takes_ten_quotes_and_no_more() {
    let mut state = load();
    // Eleven stores, each with someone to answer for it.
    let stores: Vec<String> = shop(&state).suppliers.keys().take(11).cloned().collect();
    let members: serde_json::Map<String, Value> = stores
        .iter()
        .map(|id| (id.clone(), json!({"members": [format!("rep-{id}")]})))
        .collect();
    cw_internet::merge(&mut state, &json!({"suppliers": members}));
    let rfq = hub_motors(&mut state, DAY);
    for (n, id) in stores.iter().take(10).enumerate() {
        let (status, answer) = call(
            &mut state,
            &format!("rep-{id}"),
            2 * DAY,
            &format!("/api/inquiries/{rfq}/quote"),
            json!({"price": format!("{}", 40 + n)}),
        );
        assert_eq!(status, 200, "{id}: {answer}");
    }
    let last = format!("rep-{}", stores[10]);
    let (status, answer) = call(
        &mut state,
        &last,
        2 * DAY,
        &format!("/api/inquiries/{rfq}/quote"),
        json!({"price": "30"}),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (400, Some("this request already has 10 quotes"))
    );
    // The eleventh store is told so on the page, and the request leaves its list.
    let (_, page) = get(&mut state, &last, 2 * DAY, &format!("/rfq/{rfq}"));
    assert_eq!(
        text(&page, "quote-closed"),
        "No quote can be sent: this request already has 10 quotes."
    );
    assert!(!has(&page, "quote"));
    let (_, list) = get(&mut state, &last, 2 * DAY, "/seller/requests");
    assert!(!has(&list, &format!("inq-{rfq}")));
    assert_eq!(
        shop(&state).suppliers[&stores[10]].membership.quotes.len(),
        0
    );
    // One of the ten may still revise its own.
    let first = format!("rep-{}", stores[0]);
    let (_, list) = get(&mut state, &first, 2 * DAY, "/seller/requests");
    assert_eq!(text(&list, &format!("inq-{rfq}-slots")), "10 of 10 quotes");
    let (status, _) = call(
        &mut state,
        &first,
        2 * DAY,
        &format!("/api/inquiries/{rfq}/quote"),
        json!({"price": "39.50"}),
    );
    assert_eq!(status, 200);
    let (_, mine) = get(&mut state, "omar", 2 * DAY, &format!("/rfq/{rfq}"));
    assert_eq!(text(&mine, "status"), "Quoted");
    assert_eq!(text(&mine, "rfq-slots"), "0 of 10 quote slots left");
    let read = api(
        &mut state,
        "omar",
        2 * DAY,
        &format!("/api/inquiries/{rfq}"),
    );
    assert_eq!(read["slots_left"], 0);
    assert_eq!(read["comparison"].as_array().unwrap().len(), 10);
}

#[test]
fn a_stores_quota_of_quotes_is_by_its_membership_and_by_the_month() {
    let mut state = load();
    for (actor, limit) in [("olive", 5), ("nora", 20), ("gus", 40), ("lin", 60)] {
        let quota = api(&mut state, actor, DAY, "/api/seller/quota");
        assert_eq!(quota["limit"], limit, "{actor}");
        assert_eq!(quota["month"], "2026-09");
        assert_eq!(quota["left"], limit);
    }
    assert_eq!(get(&mut state, "omar", DAY, "/api/seller/quota").0, 404);
    // Six requests; a store with no membership quotes on five of them in a month.
    let requests: Vec<String> = (0..6).map(|_| hub_motors(&mut state, DAY)).collect();
    for rfq in &requests[..5] {
        let (status, _) = call(
            &mut state,
            "olive",
            2 * DAY,
            &format!("/api/inquiries/{rfq}/quote"),
            json!({"price": "41"}),
        );
        assert_eq!(status, 200);
    }
    let sixth = format!("/api/inquiries/{}/quote", requests[5]);
    let (status, answer) = call(&mut state, "olive", 2 * DAY, &sixth, json!({"price": "41"}));
    assert_eq!(
        (status, answer["error"].as_str()),
        (
            400,
            Some("your store has used its 5 quotes on requests for quotation this month")
        )
    );
    let (_, page) = get(
        &mut state,
        "olive",
        2 * DAY,
        &format!("/rfq/{}", requests[5]),
    );
    assert_eq!(
        text(&page, "quota"),
        "Quotes on requests for quotation this month: 5 of 5 used"
    );
    assert!(has(&page, "quote-closed") && !has(&page, "quote"));
    // Revising one it sent spends nothing, and neither does an inquiry sent to it alone.
    let (status, _) = call(
        &mut state,
        "olive",
        2 * DAY,
        &format!("/api/inquiries/{}/quote", requests[0]),
        json!({"price": "40"}),
    );
    assert_eq!(status, 200);
    let (status, direct) = call(
        &mut state,
        "omar",
        2 * DAY,
        "/api/inquiries",
        json!({"product": "steel-planter", "qty": 10, "text": "Powder coated?"}),
    );
    assert_eq!(status, 200, "{direct}");
    assert_eq!(direct["status"], "New");
    let (status, _) = call(
        &mut state,
        "olive",
        2 * DAY,
        &format!("/api/inquiries/{}/quote", direct["id"].as_str().unwrap()),
        json!({"price": "18"}),
    );
    assert_eq!(status, 200);
    assert_eq!(
        api(&mut state, "olive", 2 * DAY, "/api/seller/quota")["used"],
        5
    );
    // October is a new month: nothing rolls over, the count starts again.
    let october = 16 * DAY;
    let quota = api(&mut state, "olive", october, "/api/seller/quota");
    assert_eq!(
        (quota["month"].as_str(), quota["left"].as_u64()),
        (Some("2026-10"), Some(5))
    );
    let (status, _) = call(&mut state, "olive", october, &sixth, json!({"price": "41"}));
    assert_eq!(status, 200);
    let s = shop(&state);
    let counted = &s.suppliers["oakhollow"].membership.quotes;
    assert_eq!((counted["2026-09"], counted["2026-10"]), (5, 1));
}

#[test]
fn a_request_expires_by_its_timer_and_its_buyer_can_close_it() {
    let mut state = load();
    let (_, i) = call(
        &mut state,
        "omar",
        DAY,
        "/api/inquiries",
        json!({"title": "Wheel encoders", "qty": 50, "expires": "2026-09-25"}),
    );
    let expires = i["expires"].as_u64().unwrap();
    assert_eq!(
        expires,
        cw_service_common::civil::parse("2026-09-25 23:59").unwrap()
    );
    let (status, _) = call(
        &mut state,
        "lin",
        2 * DAY,
        "/api/inquiries/rfq-1/quote",
        json!({"price": "12.00", "valid_until": "2026-10-30"}),
    );
    assert_eq!(status, 200);
    // A timer that fires early changes nothing.
    timer(&mut state, expires - MINUTE, "source:rfq-expire:rfq-1");
    assert_eq!(shop(&state).inquiries["rfq-1"].closed, 0);
    timer(&mut state, expires, "source:rfq-expire:rfq-1");
    let s = shop(&state);
    assert_eq!(
        (
            s.inquiries["rfq-1"].status.as_str(),
            s.inquiries["rfq-1"].closed
        ),
        ("Closed", expires)
    );
    let after = expires + DAY;
    let (_, page) = get(&mut state, "omar", after, "/rfq/rfq-1");
    assert_eq!(text(&page, "status"), "Closed");
    assert_eq!(text(&page, "rfq-expires"), "Closed Sep 25, 2026");
    assert_eq!(text(&page, "rfq-slots"), "0 of 10 quote slots left");
    assert!(!has(&page, "close"));
    // No store can quote on it any more: not a new one, and not the one that had.
    for actor in ["bea", "lin"] {
        let (status, answer) = call(
            &mut state,
            actor,
            after,
            "/api/inquiries/rfq-1/quote",
            json!({"price": "11.00"}),
        );
        assert_eq!(
            (status, answer["error"].as_str()),
            (400, Some("this request is closed"))
        );
    }
    let (_, closed) = get(&mut state, "bea", after, "/rfq/rfq-1");
    assert_eq!(
        text(&closed, "quote-closed"),
        "No quote can be sent: this request is closed."
    );
    let (_, list) = get(&mut state, "bea", after, "/seller/requests");
    assert!(!has(&list, "inq-rfq-1"));
    // The quote it has still stands, and the buyer can take it.
    assert_eq!(
        attr(&page, "take-corvane", "action"),
        "/api/inquiries/rfq-1/order"
    );
    let (status, _) = press(&mut state, "omar", after, &page, "take-corvane", &[]);
    assert_eq!(status, 200);
    assert_eq!(shop(&state).inquiries["rfq-1"].status, "Ordered");
    // The buyer closes a request before its date; nobody else can.
    let rfq = hub_motors(&mut state, DAY);
    let (_, open) = get(&mut state, "omar", 2 * DAY, &format!("/rfq/{rfq}"));
    assert_eq!(text(&open, "close-go"), "Close this request to new quotes");
    assert_eq!(
        call(
            &mut state,
            "eve",
            2 * DAY,
            &format!("/api/inquiries/{rfq}/close"),
            json!({})
        )
        .0,
        400
    );
    let (status, closed) = press(&mut state, "omar", 2 * DAY, &open, "close", &[]);
    assert_eq!(status, 200);
    assert_eq!(text(&closed, "status"), "Closed");
    assert_eq!(text(&closed, "rfq-expires"), "Closed Sep 19, 2026");
    let (status, answer) = call(
        &mut state,
        "omar",
        2 * DAY,
        &format!("/api/inquiries/{rfq}/close"),
        json!({}),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (400, Some("this request is already closed"))
    );
    // A request no timer was set for (a world wrote it) still closes on its date.
    cw_internet::merge(
        &mut state,
        &json!({"inquiries": {"rfq-9": {"id": "rfq-9", "buyer": "omar", "title": "Castors",
            "qty": 400, "unit": "piece", "status": "Open", "tick": DAY, "expires": 3 * DAY}}}),
    );
    let (_, lapsed) = get(&mut state, "omar", 4 * DAY, "/rfq/rfq-9");
    assert_eq!(text(&lapsed, "status"), "Closed");
    assert_eq!(
        call(
            &mut state,
            "lin",
            4 * DAY,
            "/api/inquiries/rfq-9/quote",
            json!({"price": "2"})
        )
        .0,
        400
    );
}

/// The order the quotes' rows stand in on a page.
fn row_order(body: &str) -> Vec<&'static str> {
    let mut found: Vec<(usize, &'static str)> = ["corvane", "brightquay", "quillmark"]
        .into_iter()
        .filter_map(|id| Some((body.find(&format!("id=\"quote-{id}\""))?, id)))
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(_, id)| id).collect()
}

#[test]
fn the_buyer_compares_the_quotes_and_orders_on_one() {
    let mut state = load();
    let rfq = hub_motors(&mut state, DAY);
    let quote = format!("/api/inquiries/{rfq}/quote");
    for (actor, body) in [
        (
            "lin",
            json!({"price": "38.50", "moq": 100, "lead_days": 20, "incoterm": "CIF",
                   "shipping": "300", "deposit_percent": 30, "sample": "45",
                   "valid_until": "2026-10-10", "text": "IP55."}),
        ),
        (
            "bea",
            json!({"price": "39.00", "lead_days": 12, "valid_until": "2026-09-22"}),
        ),
        (
            "quinn",
            json!({"price": "41.00", "lead_days": 30, "valid_until": "2026-10-10"}),
        ),
    ] {
        assert_eq!(call(&mut state, actor, 2 * DAY, &quote, body).0, 200);
    }
    let path = format!("/rfq/{rfq}");
    let (_, page) = get(&mut state, "omar", 3 * DAY, &path);
    assert_eq!(text(&page, "status"), "Quoted");
    assert_eq!(text(&page, "rfq-slots"), "7 of 10 quote slots left");
    // By price first; the lowest total is another quote, because of the shipping.
    assert_eq!(row_order(&page), ["corvane", "brightquay", "quillmark"]);
    assert_eq!(text(&page, "q-corvane-total"), "$8000.00");
    assert_eq!(text(&page, "q-brightquay-total"), "$7800.00");
    assert_eq!(text(&page, "q-quillmark-total"), "$8200.00");
    assert_eq!(text(&page, "q-brightquay-best"), "Lowest total");
    assert!(!has(&page, "q-corvane-best") && !has(&page, "q-quillmark-best"));
    assert_eq!(text(&page, "q-corvane-rating"), "4.7/5 (50 reviews)");
    assert_eq!(text(&page, "q-corvane-years"), "10 yrs");
    assert_eq!(text(&page, "q-corvane-verified"), "Verified");
    assert_eq!(text(&page, "q-brightquay-moq"), "No minimum");
    assert_eq!(text(&page, "q-brightquay-pay"), "Paid in full");
    assert_eq!(text(&page, "q-brightquay-sample"), "No sample");
    assert_eq!(
        attr(&page, "q-quillmark-name", "href"),
        "/supplier/quillmark"
    );
    // One parameter sorts: by lead time, by the supplier's rating.
    assert_eq!(
        attr(&page, "sort-lead", "href"),
        format!("{path}?sort=lead")
    );
    let (_, by_lead) = get(&mut state, "omar", 3 * DAY, &format!("{path}?sort=lead"));
    assert_eq!(row_order(&by_lead), ["brightquay", "corvane", "quillmark"]);
    assert_eq!(attr(&by_lead, "sort-lead", "aria-current"), "page");
    let (_, by_rating) = get(&mut state, "omar", 3 * DAY, &format!("{path}?sort=rating"));
    assert_eq!(
        row_order(&by_rating),
        ["quillmark", "corvane", "brightquay"]
    );
    let (_, by_price) = get(&mut state, "omar", 3 * DAY, &format!("{path}?sort=price"));
    assert_eq!(row_order(&by_price), ["corvane", "brightquay", "quillmark"]);
    for (sort, first) in [
        ("price", "corvane"),
        ("lead", "brightquay"),
        ("rating", "quillmark"),
    ] {
        let read = api(
            &mut state,
            "omar",
            3 * DAY,
            &format!("/api/inquiries/{rfq}?sort={sort}"),
        );
        assert_eq!(read["comparison"][0]["supplier"], first, "{sort}");
        let lowest: Vec<&str> = read["comparison"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["lowest"] == true)
            .map(|r| r["supplier"].as_str().unwrap())
            .collect();
        assert_eq!(lowest, ["brightquay"]);
    }
    // Each row offers an order, and a sample where the quote prices one.
    assert_eq!(
        text(&page, "take-quillmark-go"),
        "Order from Quillmark Electronics Co., Ltd."
    );
    assert!(has(&page, "sample-corvane") && !has(&page, "sample-brightquay"));
    // And a way to write to the store that quoted, whether or not the buyer has written to it before.
    assert_eq!(
        text(&page, "chat-quillmark"),
        "Chat with Quillmark Electronics Co., Ltd."
    );
    assert_eq!(
        attr(&page, "chat-quillmark", "href"),
        "/message/messenger.htm?supplier=quillmark"
    );
    // A quote that lapsed cannot be taken, and no longer counts as the lowest.
    let late = 8 * DAY;
    let (_, lapsed) = get(&mut state, "omar", late, &path);
    assert_eq!(text(&lapsed, "q-brightquay-valid"), "Expired Sep 22, 2026");
    assert_eq!(
        text(&lapsed, "q-brightquay-no"),
        "Cannot be ordered: this quote expired on Sep 22, 2026"
    );
    assert!(!has(&lapsed, "take-brightquay"));
    assert_eq!(text(&lapsed, "q-corvane-best"), "Lowest total");
    let (status, answer) = call(
        &mut state,
        "omar",
        late,
        &format!("/api/inquiries/{rfq}/order"),
        json!({"supplier": "brightquay"}),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (400, Some("this quote expired on Sep 22, 2026"))
    );
    // Nobody but the buyer orders on it, and less than the quote's minimum is refused.
    let order = format!("/api/inquiries/{rfq}/order");
    assert_eq!(
        call(
            &mut state,
            "eve",
            late,
            &order,
            json!({"supplier": "corvane"})
        )
        .0,
        400
    );
    let (status, answer) = call(
        &mut state,
        "omar",
        late,
        &order,
        json!({"supplier": "corvane", "qty": 50}),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (400, Some("the quote's minimum order is 100 pieces"))
    );
    // The order: on the quote's terms, unpaid, waiting for its first payment.
    let (status, placed) = press(&mut state, "omar", late, &lapsed, "take-corvane", &[]);
    assert_eq!(status, 200);
    assert_eq!(text(&placed, "status"), "Unpaid");
    let s = shop(&state);
    let o = s.orders.values().next().unwrap();
    assert_eq!(
        (
            o.status.as_str(),
            o.supplier.as_str(),
            o.inquiry.as_str(),
            o.kind.as_str()
        ),
        ("Unpaid", "corvane", rfq.as_str(), "")
    );
    assert_eq!(
        (o.items[0].qty, o.items[0].price_cents, o.total_cents),
        (200, 3850, 770_000)
    );
    let t = &o.trade;
    assert_eq!(
        (
            t.incoterm.as_str(),
            t.ship_days,
            t.shipping_cents,
            t.deposit_percent
        ),
        ("CIF", 20, 30000, 30)
    );
    assert_eq!(
        (
            t.destination.as_str(),
            t.requirements.as_str(),
            t.ship_method.as_str()
        ),
        (
            "Oakland, US",
            "For a tote rover. IP54 or better.",
            "Express"
        )
    );
    assert_eq!(o.grand_cents(), 800_000);
    assert_eq!(s.installment(o), Some(("initial", 240_000)));
    assert_eq!(s.inquiries[&rfq].status, "Ordered");
    let (_, ordered) = get(&mut state, "omar", late, &path);
    assert_eq!(text(&ordered, "status"), "Ordered");
    assert!(!has(&ordered, "take-corvane") && !has(&ordered, "close"));
    assert_eq!(
        call(
            &mut state,
            "omar",
            late,
            &order,
            json!({"supplier": "quillmark"})
        )
        .0,
        400,
        "a request is ordered once"
    );
}

#[test]
fn a_sample_is_ordered_from_a_quote_or_from_a_listing() {
    let mut state = load();
    let rfq = hub_motors(&mut state, DAY);
    call(
        &mut state,
        "lin",
        2 * DAY,
        &format!("/api/inquiries/{rfq}/quote"),
        json!({"price": "38.50", "moq": 100, "deposit_percent": 30, "sample": "45"}),
    );
    let (_, page) = get(&mut state, "omar", 3 * DAY, &format!("/rfq/{rfq}"));
    assert_eq!(
        text(&page, "sample-corvane-go"),
        "Order a sample from Corvane Motion Technology Co., Ltd."
    );
    let (status, placed) = press(&mut state, "omar", 3 * DAY, &page, "sample-corvane", &[]);
    assert_eq!(status, 200);
    assert_eq!(text(&placed, "status"), "Unpaid");
    let s = shop(&state);
    let sample = s.orders.values().next().unwrap().clone();
    assert_eq!(
        (
            sample.kind.as_str(),
            sample.items[0].qty,
            sample.total_cents
        ),
        ("sample", 1, 4500)
    );
    assert_eq!(sample.kind_label(), Some("Sample order"));
    // Paid in full, whatever the quote's split; the request can still be ordered.
    assert!(!sample.in_two_parts());
    assert_eq!(s.installment(&sample), Some(("full", 4500)));
    assert_eq!(s.inquiries[&rfq].status, "Quoted");
    let (_, list) = get(&mut state, "omar", 3 * DAY, "/order/list.htm");
    assert!(text(&list, &format!("o-{}", sample.id)).contains("Sample order"));
    // A quote without a sample price offers none.
    call(
        &mut state,
        "bea",
        2 * DAY,
        &format!("/api/inquiries/{rfq}/quote"),
        json!({"price": "39"}),
    );
    let (status, answer) = call(
        &mut state,
        "omar",
        3 * DAY,
        &format!("/api/inquiries/{rfq}/order"),
        json!({"supplier": "brightquay", "kind": "sample"}),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (400, Some("this quote offers no sample"))
    );
    // A listing offers a sample only when its store set one: here at most three.
    let (_, plain) = get(
        &mut state,
        "omar",
        3 * DAY,
        "/product-detail/linear-actuator.html",
    );
    assert!(!has(&plain, "sample"));
    let (status, answer) = call(
        &mut state,
        "omar",
        3 * DAY,
        "/api/orders",
        json!({"product": "linear-actuator", "qty": 1, "kind": "sample"}),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (400, Some("this listing offers no sample"))
    );
    cw_internet::merge(
        &mut state,
        &json!({"products": {"linear-actuator": {"sample_cents": 3200, "sample_max": 3}}}),
    );
    let (_, listing) = get(
        &mut state,
        "omar",
        3 * DAY,
        "/product-detail/linear-actuator.html",
    );
    assert_eq!(
        text(&listing, "sample-price"),
        "Sample: $32.00 per piece, at most 3 an order. A sample is paid in full and is not refunded."
    );
    assert_eq!(attr(&listing, "sample-qty", "value"), "1");
    // The minimum order of five does not hold for a sample.
    let (status, placed) = press(
        &mut state,
        "omar",
        3 * DAY,
        &listing,
        "sample",
        &[("qty", "2")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&placed, "status"), "Unpaid");
    let s = shop(&state);
    let o = s.orders.values().last().unwrap().clone();
    assert_eq!(
        (
            o.kind.as_str(),
            o.items[0].qty,
            o.items[0].price_cents,
            o.total_cents
        ),
        ("sample", 2, 3200, 6400)
    );
    assert_eq!(o.events[0].what, "Sample order placed");
    // Nothing named another place: it ships to the buyer's own address.
    assert_eq!(o.trade.destination, "94607, US");
    assert_eq!(s.products["linear-actuator"].stock, 2098);
    let (status, answer) = call(
        &mut state,
        "omar",
        3 * DAY,
        "/api/orders",
        json!({"product": "linear-actuator", "qty": 4, "kind": "sample"}),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (400, Some("a buyer may order at most 3 pieces as a sample"))
    );
    // Once the sample is completed its page offers the full quantity: the minimum order
    // of the listing, or the quantity of the request it was quoted on.
    cw_internet::merge(
        &mut state,
        &json!({"orders": {&o.id: {"status": "Completed"}, &sample.id: {"status": "Completed"}}}),
    );
    let (_, again) = get(
        &mut state,
        "omar",
        9 * DAY,
        &format!("/order/{}/again", o.id),
    );
    assert_eq!(text(&again, "full-order-go"), "Order the full quantity");
    assert!(!has(&again, "reorder"));
    let (status, _) = press(&mut state, "omar", 9 * DAY, &again, "full-order", &[]);
    assert_eq!(status, 200);
    let s = shop(&state);
    let full = s.orders.values().last().unwrap();
    assert_eq!(
        (
            full.kind.as_str(),
            full.items[0].qty,
            full.items[0].price_cents
        ),
        ("", 5, 2580)
    );
    let (_, again) = get(
        &mut state,
        "omar",
        9 * DAY,
        &format!("/order/{}/again", sample.id),
    );
    let (status, _) = press(&mut state, "omar", 9 * DAY, &again, "full-order", &[]);
    assert_eq!(status, 200);
    let s = shop(&state);
    let full = s.orders.values().last().unwrap();
    assert_eq!(
        (
            full.inquiry.as_str(),
            full.items[0].qty,
            full.items[0].price_cents
        ),
        (rfq.as_str(), 200, 3850)
    );
    assert_eq!(s.inquiries[&rfq].status, "Ordered");
    // A sample itself is not bought again.
    let (status, answer) = call(
        &mut state,
        "omar",
        9 * DAY,
        &format!("/api/orders/{}/reorder", sample.id),
        json!({}),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (
            400,
            Some("a sample is ordered once: order the full quantity instead")
        )
    );
}

#[test]
fn a_variant_is_chosen_priced_and_taken_from_its_own_stock() {
    let mut state = load();
    cw_internet::merge(
        &mut state,
        &json!({"products": {"servo-motor-400w": {"skus": [
            {"id": "plain", "name": "Without brake", "extra_cents": 0, "stock": 30},
            {"id": "brake", "name": "With brake", "extra_cents": 1500, "stock": 4}
        ]}}}),
    );
    let (_, page) = get(
        &mut state,
        "omar",
        DAY,
        "/product-detail/servo-motor-400w.html",
    );
    assert_eq!(
        text(&page, "sku-plain"),
        "Without brake · $123.00 · 30 in stock"
    );
    assert_eq!(
        text(&page, "sku-brake"),
        "With brake · $138.00 · 4 in stock"
    );
    for id in ["order-sku", "cart-sku", "inq-sku"] {
        assert_eq!(attr(&page, id, "name"), "sku");
    }
    let order = |state: &mut Value, body: Value| call(state, "omar", DAY, "/api/orders", body);
    for (body, why) in [
        (
            json!({"product": "servo-motor-400w", "qty": 2}),
            "choose a variant",
        ),
        (
            json!({"product": "servo-motor-400w", "qty": 2, "sku": "gold"}),
            "unknown variant",
        ),
        (
            json!({"product": "servo-motor-400w", "qty": 5, "sku": "brake"}),
            "only 4 of With brake in stock",
        ),
        (
            json!({"product": "linear-actuator", "qty": 5, "sku": "brake"}),
            "this listing has no variants",
        ),
    ] {
        let (status, answer) = order(&mut state, body);
        assert_eq!((status, answer["error"].as_str()), (400, Some(why)));
    }
    // The form as the page offers it: the variant chosen, the price with its extra.
    let (status, placed) = press(
        &mut state,
        "omar",
        DAY,
        &page,
        "order",
        &[("sku", "brake"), ("qty", "3")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&placed, "it-0-q"), "3 × $138.00");
    assert_eq!(
        text(&placed, "it-0-n"),
        "400W AC Servo Motor with Driver, 60mm Frame (With brake)"
    );
    let s = shop(&state);
    let o = s.orders.values().next().unwrap();
    assert_eq!(
        (o.items[0].sku.as_str(), o.items[0].price_cents),
        ("brake", 13800)
    );
    let p = &s.products["servo-motor-400w"];
    assert_eq!((p.stock, p.skus[0].stock, p.skus[1].stock), (637, 30, 1));
    // Ten or more reach the next tier; the variant's extra is added to it.
    let (_, tier) = order(
        &mut state,
        json!({"product": "servo-motor-400w", "qty": 10, "sku": "plain"}),
    );
    assert_eq!(tier["items"][0]["price_cents"], 11500);
    // The cart keeps a line a variant, and orders each.
    let (status, cart) = press(&mut state, "omar", DAY, &page, "cart", &[("sku", "brake")]);
    assert_eq!(status, 200);
    assert_eq!(
        text(&cart, "line-servo-motor-400w-brake-n"),
        "400W AC Servo Motor with Driver, 60mm Frame (With brake)"
    );
    assert_eq!(text(&cart, "line-servo-motor-400w-brake-q"), "1 × $138.00");
    call(
        &mut state,
        "omar",
        DAY,
        "/api/cart",
        json!({"product": "servo-motor-400w", "sku": "plain", "qty": 2}),
    );
    let (status, answer) = call(
        &mut state,
        "omar",
        DAY,
        "/api/cart",
        json!({"product": "servo-motor-400w", "sku": "brake", "qty": 2}),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (400, Some("only 1 of With brake in stock"))
    );
    let (_, cart) = get(&mut state, "omar", DAY, "/cart");
    assert_eq!(text(&cart, "lead"), "Cart: 2 products");
    assert_eq!(text(&cart, "total"), "Total: $384.00");
    assert_eq!(
        text(&cart, "rm-servo-motor-400w-plain-go"),
        "Remove 400W AC Servo Motor with Driver, 60mm Frame (Without brake)"
    );
    let (status, _) = press(
        &mut state,
        "omar",
        DAY,
        &cart,
        "rm-servo-motor-400w-plain",
        &[],
    );
    assert_eq!(status, 200);
    let (status, orders) = post(&mut state, "omar", DAY, "/api/checkout", &[]);
    assert_eq!(status, 200);
    assert_eq!(text(&orders, "st-unpaid"), "Unpaid (3)");
    let s = shop(&state);
    assert_eq!(s.products["servo-motor-400w"].skus[1].stock, 0);
    assert!(s.carts.is_empty());
    let (_, sold_out) = get(
        &mut state,
        "omar",
        DAY,
        "/product-detail/servo-motor-400w.html",
    );
    assert_eq!(
        text(&sold_out, "sku-brake"),
        "With brake · $138.00 · Out of stock"
    );
    // An inquiry names the variant, and the order on its quote takes that variant's stock.
    let (status, asked) = press(
        &mut state,
        "omar",
        DAY,
        &sold_out,
        "inquiry",
        &[("sku", "plain"), ("qty", "6"), ("text", "Flange 60 mm?")],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&asked, "lead"),
        "400W AC Servo Motor with Driver, 60mm Frame (Without brake)"
    );
    let s = shop(&state);
    let i = s.inquiries.values().next().unwrap();
    assert_eq!((i.sku.as_str(), i.supplier.as_str()), ("plain", "corvane"));
    let id = i.id.clone();
    call(
        &mut state,
        "lin",
        2 * DAY,
        &format!("/api/inquiries/{id}/quote"),
        json!({"price": "118"}),
    );
    let (status, taken) = call(
        &mut state,
        "omar",
        3 * DAY,
        &format!("/api/inquiries/{id}/order"),
        json!({"supplier": "corvane"}),
    );
    assert_eq!(status, 200, "{taken}");
    assert_eq!(taken["items"][0]["sku"], "plain");
    assert_eq!(shop(&state).products["servo-motor-400w"].skus[0].stock, 14);
}

#[test]
fn a_store_drafts_an_order_from_a_request_it_answers() {
    let mut state = load();
    let rfq = hub_motors(&mut state, DAY);
    call(
        &mut state,
        "lin",
        2 * DAY,
        &format!("/api/inquiries/{rfq}/quote"),
        json!({"price": "38.50", "lead_days": 20, "incoterm": "CIF", "shipping": "300",
               "deposit_percent": 30}),
    );
    let (_, page) = get(&mut state, "lin", 3 * DAY, &format!("/rfq/{rfq}"));
    let link = attr(&page, "draft-order", "href");
    assert_eq!(link, "/seller/orders/new?inquiry=rfq-1");
    let (status, draft) = get(&mut state, "lin", 3 * DAY, &link);
    assert_eq!(status, 200);
    assert_eq!(attr(&draft, "draft", "action"), "/api/seller/orders");
    assert_eq!(
        text(&draft, "draft-for"),
        "For Omar Haddad · answering rfq-1: Brushless hub motors, 250W"
    );
    // Every term the route reads is on the form, filled from the request and the quote.
    let sent = fields(&draft, "draft");
    let value = |name: &str| {
        sent.iter()
            .find(|(k, _)| k == name)
            .unwrap_or_else(|| panic!("no field {name}"))
            .1
            .as_str()
    };
    for (name, filled) in [
        ("inquiry", "rfq-1"),
        ("buyer", "omar"),
        ("product", ""),
        ("title", "Brushless hub motors, 250W"),
        ("qty", "200"),
        ("price", "38.50"),
        ("incoterm", "CIF"),
        ("ship_method", "Express"),
        ("ship_days", "20"),
        ("shipping", "300.00"),
        ("deposit_percent", "30"),
        ("balance_due", "before-shipment"),
        ("balance_days", "7"),
        ("requirements", "For a tote rover. IP54 or better."),
        ("destination", "Oakland, US"),
    ] {
        assert_eq!(value(name), filled, "{name}");
    }
    let (status, order) = press(
        &mut state,
        "lin",
        3 * DAY,
        &draft,
        "draft",
        &[("ship_method", "Sea freight"), ("ship_days", "25")],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&order, "status"), "To be confirmed");
    let s = shop(&state);
    let o = s.orders.values().next().unwrap().clone();
    assert_eq!(
        (
            o.buyer.as_str(),
            o.supplier.as_str(),
            o.inquiry.as_str(),
            o.total_cents
        ),
        ("omar", "corvane", "rfq-1", 770_000)
    );
    assert_eq!(
        (
            o.trade.incoterm.as_str(),
            o.trade.ship_method.as_str(),
            o.trade.ship_days
        ),
        ("CIF", "Sea freight", 25)
    );
    assert_eq!(
        (o.trade.shipping_cents, o.trade.deposit_percent),
        (30000, 30)
    );
    // The buyer asks for a change; the store revises its draft on the same form.
    let (status, _) = call(
        &mut state,
        "omar",
        4 * DAY,
        &format!("/api/orders/{}/change", o.id),
        json!({"text": "Air freight, please."}),
    );
    assert_eq!(status, 200);
    let (status, revise) = get(
        &mut state,
        "lin",
        4 * DAY,
        &format!("/seller/orders/new?order={}", o.id),
    );
    assert_eq!(status, 200);
    assert_eq!(
        attr(&revise, "draft", "action"),
        format!("/api/seller/orders/{}", o.id)
    );
    assert_eq!(
        text(&revise, "draft-change"),
        "The buyer asked: Air freight, please."
    );
    assert_eq!(attr(&revise, "draft-qty", "value"), "200");
    assert_eq!(attr(&revise, "draft-price", "value"), "38.50");
    assert_eq!(attr(&revise, "draft-days", "value"), "25");
    let (status, _) = press(
        &mut state,
        "lin",
        4 * DAY,
        &revise,
        "draft",
        &[("ship_method", "Air freight"), ("price", "39")],
    );
    assert_eq!(status, 200);
    let s = shop(&state);
    let revised = &s.orders[&o.id];
    assert_eq!(
        (
            revised.trade.ship_method.as_str(),
            revised.total_cents,
            revised.trade.deposit_percent
        ),
        ("Air freight", 780_000, 30)
    );
    // With no request named, the store chooses among the buyers it has dealt with, and a
    // listing of its own.
    let (_, blank) = get(&mut state, "lin", 4 * DAY, "/seller/orders/new");
    assert_eq!(attr(&blank, "draft-buyer", "name"), "buyer");
    assert!(fields(&blank, "draft").contains(&("buyer".to_owned(), "omar".to_owned())));
    let (status, _) = press(
        &mut state,
        "lin",
        4 * DAY,
        &blank,
        "draft",
        &[
            ("product", "linear-actuator"),
            ("qty", "80"),
            ("price", "21.50"),
        ],
    );
    assert_eq!(status, 200);
    let s = shop(&state);
    let listed = s.orders.values().last().unwrap();
    assert_eq!(
        (
            listed.items[0].product.as_str(),
            listed.status.as_str(),
            listed.total_cents
        ),
        ("linear-actuator", "To be confirmed", 172_000)
    );
    let (_, list) = get(&mut state, "lin", 4 * DAY, "/seller/requests");
    assert_eq!(attr(&list, "order-new", "href"), "/seller/orders/new");
    // Only a store drafts, only for a request it may answer, and only its own draft.
    assert_eq!(
        get(&mut state, "omar", 4 * DAY, "/seller/orders/new").0,
        404
    );
    assert_eq!(
        get(
            &mut state,
            "lin",
            4 * DAY,
            "/seller/orders/new?inquiry=rfq-77"
        )
        .0,
        404
    );
    assert_eq!(
        get(
            &mut state,
            "bea",
            4 * DAY,
            &format!("/seller/orders/new?order={}", o.id)
        )
        .0,
        404
    );
}

#[test]
fn buy_again_repeats_a_completed_order_at_todays_price() {
    let mut state = load();
    let (status, first) = call(
        &mut state,
        "omar",
        DAY,
        "/api/orders",
        json!({"product": "linear-actuator", "qty": 60}),
    );
    assert_eq!(status, 200);
    assert_eq!(first["items"][0]["price_cents"], 2290);
    let id = first["id"].as_str().unwrap().to_owned();
    let reorder = format!("/api/orders/{id}/reorder");
    let (status, answer) = call(&mut state, "omar", 2 * DAY, &reorder, json!({}));
    assert_eq!(
        (status, answer["error"].as_str()),
        (400, Some("only a completed order can be bought again"))
    );
    assert_eq!(
        get(&mut state, "omar", 2 * DAY, &format!("/order/{id}/again")).0,
        404
    );
    // The order completes, on terms; the store then raises its price by two dollars.
    cw_internet::merge(
        &mut state,
        &json!({"orders": {&id: {"status": "Completed", "trade": {
            "incoterm": "FOB", "ship_method": "Sea freight", "ship_days": 12,
            "shipping_cents": 9000, "deposit_percent": 30, "balance_due": "before-shipment",
            "destination": "Oakland, US"}}}}),
    );
    let (status, _) = post(
        &mut state,
        "lin",
        30 * DAY,
        "/api/seller/products/linear-actuator",
        &[("price", "27.80"), ("moq", "5"), ("stock", "2040")],
    );
    assert_eq!(status, 200);
    let later = 40 * DAY;
    let (status, page) = get(&mut state, "omar", later, &format!("/order/{id}/again"));
    assert_eq!(status, 200);
    assert_eq!(text(&page, "again-0-then"), "60 × $22.90 then");
    assert_eq!(text(&page, "again-0-now"), "$24.90 today");
    assert_eq!(text(&page, "again-total"), "Total today: $1584.00");
    assert_eq!(text(&page, "reorder-go"), "Buy again");
    assert_eq!(attr(&page, "reorder", "action"), reorder);
    let (status, placed) = press(&mut state, "omar", later, &page, "reorder", &[]);
    assert_eq!(status, 200);
    assert_eq!(text(&placed, "status"), "Unpaid");
    let s = shop(&state);
    let again = s.orders.values().last().unwrap().clone();
    assert_eq!(
        (again.reorder_of.as_str(), again.status.as_str(), again.tick),
        (id.as_str(), "Unpaid", later)
    );
    assert_eq!(
        (
            again.items[0].qty,
            again.items[0].price_cents,
            again.total_cents
        ),
        (60, 2490, 149_400)
    );
    let t = &again.trade;
    assert_eq!(
        (
            t.incoterm.as_str(),
            t.ship_method.as_str(),
            t.ship_days,
            t.shipping_cents
        ),
        ("FOB", "Sea freight", 12, 9000)
    );
    assert_eq!(
        (t.deposit_percent, t.destination.as_str()),
        (30, "Oakland, US")
    );
    assert_eq!(
        t.confirmed, 0,
        "what happened under the old order is not copied"
    );
    assert_eq!(s.installment(&again), Some(("initial", 47_520)));
    assert_eq!(s.products["linear-actuator"].stock, 1980);
    assert_eq!(
        again.events[0].what,
        format!("Order placed again: it repeats order {id}")
    );
    let (_, repeat) = get(&mut state, "omar", later, &format!("/order/{id}/again"));
    assert!(
        has(&repeat, "reorder"),
        "an order can be bought again more than once"
    );
    // Nobody else buys it again.
    assert_eq!(call(&mut state, "eve", later, &reorder, json!({})).0, 400);
    assert_eq!(call(&mut state, "lin", later, &reorder, json!({})).0, 400);
    // Out of stock: refused with the reason, and the page says it in the button's place.
    cw_internet::merge(
        &mut state,
        &json!({"products": {"linear-actuator": {"stock": 10}}}),
    );
    let (status, answer) = call(&mut state, "omar", later, &reorder, json!({}));
    let why = "Linear Actuator 12V, 300mm Stroke, 1500N: only 10 in stock";
    assert_eq!((status, answer["error"].as_str()), (400, Some(why)));
    let (_, page) = get(&mut state, "omar", later, &format!("/order/{id}/again"));
    assert_eq!(
        text(&page, "reorder-no"),
        format!("This order cannot be bought again: {why}.")
    );
    assert_eq!(text(&page, "again-0-now"), "Not available today");
    assert!(!has(&page, "reorder"));
    // No longer on sale.
    post(
        &mut state,
        "lin",
        later,
        "/api/seller/products/linear-actuator/delist",
        &[],
    );
    let (status, answer) = call(&mut state, "omar", later, &reorder, json!({}));
    assert_eq!(
        (status, answer["error"].as_str()),
        (
            400,
            Some("Linear Actuator 12V, 300mm Stroke, 1500N is no longer on sale")
        )
    );
    assert_eq!(shop(&state).orders.len(), 2);
}

#[test]
fn dropshipping_has_a_store_an_import_list_pushes_and_customer_orders() {
    let mut state = load();
    let centre = "/buyer/dropshipping/products";
    let (_, page) = get(&mut state, "omar", DAY, centre);
    assert_eq!(
        text(&page, "im-empty"),
        "Your import list is empty. Import a product below."
    );
    assert_eq!(
        text(&page, "dso-empty"),
        "No order has been sent to a customer yet."
    );
    assert_eq!(attr(&page, "mystore", "action"), "/api/dropshipping/store");
    // Importing, and what cannot be done before the store is set up.
    let (_, imported) = press(
        &mut state,
        "omar",
        DAY,
        &page,
        "ds-led-strip-5m-import",
        &[],
    );
    assert_eq!(
        text(&imported, "im-led-strip-5m-cost"),
        "Cost $6.40 + $4.50 shipping"
    );
    assert_eq!(
        text(&imported, "im-led-strip-5m-retail"),
        "Not in your store"
    );
    assert_eq!(
        text(&imported, "push-hint"),
        "Save your store above to push products to it."
    );
    assert!(!has(&imported, "push-led-strip-5m"));
    let push = "/api/dropshipping/push";
    let (status, answer) = call(
        &mut state,
        "omar",
        DAY,
        push,
        json!({"product": "led-strip-5m"}),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (
            400,
            Some("set up your store first: its name, platform and price multiplier")
        )
    );
    let (status, answer) = call(
        &mut state,
        "omar",
        DAY,
        push,
        json!({"product": "bt-speaker"}),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (400, Some("import this product to your store first"))
    );
    // My store: a name, one of the platforms, a multiplier.
    for (body, why) in [
        (
            json!({"name": "", "platform": "Own website", "multiplier": "2"}),
            "your store needs a name",
        ),
        (
            json!({"name": "Rover Parts", "platform": "Carrier pigeon", "multiplier": "2"}),
            "the platform is one of: Own website, Online store builder, Marketplace storefront, Social media shop",
        ),
        (
            json!({"name": "Rover Parts", "platform": "Own website", "multiplier": "0.5"}),
            "the price multiplier is between 1 and 100",
        ),
        (
            json!({"name": "Rover Parts", "platform": "Own website", "multiplier": "double"}),
            "the price multiplier is a number such as 2.5",
        ),
    ] {
        let (status, answer) = call(&mut state, "omar", DAY, "/api/dropshipping/store", body);
        assert_eq!((status, answer["error"].as_str()), (400, Some(why)));
    }
    let (status, saved) = press(
        &mut state,
        "omar",
        DAY,
        &imported,
        "mystore",
        &[
            ("name", "Rover Parts"),
            ("platform", "Online store builder"),
            ("multiplier", "2.5"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&saved, "mystore-now"),
        "Rover Parts · Online store builder · retail price: cost × 2.5 + $4.50 shipping"
    );
    assert_eq!(attr(&saved, "mystore-name", "value"), "Rover Parts");
    // Cost times the multiplier plus the shipping: 6.40 × 2.5 + 4.50.
    assert_eq!(
        text(&saved, "im-led-strip-5m-retail"),
        "Not in your store · retail $20.50"
    );
    let title = "COB LED Strip 24V, 480 LEDs per Metre, 5m Reel";
    assert_eq!(
        text(&saved, "push-led-strip-5m-go"),
        format!("Push to my store: {title}")
    );
    let (status, pushed) = press(
        &mut state,
        "omar",
        2 * DAY,
        &saved,
        "push-led-strip-5m",
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(
        text(&pushed, "im-led-strip-5m-retail"),
        "Listed in Rover Parts at $20.50 since Sep 19, 2026"
    );
    assert_eq!(
        text(&pushed, "push-led-strip-5m-go"),
        format!("Take out of my store: {title}")
    );
    let s = shop(&state);
    let a = &s.accounts["omar"];
    assert_eq!(
        (
            a.store_name.as_str(),
            a.store_platform.as_str(),
            a.store_multiplier
        ),
        ("Rover Parts", "Online store builder", 250)
    );
    assert_eq!(a.store_products["led-strip-5m"].retail_cents, 2050);
    // A customer's order: one reel, though the listing's minimum is ten.
    let link = attr(&pushed, "im-led-strip-5m-order", "href");
    assert_eq!(link, "/buyer/dropshipping/order?product=led-strip-5m");
    let (status, order_form) = get(&mut state, "omar", 3 * DAY, &link);
    assert_eq!(status, 200);
    assert_eq!(
        text(&order_form, "dropship-cost"),
        "Cost $6.40 per reel + $4.50 shipping an order. No minimum order. 9,600 in stock."
    );
    assert_eq!(
        text(&order_form, "dropship-retail"),
        "Your store's price: $20.50"
    );
    assert_eq!(attr(&order_form, "dropship-qty", "value"), "1");
    let (status, placed) = press(
        &mut state,
        "omar",
        3 * DAY,
        &order_form,
        "dropship",
        &[
            ("customer", "Dana Whitlow"),
            ("address", "18 Alder Row, Tacoma, WA 98402"),
        ],
    );
    assert_eq!(status, 200);
    assert_eq!(text(&placed, "status"), "Unpaid");
    let s = shop(&state);
    let o = s.orders.values().next().unwrap().clone();
    assert_eq!(
        (o.kind.as_str(), o.ship_to.as_str(), o.supplier.as_str()),
        (
            "dropship",
            "Dana Whitlow, 18 Alder Row, Tacoma, WA 98402",
            "brightquay"
        )
    );
    assert_eq!(
        (
            o.items[0].qty,
            o.items[0].price_cents,
            o.trade.shipping_cents,
            o.grand_cents()
        ),
        (1, 640, 450, 1090)
    );
    assert_eq!(o.kind_label(), Some("Dropshipping order"));
    assert_eq!(s.installment(&o), Some(("full", 1090)));
    assert_eq!(s.products["led-strip-5m"].stock, 9599);
    // It is listed in the centre with its status and where it goes.
    let (_, centre_page) = get(&mut state, "omar", 3 * DAY, centre);
    let row = format!("dso-{}", o.id);
    assert_eq!(text(&centre_page, &format!("{row}-s")), "Unpaid");
    assert_eq!(
        text(&centre_page, &format!("{row}-t")),
        format!("1 × {title}")
    );
    assert_eq!(
        text(&centre_page, &format!("{row}-to")),
        "To Dana Whitlow, 18 Alder Row, Tacoma, WA 98402 · Sep 20, 2026"
    );
    assert_eq!(text(&centre_page, &format!("{row}-p")), "$10.90");
    assert_eq!(attr(&centre_page, &row, "href"), format!("/order/{}", o.id));
    let read = api(&mut state, "omar", 3 * DAY, "/api/dropshipping");
    assert_eq!(read["store"]["multiplier"], 250);
    assert_eq!(read["imports"][0]["retail_cents"], 2050);
    assert_eq!(read["imports"][0]["listed"]["retail_cents"], 2050);
    assert_eq!(
        read["orders"][0]["ship_to"],
        "Dana Whitlow, 18 Alder Row, Tacoma, WA 98402"
    );
    // Through JSON, three units; and what is refused.
    let (status, three) = call(
        &mut state,
        "omar",
        3 * DAY,
        "/api/orders",
        json!({"product": "led-strip-5m", "kind": "dropship", "qty": 3,
               "ship_to": "Idris Bello, 4 Quay Lane, Hull HU1 1AA"}),
    );
    assert_eq!(status, 200);
    assert_eq!(three["total_cents"], 1920);
    for (body, why) in [
        (
            json!({"product": "led-strip-5m", "kind": "dropship", "qty": 1}),
            "the customer's name and address are required",
        ),
        (
            json!({"product": "led-strip-5m", "kind": "dropship", "qty": 1, "customer": "Dana"}),
            "the customer's name and address are required",
        ),
        (
            json!({"product": "bt-speaker", "kind": "dropship", "qty": 1, "ship_to": "Dana, Tacoma"}),
            "import this product to your store first",
        ),
        (
            json!({"product": "led-strip-5m", "kind": "gift", "qty": 1}),
            "an order is ordinary, a sample or a dropshipping order",
        ),
    ] {
        let (status, answer) = call(&mut state, "omar", 3 * DAY, "/api/orders", body);
        assert_eq!((status, answer["error"].as_str()), (400, Some(why)));
    }
    assert_eq!(
        get(
            &mut state,
            "omar",
            3 * DAY,
            "/buyer/dropshipping/order?product=bt-speaker"
        )
        .0,
        404
    );
    // A completed dropshipping order can be sent again to the same customer.
    cw_internet::merge(
        &mut state,
        &json!({"orders": {&o.id: {"status": "Completed"}}}),
    );
    let (_, done) = get(&mut state, "omar", 9 * DAY, centre);
    let again = attr(&done, &format!("{row}-again"), "href");
    assert_eq!(again, format!("/order/{}/again", o.id));
    let (_, again_page) = get(&mut state, "omar", 9 * DAY, &again);
    assert_eq!(text(&again_page, "again-total"), "Total today: $10.90");
    let (status, _) = press(&mut state, "omar", 9 * DAY, &again_page, "reorder", &[]);
    assert_eq!(status, 200);
    let s = shop(&state);
    let repeat = s.orders.values().last().unwrap();
    assert_eq!(
        (
            repeat.kind.as_str(),
            repeat.ship_to.as_str(),
            repeat.reorder_of.as_str()
        ),
        ("dropship", o.ship_to.as_str(), o.id.as_str())
    );
    assert_eq!(repeat.grand_cents(), 1090);
    // Taking the product off the import list takes it out of the store too.
    let (status, _) = press(
        &mut state,
        "omar",
        9 * DAY,
        &done,
        "ds-led-strip-5m-import",
        &[],
    );
    assert_eq!(status, 200);
    let s = shop(&state);
    assert!(s.imports.is_empty() && s.accounts["omar"].store_products.is_empty());
}

#[test]
fn a_state_no_one_sourced_in_serialises_as_before() {
    let state = load();
    let text = serde_json::to_string(&state).unwrap();
    for field in [
        "store_name",
        "store_platform",
        "store_multiplier",
        "store_products",
        "\"sku\"",
        "reorder_of",
        "ship_to",
    ] {
        assert!(
            !text.contains(field),
            "{field} is written into an untouched state"
        );
    }
}
