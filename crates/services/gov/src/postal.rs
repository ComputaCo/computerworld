//! The `postal` service: the national post's mailbox preview, where the letters offices
//! mail land after their business days in transit. It shows what is coming (sender and
//! expected date only, as a mail-scan preview does) and, once delivered, the letter.
//!
//! Offices post letters to `POST /api/deliver` over the synthetic network; only the
//! nodes named in `senders` may (empty: any). The seed's `residents` are also the
//! identity records offices proof accounts against (`identity.from`).
use crate::cal;
use crate::config::Resident;
use crate::engine::Letter;
use crate::pages::{letter_sheet, CSS};
use cw_protocol::{HttpRequest, HttpResponse, PageTheme, Result};
use cw_sdk::{Service, ServiceContext};
use cw_service_common as web;
use cw_service_common::html::{div, el, link, page, span, Document, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub struct PostalService;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PostalState {
    pub name: String,
    pub banner: String,
    pub seal: String,
    pub tagline: String,
    pub skin: String,
    pub theme: PageTheme,
    pub senders: Vec<String>,
    pub residents: BTreeMap<String, Resident>,
    pub letters: BTreeMap<String, Piece>,
    pub next: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Piece {
    pub id: String,
    pub to: String,
    pub name: String,
    pub address: String,
    pub from: String,
    pub return_address: String,
    pub subject: String,
    pub body: String,
    pub reference: String,
    /// The sender's own id for the letter.
    pub sender_id: String,
    pub sender_node: String,
    pub mailed: u64,
    pub delivered: u64,
}

fn shell(s: &PostalState, actor: &str, title: &str, main: Vec<Html>) -> Result<HttpResponse> {
    let t = &s.theme;
    let or = |v: &Option<String>, d: &str| v.clone().unwrap_or_else(|| d.to_owned());
    let root = format!(
        "--accent: {}; --ink: {}; --muted: {}; --surface: {}; --paper: {}",
        or(&t.accent, "#333366"),
        or(&t.ink, "#1b1b1b"),
        or(&t.muted, "#565c65"),
        or(&t.surface, "#f0f0f0"),
        or(&t.background, "#ffffff")
    );
    let header = el("header").id("top").class("top").child(
        div("wrap head-row")
            .child(
                el("a")
                    .id("brand")
                    .class("brand")
                    .attr("href", "/")
                    .child(span("seal").attr("aria-hidden", "true").text(&s.seal))
                    .child(
                        span("names")
                            .child(span("jur").text(&s.banner))
                            .child(span("agency").text(&s.name)),
                    ),
            )
            .child(span("who").id("who").text(if actor.is_empty() {
                "Not signed in".to_owned()
            } else {
                format!("Mail for {actor}")
            })),
    );
    let nav = el("nav")
        .id("nav")
        .class("nav")
        .child(div("wrap navrow").child(link("nav-mailbox", "/", "Mailbox").class("tab on")));
    let banner = div("banner")
        .id("banner")
        .child(div("wrap").child(span("").text(format!("An official website of {}", s.banner))));
    let doc = Document::new(format!("{title} | {}", s.name))
        .lang("en")
        .stylesheet(CSS)
        .root_style(&root)
        .body_class(&format!(
            "skin-{}",
            if s.skin.is_empty() { "post" } else { &s.skin }
        ))
        .body([
            banner,
            header,
            nav,
            el("main").id("main").class("wrap main").children(main),
        ]);
    page(&doc)
}

fn as_letter(p: &Piece) -> Letter {
    Letter {
        id: p.id.clone(),
        to: p.to.clone(),
        name: p.name.clone(),
        address: p.address.clone(),
        subject: p.subject.clone(),
        body: p.body.clone(),
        case: p.reference.clone(),
        mailed: p.mailed,
        delivered: p.delivered,
        ..Letter::default()
    }
}

impl Service for PostalService {
    fn kind(&self) -> &str {
        "postal"
    }
    fn initialize(&self, initial: Value, _c: &ServiceContext) -> Result<Value> {
        let gated = web::shape(initial, &["residents", "letters", "theme"], &["senders"])?;
        web::theme(&gated)?;
        let s: PostalState = web::load(&gated)?;
        Ok(serde_json::to_value(s)?)
    }
    fn handle(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        r: &HttpRequest,
    ) -> Result<HttpResponse> {
        let mut s: PostalState = web::load(state)?;
        let path = web::path(r);
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let actor = c.actor.as_str();
        let mine = |s: &PostalState| -> (Vec<Piece>, Vec<Piece>) {
            let mut all: Vec<Piece> = s
                .letters
                .values()
                .filter(|p| p.to == actor)
                .cloned()
                .collect();
            all.sort_by_key(|p| std::cmp::Reverse((p.delivered, p.id.clone())));
            all.into_iter().partition(|p| p.delivered <= c.tick)
        };
        match (r.method.as_str(), parts.as_slice()) {
            ("GET", [""]) => {
                let (here, coming) = mine(&s);
                let main = vec![
                    div("head")
                        .child(el("h1").id("title").text("Your mailbox"))
                        .child(el("p").class("sub").text(&s.tagline)),
                    div("card")
                        .id("coming")
                        .child(el("h2").text("Coming to your mailbox"))
                        .child(if coming.is_empty() {
                            el("p").class("empty").text("Nothing is on its way.")
                        } else {
                            el("ul").class("list").each(coming, |p| {
                                el("li")
                                    .id(format!("coming-{}", p.id))
                                    .child(el("span").text(format!("From {}", p.from)))
                                    .child(span("muted").text(format!(
                                        "Expected {}",
                                        cal::date(p.delivered).long()
                                    )))
                            })
                        }),
                    div("card")
                        .id("delivered")
                        .child(el("h2").text("Delivered"))
                        .child(if here.is_empty() {
                            el("p").class("empty").text("No mail has been delivered.")
                        } else {
                            el("ul").class("list").each(here, |p| {
                                el("li")
                                    .child(link(
                                        &format!("mail-{}", p.id),
                                        format!("/letters/{}", p.id),
                                        format!("{}: {}", p.from, p.subject),
                                    ))
                                    .child(span("muted").text(format!(
                                        "Delivered {}",
                                        cal::date(p.delivered).long()
                                    )))
                            })
                        }),
                ];
                shell(&s, actor, "Mailbox", main)
            }
            ("GET", ["letters", id]) => match s
                .letters
                .get(*id)
                .filter(|p| p.to == actor && p.delivered <= c.tick)
            {
                Some(p) => shell(
                    &s,
                    actor,
                    &p.subject,
                    vec![
                        letter_sheet(&p.from, &p.return_address, &as_letter(p)),
                        link("back", "/", "Back to the mailbox"),
                    ],
                ),
                None => {
                    let mut r = shell(
                        &s,
                        actor,
                        "Not delivered",
                        vec![div("card error")
                            .id("error")
                            .child(
                                el("p")
                                    .id("error-message")
                                    .text("That letter is not in your mailbox."),
                            )
                            .child(link("error-back", "/", "Go back"))],
                    )?;
                    r.status = 404;
                    Ok(r)
                }
            },
            ("GET", ["api", "mailbox"]) => {
                let (here, coming) = mine(&s);
                HttpResponse::json(
                    200,
                    &json!({
                        "delivered": here,
                        "coming": coming.iter().map(|p| json!({"id": p.id, "from": p.from, "delivered": p.delivered})).collect::<Vec<_>>(),
                    }),
                )
            }
            ("POST", ["api", "deliver"]) => {
                if !s.senders.is_empty() && !s.senders.contains(&c.source) {
                    return web::error(403, format!("{} is not an authorised mailer", c.source));
                }
                let b = web::body(r)?;
                let t = |k: &str| web::text(&b, k);
                if t("to").is_empty() || t("subject").is_empty() {
                    return web::error(400, "a letter needs an addressee and a subject");
                }
                s.next += 1;
                let id = format!("P{:07}", s.next);
                let delivered = b
                    .get("delivered")
                    .and_then(Value::as_u64)
                    .unwrap_or(c.tick)
                    .max(c.tick);
                s.letters.insert(
                    id.clone(),
                    Piece {
                        id: id.clone(),
                        to: t("to"),
                        name: t("name"),
                        address: t("address"),
                        from: t("from"),
                        return_address: t("return_address"),
                        subject: t("subject"),
                        body: t("body"),
                        reference: t("reference"),
                        sender_id: t("id"),
                        sender_node: c.source.clone(),
                        mailed: c.tick,
                        delivered,
                    },
                );
                web::save(state, &s)?;
                HttpResponse::json(202, &json!({"id": id, "delivered": delivered}))
            }
            _ => web::error(404, "route not found"),
        }
    }
}
