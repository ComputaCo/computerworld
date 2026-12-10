//! What the office's website shows. Every control a person uses carries an id the agent
//! API and the procedures address it by; they are listed in the crate docs.
use crate::cal;
use crate::config::{Field, Program};
use crate::engine::{AgencyState, Case, Record};
use crate::util::{self, money};
use cw_protocol::{HttpResponse, Result};
use cw_service_common::html::{
    button, div, el, form, hidden, href, label, link, page, span, text_input, Document, Html,
};

pub(crate) const CSS: &str = include_str!("gov.css");

pub fn status_label(s: &str) -> String {
    match s {
        "in_review" => "In review".into(),
        "corrections_required" => "Corrections required".into(),
        other => {
            let t = other.replace('_', " ");
            let mut c = t.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        }
    }
}
fn tone(s: &str) -> &'static str {
    match s {
        "approved" | "active" | "filed" | "passed" | "finaled" | "verified" | "good standing" => {
            "good"
        }
        "corrections_required"
        | "verifying"
        | "in_review"
        | "draft"
        | "open"
        | "scheduled"
        | "delinquent"
        | "overdue" => "warn",
        _ => "bad",
    }
}
pub fn badge(id: &str, s: &str) -> Html {
    span(&format!("badge {}", tone(s)))
        .id(id)
        .text(status_label(s))
}

pub struct Shell<'a> {
    pub s: &'a AgencyState,
    pub actor: &'a str,
}
impl Shell<'_> {
    pub fn page(&self, title: &str, current: &str, main: Vec<Html>) -> Result<HttpResponse> {
        let s = self.s;
        let t = &s.theme;
        let or = |v: &Option<String>, d: &str| v.clone().unwrap_or_else(|| d.to_owned());
        let root = format!(
            "--accent: {}; --ink: {}; --muted: {}; --surface: {}; --paper: {}",
            or(&t.accent, "#1a4480"),
            or(&t.ink, "#1b1b1b"),
            or(&t.muted, "#565c65"),
            or(&t.surface, "#f0f0f0"),
            or(&t.background, "#ffffff"),
        );
        let mut nav = vec![
            ("nav-home", "/".to_owned(), "Home"),
            ("nav-status", "/status".to_owned(), "Check status"),
        ];
        if !s.register.is_empty() {
            nav.push(("nav-search", "/search".into(), "Search records"));
        }
        nav.push(("nav-account", "/account".into(), "My account"));
        nav.push(("nav-letters", "/letters".into(), "Correspondence"));
        if s.staff.iter().any(|m| m == self.actor) {
            nav.push(("nav-staff", "/staff".into(), "Staff"));
        }
        let who = match s.account(self.actor) {
            Some(a) => format!("Signed in as {}", a.name),
            None if self.actor.is_empty() => "Not signed in".into(),
            None => format!("{}: no account yet", self.actor),
        };
        let banner = div("banner").id("banner").child(
            div("wrap")
                .child(span("flag").attr("aria-hidden", "true").text("■"))
                .child(span("").text(format!(
                    "An official website of {}",
                    if s.banner.is_empty() {
                        &s.jurisdiction
                    } else {
                        &s.banner
                    }
                ))),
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
                                .child(span("jur").text(&s.jurisdiction))
                                .child(span("agency").text(&s.name)),
                        ),
                )
                .child(span("who").id("who").text(who)),
        );
        let nav = el("nav")
            .id("nav")
            .class("nav")
            .child(div("wrap navrow").each(&nav, |(id, href, text)| {
                let on = *id == current;
                el("a")
                    .id(*id)
                    .attr("href", href.as_str())
                    .class(if on { "tab on" } else { "tab" })
                    .when(on, |n| n.attr("aria-current", "page"))
                    .text(*text)
            }));
        let footer = el("footer").id("footer").class("foot").child(
            div("wrap")
                .child(el("p").child(el("strong").text(&s.name)))
                .child(el("p").text(&s.address))
                .when(!s.phone.is_empty(), |n| {
                    n.child(el("p").text(format!("Phone {}", s.phone)))
                }),
        );
        let doc = Document::new(format!("{title} | {}", s.name))
            .lang("en")
            .stylesheet(CSS)
            .root_style(&root)
            .body_class(&format!(
                "skin-{}",
                if s.skin.is_empty() { "gov" } else { &s.skin }
            ))
            .body([
                banner,
                header,
                nav,
                el("main").id("main").class("wrap main").children(main),
                footer,
            ]);
        page(&doc)
    }
    pub fn refused(&self, message: &str, back: &str) -> Result<HttpResponse> {
        let mut r = self.page(
            "There is a problem",
            "",
            vec![div("card error")
                .id("error")
                .child(el("h1").id("error-title").text("There is a problem"))
                .child(el("p").id("error-message").text(message))
                .child(link("error-back", back, "Go back"))],
        )?;
        r.status = 400;
        Ok(r)
    }
}

fn h1(title: &str, sub: &str) -> Html {
    div("head")
        .child(el("h1").id("title").text(title))
        .when(!sub.is_empty(), |n| n.child(el("p").class("sub").text(sub)))
}
fn field_input(f: &Field, value: &str, error: Option<&String>) -> Html {
    let id = format!("f-{}", f.name);
    let mut caption = f.label.clone();
    if !f.required {
        caption.push_str(" (optional)");
    }
    let mut hint = f.hint.clone();
    if f.kind == "choice" && hint.is_empty() {
        hint = format!("One of: {}", f.choices.join(", "));
    }
    div(if error.is_some() {
        "field invalid"
    } else {
        "field"
    })
    .child(label(&id, caption))
    .when(!hint.is_empty(), |n| {
        n.child(el("p").class("hint").text(hint))
    })
    .maybe(error.map(|e| el("p").class("err").id(format!("err-{}", f.name)).text(e)))
    .child(text_input(&id, &f.name, value).attr("autocomplete", "off"))
}
fn plain_field(id: &str, name: &str, caption: &str, value: &str, hint: &str) -> Html {
    div("field")
        .child(label(id, caption))
        .when(!hint.is_empty(), |n| {
            n.child(el("p").class("hint").text(hint))
        })
        .child(text_input(id, name, value).attr("autocomplete", "off"))
}
fn kv(rows: Vec<(String, String)>) -> Html {
    el("table")
        .class("kv")
        .child(el("tbody").each(rows, |(k, v)| {
            el("tr").child(el("th").text(k)).child(el("td").text(v))
        }))
}
fn processing(p: &Program) -> String {
    match p.review.mode.as_str() {
        "queue" | "staff" => format!(
            "Reviewed by staff; allow {} business day{}",
            p.review.business_days,
            if p.review.business_days == 1 { "" } else { "s" }
        ),
        _ => "Processed online as soon as it is submitted".into(),
    }
}
fn fee_line(p: &Program) -> String {
    let mut parts = vec![];
    if p.fee.base_cents > 0 {
        parts.push(money(p.fee.base_cents));
    }
    if !p.fee.bps_of.is_empty() {
        parts.push(format!(
            "{}.{:02}% of the {}",
            p.fee.bps / 100,
            p.fee.bps % 100,
            p.fee.bps_of.replace('_', " ")
        ));
    }
    if !p.fee.field.is_empty() {
        parts.push(format!("the {} you owe", p.fee.field.replace('_', " ")));
    }
    if parts.is_empty() {
        "No fee".into()
    } else {
        parts.join(" plus ")
    }
}

pub fn home(s: &AgencyState, actor: &str) -> Result<HttpResponse> {
    let mut programs: Vec<(&String, &Program)> = s.programs.iter().collect();
    programs.sort_by_key(|(id, p)| (p.order, (*id).clone()));
    let mut cats: Vec<String> = vec![];
    for (_, p) in &programs {
        if !cats.contains(&p.category) {
            cats.push(p.category.clone());
        }
    }
    let mut main = vec![div("hero")
        .id("hero")
        .child(el("h1").id("title").text(&s.name))
        .child(el("p").class("sub").text(&s.tagline))];
    for (ci, cat) in cats.iter().enumerate() {
        main.push(
            el("section")
                .class("card")
                .id(format!("cat-{ci}"))
                .child(el("h2").text(if cat.is_empty() { "Services" } else { cat }))
                .child(el("ul").class("services").each(
                    programs.iter().filter(|(_, p)| &p.category == cat),
                    |(id, p)| {
                        el("li")
                            .child(
                                link(&format!("svc-{id}"), format!("/services/{id}"), &p.title)
                                    .class("big-link"),
                            )
                            .child(el("p").class("muted").text(&p.summary))
                            .child(el("p").class("meta").text(format!(
                                "Fee: {}. {}.",
                                fee_line(p),
                                processing(p)
                            )))
                    },
                )),
        );
    }
    let mut tools = el("section")
        .class("card")
        .id("tools")
        .child(el("h2").text("Look something up"));
    tools = tools.child(link(
        "tool-status",
        "/status",
        "Check the status of an application",
    ));
    if !s.register.is_empty() {
        tools = tools
            .child(el("br"))
            .child(link("tool-search", "/search", &s.register))
            .child(el("br"))
            .child(link(
                "tool-name",
                "/name-check",
                "Check whether a business name is available",
            ));
    }
    main.push(tools);
    Shell { s, actor }.page("Home", "nav-home", main)
}

pub fn program(
    s: &AgencyState,
    actor: &str,
    id: &str,
    p: &Program,
    record: &str,
) -> Result<HttpResponse> {
    let account = s.account(actor);
    let mut steps = el("ol").class("steps").id("steps");
    for pg in &p.pages {
        steps = steps.child(el("li").text(&pg.title));
    }
    for a in &p.attachments {
        steps = steps.child(el("li").text(format!("Upload: {}", a.label)));
    }
    steps = steps.child(el("li").text("Review and sign"));
    if p.fee.base_cents > 0 || !p.fee.field.is_empty() || !p.fee.bps_of.is_empty() {
        steps = steps.child(el("li").text("Pay"));
    }
    let start = match account {
        None => div("notice")
            .id("need-account")
            .child(el("p").text("You need an account to apply online."))
            .child(link("open-account", "/account", "Create an account")),
        Some(a) if p.verified && !a.verified => div("notice")
            .id("need-verify")
            .child(el("p").text("Your identity is not verified yet. Enter the code we mailed you."))
            .child(link("open-account", "/account", "Verify your identity")),
        Some(_) => form("start", format!("/services/{id}/start"), "post")
            .when(!record.is_empty(), |n| {
                n.child(hidden("record", record))
                    .child(el("p").id("start-record").text(format!("For {record}")))
            })
            .child(button(
                "start-submit",
                if p.against.is_empty() {
                    "Start application"
                } else {
                    "Start filing"
                },
            )),
    };
    let mut rows = vec![
        ("Fee".to_owned(), fee_line(p)),
        ("Processing".to_owned(), processing(p)),
    ];
    if !p.against.is_empty() {
        rows.push((
            "Filed for".into(),
            format!("an existing {}", p.against.join(" or ")),
        ));
    }
    if let Some(l) = &p.fee.late {
        let mut late = vec![];
        if l.flat_cents > 0 {
            late.push(money(l.flat_cents));
        }
        if l.bps_per_month > 0 {
            late.push(format!(
                "{}% of the amount due per month late (at most {}%)",
                l.bps_per_month as f64 / 100.0,
                l.max_bps as f64 / 100.0
            ));
        }
        rows.push(("Late filing".into(), late.join(" plus ")));
    }
    Shell { s, actor }.page(
        &p.title,
        "",
        vec![
            h1(&p.title, &p.summary),
            div("card").child(kv(rows)),
            div("card")
                .child(el("h2").text("What you will do"))
                .child(steps)
                .child(start),
        ],
    )
}

pub fn account(s: &AgencyState, actor: &str, notice: &str) -> Result<HttpResponse> {
    let sh = Shell { s, actor };
    let Some(a) = s.account(actor) else {
        let f = form("account", "/account", "post")
            .child(plain_field("acct-name", "name", "Full legal name", "", ""))
            .child(plain_field(
                "acct-dob",
                "dob",
                "Date of birth",
                "",
                "MM/DD/YYYY",
            ))
            .child(plain_field(
                "acct-ssn",
                "ssn",
                "Social Security number",
                "",
                "We use it only to confirm who you are.",
            ))
            .child(plain_field(
                "acct-address",
                "address",
                "Home street address",
                "",
                "",
            ))
            .child(plain_field("acct-zip", "zip", "ZIP code", "", ""))
            .child(plain_field("acct-email", "email", "Email", "", ""))
            .child(plain_field(
                "acct-phone",
                "phone",
                "Phone (optional)",
                "",
                "",
            ))
            .child(button("account-submit", "Create account"));
        return sh.page(
            "Create an account",
            "nav-account",
            vec![
                h1(
                    "Create an account",
                    &format!(
                        "One account for everything you do online with the {}.",
                        s.name
                    ),
                ),
                div("card").child(f),
            ],
        );
    };
    let mut main = vec![h1("My account", &a.name)];
    if !notice.is_empty() {
        main.push(div("notice").id("notice").child(el("p").text(notice)));
    }
    if !a.verified {
        main.push(
            div("card warnbox")
                .id("verify-card")
                .child(el("h2").text("Verify your identity"))
                .child(el("p").text(if a.locked {
                    "This account is locked. Call us to unlock it."
                } else {
                    "We could not confirm your identity from our records, so we mailed a six-digit code to your home address. It usually arrives in three business days."
                }))
                .when(!a.locked, |n| {
                    n.child(form("verify", "/account/verify", "post").child(plain_field("verify-code", "code", "Verification code", "", "")).child(button("verify-submit", "Verify")))
                }),
        );
    }
    main.push(
        div("card")
            .id("profile")
            .child(el("h2").text("Profile"))
            .child(kv(vec![
                ("Name".into(), a.name.clone()),
                (
                    "Identity".into(),
                    if a.verified {
                        format!("Verified ({})", a.method)
                    } else {
                        "Not verified".into()
                    },
                ),
                ("Address".into(), format!("{} {}", a.address, a.zip)),
                ("Email".into(), a.email.clone()),
                ("SSN".into(), format!("***-**-{}", a.ssn_last4)),
            ])),
    );
    let mut records: Vec<&Record> = s
        .records
        .values()
        .filter(|r| r.owner == actor || r.team.iter().any(|m| m == actor))
        .collect();
    records.sort_by_key(|r| r.issued);
    main.push(
        div("card")
            .id("records")
            .child(el("h2").text("My records"))
            .child(if records.is_empty() {
                el("p").class("empty").text("Nothing on file yet.")
            } else {
                table(
                    &["Number", "Name", "Type", "Status"],
                    records
                        .iter()
                        .map(|r| {
                            vec![
                                link(
                                    &format!("record-{}", r.number),
                                    format!("/records/{}", r.number),
                                    &r.number,
                                ),
                                el("span").text(&r.name),
                                el("span").text(&r.label),
                                badge(&format!("record-status-{}", r.number), &r.status),
                            ]
                        })
                        .collect(),
                )
            }),
    );
    let mut due: Vec<_> = s
        .obligations
        .values()
        .filter(|o| {
            o.status != "filed"
                && s.records
                    .get(&o.record)
                    .is_some_and(|r| r.owner == actor || r.team.iter().any(|m| m == actor))
        })
        .collect();
    due.sort_by_key(|o| (o.due, o.id.clone()));
    main.push(
        div("card")
            .id("due")
            .child(el("h2").text("Filings due"))
            .child(if due.is_empty() {
                el("p").class("empty").text("Nothing is due.")
            } else {
                table(
                    &["Record", "Filing", "Period", "Due", "Status"],
                    due.iter()
                        .map(|o| {
                            let title = s
                                .programs
                                .get(&o.program)
                                .map(|p| p.title.clone())
                                .unwrap_or_default();
                            vec![
                                el("span").text(&o.record),
                                link(
                                    &format!("file-{}", o.id),
                                    href(
                                        &format!("/services/{}", o.program),
                                        &[("record", &o.record)],
                                    ),
                                    title,
                                ),
                                el("span").text(&o.label),
                                el("span").text(cal::date(o.due).long()),
                                badge(&format!("due-status-{}", o.id), &o.status),
                            ]
                        })
                        .collect(),
                )
            }),
    );
    let mut cases: Vec<&Case> = s.cases.values().filter(|c| c.actor == actor).collect();
    cases.sort_by_key(|c| std::cmp::Reverse(c.created));
    main.push(
        div("card")
            .id("cases")
            .child(el("h2").text("My applications and filings"))
            .child(if cases.is_empty() {
                el("p")
                    .class("empty")
                    .text("You have not started anything yet.")
            } else {
                table(
                    &["Case", "Service", "Status", "Updated"],
                    cases
                        .iter()
                        .map(|c| {
                            vec![
                                link(&format!("case-{}", c.id), format!("/cases/{}", c.id), &c.id),
                                el("span").text(
                                    s.programs
                                        .get(&c.program)
                                        .map(|p| p.title.clone())
                                        .unwrap_or_default(),
                                ),
                                badge(&format!("case-status-{}", c.id), &c.status),
                                el("span").text(
                                    cal::date(
                                        c.history.last().map(|e| e.tick).unwrap_or(c.created),
                                    )
                                    .long(),
                                ),
                            ]
                        })
                        .collect(),
                )
            }),
    );
    sh.page("My account", "nav-account", main)
}

fn table(head: &[&str], rows: Vec<Vec<Html>>) -> Html {
    el("table")
        .child(el("thead").child(el("tr").each(head, |h| el("th").text(*h))))
        .child(el("tbody").each(rows, |cells| el("tr").each(cells, |c| el("td").child(c))))
}

fn progress(p: &Program, c: &Case, here: &str) -> Html {
    let mut steps: Vec<(String, String, String)> = p
        .pages
        .iter()
        .enumerate()
        .map(|(i, pg)| {
            (
                format!("step-{}", i + 1),
                format!("/cases/{}/page/{}", c.id, i + 1),
                pg.title.clone(),
            )
        })
        .collect();
    if !p.attachments.is_empty() {
        steps.push((
            "step-attachments".into(),
            format!("/cases/{}/attachments", c.id),
            "Uploads".into(),
        ));
    }
    if c.status == "draft" {
        steps.push((
            "step-review".into(),
            format!("/cases/{}/review", c.id),
            "Review and sign".into(),
        ));
    }
    el("ol")
        .class("progress")
        .id("progress")
        .each(steps, |(id, h, t)| {
            el("li")
                .class(if id == here { "on" } else { "" })
                .child(link(&id, h, t))
        })
}

pub fn form_page(
    s: &AgencyState,
    actor: &str,
    c: &Case,
    p: &Program,
    n: usize,
    errors: &[(String, String)],
) -> Result<HttpResponse> {
    let pg = &p.pages[n];
    let errs: std::collections::BTreeMap<&String, &String> =
        errors.iter().map(|(k, v)| (k, v)).collect();
    let mut f = form("page", format!("/cases/{}/page/{}", c.id, n + 1), "post");
    for field in &pg.fields {
        let v = c.answers.get(&field.name).cloned().unwrap_or_default();
        f = f.child(field_input(field, &v, errs.get(&field.name).copied()));
    }
    f = f.child(button("next", "Save and continue"));
    let mut main = vec![
        h1(
            &p.title,
            &format!(
                "Case {}. Page {} of {}: {}",
                c.id,
                n + 1,
                p.pages.len(),
                pg.title
            ),
        ),
        progress(p, c, &format!("step-{}", n + 1)),
    ];
    if !errors.is_empty() {
        main.push(
            div("card error")
                .id("errors")
                .child(el("h2").text(format!(
                    "Fix {} problem{} on this page",
                    errors.len(),
                    if errors.len() == 1 { "" } else { "s" }
                )))
                .child(el("ul").each(errors, |(_, e)| el("li").text(e))),
        );
    }
    if !c.period.is_empty() {
        main.push(
            div("notice")
                .id("period")
                .child(el("p").text(format!("Filing for {} ({})", c.period, c.record))),
        );
    }
    main.push(
        div("card")
            .when(!pg.intro.is_empty(), |n| {
                n.child(el("p").class("intro").text(&pg.intro))
            })
            .child(f),
    );
    Shell { s, actor }.page(&pg.title, "", main)
}

pub fn attachments(
    s: &AgencyState,
    actor: &str,
    c: &Case,
    p: &Program,
    errors: &[(String, String)],
) -> Result<HttpResponse> {
    let replacing = c.status == "corrections_required" && errors.is_empty();
    let mut f = form(
        "attachments",
        format!("/cases/{}/attachments", c.id),
        "post",
    );
    for a in &p.attachments {
        let id = format!("a-{}", a.name);
        let err = errors
            .iter()
            .find(|(k, _)| k == &a.name)
            .map(|(_, e)| e.clone());
        let mut hint = a.hint.clone();
        if !a.keys.is_empty() {
            hint = format!(
                "{hint} The sheet must show: {}.",
                a.keys
                    .iter()
                    .map(|k| format!("{k}:"))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
            .trim()
            .to_owned();
        }
        f = f.child(
            div(if err.is_some() {
                "field invalid"
            } else {
                "field"
            })
            .child(label(
                &id,
                format!("{}{}", a.label, if a.required { "" } else { " (optional)" }),
            ))
            .when(!hint.is_empty(), |n| {
                n.child(el("p").class("hint").text(hint))
            })
            .maybe(err.map(|e| el("p").class("err").id(format!("err-{}", a.name)).text(e)))
            // Answering corrections uploads a new sheet; the one on file is shown above it.
            .maybe(c.attachments.get(&a.name).filter(|_| replacing).map(|old| {
                div("on-file")
                    .child(el("p").class("hint").text("On file now:"))
                    .child(
                        el("pre")
                            .class("body")
                            .id(format!("on-file-{}", a.name))
                            .text(old),
                    )
            }))
            .child(
                el("textarea")
                    .id(&id)
                    .attr("name", &a.name)
                    .attr("rows", "10")
                    .attr("spellcheck", "false")
                    .text(if replacing {
                        String::new()
                    } else {
                        c.attachments.get(&a.name).cloned().unwrap_or_default()
                    }),
            ),
        );
    }
    f = f.child(button("attachments-submit", "Upload and continue"));
    let mut main = vec![
        h1(&p.title, &format!("Case {}. Uploads", c.id)),
        progress(p, c, "step-attachments"),
    ];
    if !errors.is_empty() {
        main.push(
            div("card error")
                .id("errors")
                .child(el("ul").each(errors, |(_, e)| el("li").text(e))),
        );
    }
    main.push(div("card").child(f));
    Shell { s, actor }.page("Uploads", "", main)
}

pub fn review(
    s: &AgencyState,
    actor: &str,
    c: &Case,
    p: &Program,
    tick: u64,
) -> Result<HttpResponse> {
    let mut rows = vec![];
    for pg in &p.pages {
        for f in &pg.fields {
            let v = c.answers.get(&f.name).cloned().unwrap_or_default();
            rows.push((
                f.label.clone(),
                if f.kind == "ssn" && v.len() > 4 {
                    format!("***-**-{}", &v[v.len() - 4..])
                } else {
                    v
                },
            ));
        }
    }
    for a in &p.attachments {
        rows.push((
            a.label.clone(),
            if c.attachments.contains_key(&a.name) {
                "Uploaded".into()
            } else {
                "Not uploaded".into()
            },
        ));
    }
    let computed = AgencyState::compute(p, &c.answers);
    let mut money_rows: Vec<(String, String)> = p
        .computed
        .iter()
        .map(|k| {
            (
                k.label.clone(),
                money(computed.get(&k.name).copied().unwrap_or(0)),
            )
        })
        .collect();
    let (fee, late) = s.fee(c, tick);
    money_rows.push(("Amount due now".into(), money(fee)));
    if late > 0 {
        money_rows.push(("Late filing penalty".into(), money(late)));
    }
    if fee + late > 0 && late > 0 {
        money_rows.push(("Total".into(), money(fee + late)));
    }
    let name = s.account(actor).map(|a| a.name.clone()).unwrap_or_default();
    let sign = form("sign", format!("/cases/{}/review", c.id), "post")
        .child(el("p").class("attest").text(format!(
            "Under penalty of perjury, I declare that I have examined this {} and, to the best of my knowledge and belief, it is true, correct and complete.",
            p.title.to_lowercase()
        )))
        .child(plain_field("signature", "signature", "Signature", "", &format!("Type your full name ({name}) to sign.")))
        .child(button("sign-submit", if fee + late > 0 { "Sign and continue to payment" } else { "Sign and submit" }));
    let mut main = vec![
        h1(&p.title, &format!("Case {}. Review and sign", c.id)),
        progress(p, c, "step-review"),
    ];
    if !c.period.is_empty() {
        main.push(
            div("notice")
                .id("period")
                .child(el("p").text(format!("Filing for {} ({})", c.period, c.record))),
        );
    }
    main.push(
        div("card")
            .id("summary")
            .child(el("h2").text("Your answers"))
            .child(kv(rows)),
    );
    main.push(
        div("card")
            .id("amounts")
            .child(el("h2").text("Amounts"))
            .child(kv(money_rows)),
    );
    main.push(div("card").child(sign));
    Shell { s, actor }.page("Review and sign", "", main)
}

pub fn pay(s: &AgencyState, actor: &str, c: &Case, p: &Program) -> Result<HttpResponse> {
    let amount = c.fee_cents + c.late_cents;
    let methods = AgencyState::methods(p);
    let mut main = vec![h1("Pay", &format!("Case {}. {}", c.id, p.title))];
    main.push(div("card").id("due-now").child(kv(vec![
            ("Amount".into(), money(amount)),
            (
                "Pay by".into(),
                methods
                    .iter()
                    .map(|m| {
                        if m == "card" {
                            "card"
                        } else {
                            "bank account (ACH debit)"
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" or "),
            ),
        ])));
    if methods.iter().any(|m| m == "card") {
        let conv = s.convenience(amount, "card");
        main.push(
            div("card").id("card-box").child(el("h2").text("Pay by card")).when(conv > 0, |n| {
                n.child(el("p").class("muted").id("card-fee").text(format!(
                    "Our card processor adds a {} convenience fee ({}.{:02}%), so the card is charged {}.",
                    money(conv),
                    s.card_fee_bps / 100,
                    s.card_fee_bps % 100,
                    money(amount + conv)
                )))
            }).child(
                form("pay-card", format!("/cases/{}/pay", c.id), "post")
                    .child(hidden("method", "card"))
                    .child(plain_field("card-name", "name", "Name on card", "", ""))
                    .child(plain_field("card-number", "card", "Card number", "", ""))
                    .child(div("row").child(plain_field("card-expiry", "expiry", "Expiry (MM/YY)", "", "")).child(plain_field("card-cvc", "cvc", "Security code", "", "")))
                    .child(button("card-submit", format!("Pay {}", money(amount + conv)))),
            ),
        );
    }
    if methods.iter().any(|m| m == "bank") {
        main.push(
            div("card")
                .id("bank-box")
                .child(el("h2").text("Pay from a bank account"))
                .child(
                    form("pay-bank", format!("/cases/{}/pay", c.id), "post")
                        .child(hidden("method", "bank"))
                        .child(plain_field("bank-name", "name", "Account holder", "", ""))
                        .child(plain_field(
                            "bank-routing",
                            "routing",
                            "Routing number",
                            "",
                            "Nine digits, at the bottom left of a check.",
                        ))
                        .child(plain_field(
                            "bank-account",
                            "account",
                            "Account number",
                            "",
                            "",
                        ))
                        .child(button(
                            "bank-submit",
                            format!("Authorize debit of {}", money(amount)),
                        )),
                ),
        );
    }
    Shell { s, actor }.page("Pay", "", main)
}

pub fn case(
    s: &AgencyState,
    actor: &str,
    c: &Case,
    p: &Program,
    tick: u64,
) -> Result<HttpResponse> {
    let mut main = vec![h1(&p.title, &format!("Case {}", c.id))];
    let mut rows = vec![("Status".to_owned(), status_label(&c.status))];
    if !c.confirmation.is_empty() {
        rows.push(("Confirmation number".into(), c.confirmation.clone()));
    }
    if c.submitted > 0 {
        rows.push(("Submitted".into(), cal::stamp(c.submitted)));
    }
    if !c.period.is_empty() {
        rows.push(("Period".into(), format!("{} ({})", c.period, c.record)));
    }
    if c.status == "in_review" && c.due > tick {
        rows.push(("Target decision date".into(), cal::date(c.due).long()));
    }
    if c.status == "corrections_required" {
        rows.push(("Respond by".into(), cal::date(c.response_due).long()));
    }
    if c.paid_cents > 0 {
        rows.push(("Paid".into(), money(c.paid_cents)));
    }
    main.push(
        div("card")
            .id("case-summary")
            .child(badge("case-status", &c.status))
            .child(kv(rows)),
    );
    if !c.issued.is_empty() {
        main.push(
            div("card good")
                .id("issued")
                .child(el("h2").text("Issued"))
                .child(link(
                    "issued-record",
                    format!("/records/{}", c.issued),
                    &c.issued,
                )),
        );
    }
    match c.status.as_str() {
        "draft" => {
            let next = (0..p.pages.len()).find(|i| !c.pages_done.contains(i));
            let target = match next {
                Some(i) => format!("/cases/{}/page/{}", c.id, i + 1),
                None if !p.attachments.is_empty()
                    && p.attachments
                        .iter()
                        .any(|a| a.required && !c.attachments.contains_key(&a.name)) =>
                {
                    format!("/cases/{}/attachments", c.id)
                }
                None if c.signed.is_empty() => format!("/cases/{}/review", c.id),
                None => format!("/cases/{}/pay", c.id),
            };
            main.push(div("card").child(link("continue", target, "Continue the application")));
        }
        "corrections_required" => {
            main.push(
                div("card warnbox")
                    .id("corrections")
                    .child(el("h2").text("The reviewer asked for corrections"))
                    .child(
                        el("ol")
                            .class("comments")
                            .each(c.reasons.iter().enumerate(), |(i, r)| {
                                el("li").id(format!("comment-{}", i + 1)).text(r)
                            }),
                    )
                    .child(
                        el("p")
                            .text("Change what is needed, then resubmit. There is no further fee."),
                    )
                    .child(
                        div("edit-links")
                            .each(p.pages.iter().enumerate(), |(i, pg)| {
                                link(
                                    &format!("edit-page-{}", i + 1),
                                    format!("/cases/{}/page/{}", c.id, i + 1),
                                    format!("Edit: {}", pg.title),
                                )
                            })
                            .when(!p.attachments.is_empty(), |n| {
                                n.child(link(
                                    "edit-attachments",
                                    format!("/cases/{}/attachments", c.id),
                                    "Replace uploads",
                                ))
                            }),
                    )
                    .child(
                        form("resubmit", format!("/cases/{}/resubmit", c.id), "post")
                            .child(button("resubmit-submit", "Resubmit for review")),
                    ),
            );
        }
        "rejected" => {
            main.push(
                div("card error")
                    .id("rejection")
                    .child(el("h2").text("Reasons"))
                    .child(el("ol").each(&c.reasons, |r| el("li").text(r))),
            );
        }
        _ => {}
    }
    main.push(
        div("card")
            .id("history")
            .child(el("h2").text("History"))
            .child(table(
                &["When", "Status", "By", "Note"],
                c.history
                    .iter()
                    .map(|e| {
                        vec![
                            el("span").text(cal::stamp(e.tick)),
                            el("span").text(status_label(&e.status)),
                            el("span").text(&e.by),
                            el("span").text(&e.note),
                        ]
                    })
                    .collect(),
            )),
    );
    let letters: Vec<_> = s
        .letters
        .values()
        .filter(|l| l.case == c.id && l.to == actor)
        .collect();
    if !letters.is_empty() {
        main.push(
            div("card")
                .id("case-letters")
                .child(el("h2").text("Letters"))
                .child(el("ul").class("list").each(letters, |l| {
                    el("li")
                        .child(link(
                            &format!("letter-{}", l.id),
                            format!("/letters/{}", l.id),
                            &l.subject,
                        ))
                        .child(span("muted").text(cal::date(l.mailed).long()))
                })),
        );
    }
    Shell { s, actor }.page(&format!("Case {}", c.id), "", main)
}

pub fn confirmation(s: &AgencyState, actor: &str, c: &Case, p: &Program) -> Result<HttpResponse> {
    let mut rows = vec![
        ("Case number".to_owned(), c.id.clone()),
        ("Confirmation number".into(), c.confirmation.clone()),
        ("Status".into(), status_label(&c.status)),
    ];
    if c.paid_cents > 0 {
        rows.push(("Paid".into(), money(c.paid_cents)));
    }
    if c.status == "in_review" {
        rows.push(("Target decision date".into(), cal::date(c.due).long()));
    }
    let mut card = div("card good")
        .id("confirmed")
        .child(el("h2").text("Received"))
        .child(
            el("p")
                .id("confirmation-number")
                .class("big")
                .text(&c.confirmation),
        )
        .child(el("p").id("case-number").text(format!("Case {}", c.id)))
        .child(badge("case-status", &c.status))
        .child(kv(rows));
    if !c.issued.is_empty() {
        card = card.child(el("p").child(span("").text("Issued: ")).child(link(
            "issued-number",
            format!("/records/{}", c.issued),
            &c.issued,
        )));
    }
    if c.status == "corrections_required" {
        card = card.child(el("p").child(link(
            "view-corrections",
            format!("/cases/{}", c.id),
            "See the corrections the reviewer asked for",
        )));
    }
    card = card.child(el("p").child(link(
        "view-case",
        format!("/cases/{}", c.id),
        "View the case",
    )));
    Shell { s, actor }.page(
        "Confirmation",
        "",
        vec![
            h1(&p.title, "Thank you. Keep your confirmation number."),
            card,
        ],
    )
}

pub fn record(s: &AgencyState, actor: &str, r: &Record, tick: u64) -> Result<HttpResponse> {
    let owner = r.owner == actor;
    let mut main = vec![h1(&r.name, &format!("{} {}", r.label, r.number))];
    let mut rows = vec![
        ("Number".to_owned(), r.number.clone()),
        ("Status".into(), status_label(&r.status)),
        ("Issued".into(), r.date().long()),
    ];
    if let Some(p) = s.programs.get(&r.program) {
        for f in p.pages.iter().flat_map(|pg| &pg.fields) {
            if let Some(v) = r
                .fields
                .get(&f.name)
                .filter(|v| !v.is_empty() && f.kind != "ssn")
            {
                rows.push((f.label.clone(), v.clone()));
            }
        }
    }
    main.push(
        div("card")
            .id("record")
            .child(el("p").id("record-number").class("big").text(&r.number))
            .child(badge("record-status", &r.status))
            .child(kv(rows)),
    );
    let mut obligations: Vec<_> = s
        .obligations
        .values()
        .filter(|o| o.record == r.number)
        .collect();
    obligations.sort_by_key(|o| (o.due, o.id.clone()));
    if !obligations.is_empty() {
        main.push(
            div("card")
                .id("filings")
                .child(el("h2").text("Filings"))
                .child(table(
                    &["Filing", "Period", "Due", "Status", ""],
                    obligations
                        .iter()
                        .map(|o| {
                            let title = s
                                .programs
                                .get(&o.program)
                                .map(|p| p.title.clone())
                                .unwrap_or_default();
                            vec![
                                el("span").text(title),
                                el("span").text(&o.label),
                                el("span").text(cal::date(o.due).long()),
                                badge(&format!("filing-status-{}", o.id), &o.status),
                                if o.status == "filed" {
                                    link(
                                        &format!("filed-{}", o.id),
                                        format!("/cases/{}", o.case),
                                        &o.case,
                                    )
                                } else {
                                    link(
                                        &format!("file-{}", o.id),
                                        href(
                                            &format!("/services/{}", o.program),
                                            &[("record", &r.number)],
                                        ),
                                        "File now",
                                    )
                                },
                            ]
                        })
                        .collect(),
                )),
        );
    }
    let specs = s
        .programs
        .get(&r.program)
        .and_then(|p| p.issue.as_ref())
        .map(|i| i.inspections.clone())
        .unwrap_or_default();
    if !specs.is_empty() {
        let done: Vec<_> = s
            .inspections
            .values()
            .filter(|i| i.record == r.number)
            .collect();
        let mut card = div("card")
            .id("inspections")
            .child(el("h2").text("Inspections"));
        if !done.is_empty() {
            card = card.child(table(
                &["Inspection", "Date", "Status", "Result"],
                done.iter()
                    .map(|i| {
                        vec![
                            el("span").text(&i.kind),
                            el("span").text(
                                cal::parse_date(&i.date)
                                    .map(|d| d.long())
                                    .unwrap_or_default(),
                            ),
                            badge(&format!("inspection-status-{}", i.id), &i.status),
                            el("span").text(&i.result),
                        ]
                    })
                    .collect(),
            ));
        }
        for (k, spec) in specs.iter().enumerate() {
            let slots = s.slots(&r.number, &spec.kind, tick);
            card = card.child(
                form(
                    &format!("inspect-{}", k + 1),
                    format!("/records/{}/inspections", r.number),
                    "post",
                )
                .child(el("h3").text(format!("Schedule: {}", spec.kind)))
                .child(hidden("kind", &spec.kind))
                .child(
                    el("p")
                        .class("hint")
                        .id(format!("slots-{}", k + 1))
                        .text(format!(
                            "Open dates: {}",
                            slots.iter().map(|d| d.us()).collect::<Vec<_>>().join(", ")
                        )),
                )
                .child(plain_field(
                    &format!("inspect-date-{}", k + 1),
                    "date",
                    "Inspection date",
                    "",
                    "MM/DD/YYYY, one of the open dates",
                ))
                .child(button(
                    &format!("inspect-submit-{}", k + 1),
                    "Request inspection",
                )),
            );
        }
        main.push(card);
    }
    if owner {
        main.push(
            div("card")
                .id("team")
                .child(el("h2").text("People authorised on this record"))
                .child(el("p").id("team-list").text(if r.team.is_empty() {
                    "Only you.".to_owned()
                } else {
                    r.team.join(", ")
                }))
                .child(
                    form("team-form", format!("/records/{}/team", r.number), "post")
                        .child(plain_field(
                            "team-member",
                            "member",
                            "Authorise a person (their user ID)",
                            "",
                            "An accountant, a bookkeeper or a contractor who files for you.",
                        ))
                        .child(button("team-submit", "Authorise")),
                ),
        );
    }
    Shell { s, actor }.page(&r.number, "", main)
}

pub fn letters(s: &AgencyState, actor: &str) -> Result<HttpResponse> {
    let mut ls: Vec<_> = s.letters.values().filter(|l| l.to == actor).collect();
    ls.sort_by_key(|l| std::cmp::Reverse((l.mailed, l.id.clone())));
    Shell { s, actor }.page(
        "Correspondence",
        "nav-letters",
        vec![
            h1("Correspondence", "Copies of the letters we mailed you."),
            div("card").child(if ls.is_empty() {
                el("p")
                    .class("empty")
                    .text("We have not mailed you anything.")
            } else {
                el("ul").class("list").id("letters").each(ls, |l| {
                    el("li")
                        .child(link(
                            &format!("letter-{}", l.id),
                            format!("/letters/{}", l.id),
                            &l.subject,
                        ))
                        .child(span("muted").text(format!("Mailed {}", cal::date(l.mailed).long())))
                })
            }),
        ],
    )
}

pub fn letter(s: &AgencyState, actor: &str, id: &str) -> Result<HttpResponse> {
    let sh = Shell { s, actor };
    let Some(l) = s.letters.get(id).filter(|l| l.to == actor) else {
        return sh.refused("There is no such letter on your account.", "/letters");
    };
    sh.page(
        &l.subject,
        "nav-letters",
        vec![letter_sheet(&s.name, &s.address, l)],
    )
}

pub fn letter_sheet(from: &str, return_address: &str, l: &crate::engine::Letter) -> Html {
    div("letter")
        .id("letter")
        .child(
            div("lh")
                .child(el("strong").text(from))
                .child(el("p").text(return_address)),
        )
        .child(
            el("p")
                .class("ldate")
                .id("letter-date")
                .text(cal::date(l.mailed).long()),
        )
        .child(
            el("p")
                .class("to")
                .text(format!("{}\n{}", l.name, l.address)),
        )
        .when(!l.case.is_empty() || !l.record.is_empty(), |n| {
            n.child(el("p").class("ref").id("letter-ref").text(format!(
                "Reference: {}",
                if l.case.is_empty() {
                    &l.record
                } else {
                    &l.case
                }
            )))
        })
        .child(el("h2").id("letter-subject").text(&l.subject))
        .child(el("pre").class("body").id("letter-body").text(&l.body))
}

pub fn status(s: &AgencyState, actor: &str, query: &str) -> Result<HttpResponse> {
    let mut main = vec![
        h1(
            "Check status",
            "Enter the case number from your confirmation.",
        ),
        div("card").child(
            form("status", "/status", "get")
                .child(plain_field("status-case", "case", "Case number", query, ""))
                .child(button("status-submit", "Check")),
        ),
    ];
    if !query.trim().is_empty() {
        main.push(
            match s.cases.get(query.trim()).filter(|c| c.status != "draft") {
                Some(c) => {
                    let p = s.programs.get(&c.program);
                    let mut rows = vec![
                        ("Case".to_owned(), c.id.clone()),
                        (
                            "Type".into(),
                            p.map(|p| p.title.clone()).unwrap_or_default(),
                        ),
                        ("Received".into(), cal::date(c.submitted).long()),
                        ("Status".into(), status_label(&c.status)),
                    ];
                    if c.status == "in_review" {
                        rows.push(("Target decision date".into(), cal::date(c.due).long()));
                    }
                    if !c.issued.is_empty() {
                        rows.push(("Issued".into(), c.issued.clone()));
                    }
                    div("card")
                        .id("status-result")
                        .child(badge("status-badge", &c.status))
                        .child(kv(rows))
                }
                None => div("card error")
                    .id("status-result")
                    .child(el("p").text(format!("We have no submitted case {}.", query.trim()))),
            },
        );
    }
    Shell { s, actor }.page("Check status", "nav-status", main)
}

pub fn search(s: &AgencyState, actor: &str, q: &str) -> Result<HttpResponse> {
    let mut main = vec![
        h1(&s.register, "Search the public register by name or number."),
        div("card").child(
            form("search", "/search", "get")
                .child(plain_field("search-q", "q", "Name or number", q, ""))
                .child(button("search-submit", "Search")),
        ),
    ];
    if !q.trim().is_empty() {
        let key = util::name_key(q);
        let public: Vec<&str> = s
            .programs
            .values()
            .filter_map(|p| p.issue.as_ref())
            .filter(|i| i.public)
            .map(|i| i.kind.as_str())
            .collect();
        let hits: Vec<&Record> = s
            .records
            .values()
            .filter(|r| public.contains(&r.kind.as_str()))
            .filter(|r| {
                util::same(&r.number, q)
                    || (!key.is_empty() && util::name_key(&r.name).contains(&key))
            })
            .collect();
        main.push(div("card").id("results").child(if hits.is_empty() {
            el("p").class("empty").text("No records match.")
        } else {
            table(
                &["Name", "Number", "Type", "Status", "Since"],
                hits.iter()
                    .map(|r| {
                        vec![
                            link(
                                &format!("result-{}", r.number),
                                format!("/register/{}", r.number),
                                &r.name,
                            ),
                            el("span").text(&r.number),
                            el("span").text(&r.label),
                            badge(&format!("result-status-{}", r.number), &r.status),
                            el("span").text(r.date().long()),
                        ]
                    })
                    .collect(),
            )
        }));
    }
    Shell { s, actor }.page(&s.register, "nav-search", main)
}

/// What the public register shows of a record: never the owner's private details.
pub fn public_record(s: &AgencyState, actor: &str, r: &Record) -> Result<HttpResponse> {
    let mut rows = vec![
        ("Number".to_owned(), r.number.clone()),
        ("Type".into(), r.label.clone()),
        ("Status".into(), status_label(&r.status)),
        ("Since".into(), r.date().long()),
    ];
    for (k, label) in [
        ("principal_address", "Principal office"),
        ("agent_name", "Registered agent"),
        ("agent_address", "Registered agent address"),
        ("management", "Management"),
    ] {
        if let Some(v) = r.fields.get(k) {
            rows.push((label.into(), v.clone()));
        }
    }
    Shell { s, actor }.page(
        &r.name,
        "nav-search",
        vec![
            h1(&r.name, &r.label),
            div("card")
                .id("public-record")
                .child(badge("public-status", &r.status))
                .child(kv(rows)),
        ],
    )
}

pub fn name_check(s: &AgencyState, actor: &str, name: &str) -> Result<HttpResponse> {
    let mut main = vec![
        h1(
            "Name availability",
            "A new business name must be distinguishable from every name on the register.",
        ),
        div("card").child(
            form("name-check", "/name-check", "get")
                .child(plain_field("name-q", "name", "Proposed name", name, ""))
                .child(button("name-submit", "Check")),
        ),
    ];
    if !name.trim().is_empty() {
        main.push(match s.name_free(name) {
            Some(r) => div("card error").id("name-result").child(el("p").id("name-verdict").text(format!(
                "Not available. \"{}\" cannot be told apart from {} ({}, {}).",
                name.trim(),
                r.name,
                r.number,
                status_label(&r.status)
            ))),
            None => div("card good").id("name-result").child(el("p").id("name-verdict").text(format!(
                "Available. \"{}\" is distinguishable from every name on the register. Availability is not a reservation: file to secure it.",
                name.trim()
            ))),
        });
    }
    Shell { s, actor }.page("Name availability", "nav-search", main)
}

pub fn staff(s: &AgencyState, actor: &str) -> Result<HttpResponse> {
    let mut queue: Vec<&Case> = s
        .cases
        .values()
        .filter(|c| matches!(c.status.as_str(), "in_review" | "verifying"))
        .collect();
    queue.sort_by_key(|c| (c.due, c.id.clone()));
    let insp: Vec<_> = s
        .inspections
        .values()
        .filter(|i| i.status == "scheduled")
        .collect();
    Shell { s, actor }.page(
        "Staff",
        "nav-staff",
        vec![
            h1("Review queue", &format!("{} case(s) waiting", queue.len())),
            div("card").id("queue").child(table(
                &["Case", "Service", "Applicant", "Received", "Target"],
                queue
                    .iter()
                    .map(|c| {
                        vec![
                            link(
                                &format!("staff-case-{}", c.id),
                                format!("/staff/cases/{}", c.id),
                                &c.id,
                            ),
                            el("span").text(
                                s.programs
                                    .get(&c.program)
                                    .map(|p| p.title.clone())
                                    .unwrap_or_default(),
                            ),
                            el("span").text(
                                s.account(&c.actor)
                                    .map(|a| a.name.clone())
                                    .unwrap_or_default(),
                            ),
                            el("span").text(cal::date(c.submitted).long()),
                            el("span").text(cal::date(c.due).long()),
                        ]
                    })
                    .collect(),
            )),
            div("card")
                .id("staff-inspections")
                .child(el("h2").text("Inspections scheduled"))
                .child(table(
                    &["Permit", "Inspection", "Date", ""],
                    insp.iter()
                        .map(|i| {
                            vec![
                                el("span").text(&i.record),
                                el("span").text(&i.kind),
                                el("span").text(&i.date),
                                div("inline-forms")
                                    .child(
                                        form(
                                            &format!("pass-{}", i.id),
                                            format!("/staff/inspections/{}", i.id),
                                            "post",
                                        )
                                        .child(hidden("result", "pass"))
                                        .child(button(&format!("pass-submit-{}", i.id), "Pass")),
                                    )
                                    .child(
                                        form(
                                            &format!("fail-{}", i.id),
                                            format!("/staff/inspections/{}", i.id),
                                            "post",
                                        )
                                        .child(hidden("result", "fail"))
                                        .child(
                                            button(&format!("fail-submit-{}", i.id), "Fail")
                                                .class("quiet"),
                                        ),
                                    ),
                            ]
                        })
                        .collect(),
                )),
        ],
    )
}

pub fn staff_case(s: &AgencyState, actor: &str, c: &Case, p: &Program) -> Result<HttpResponse> {
    let mut rows: Vec<(String, String)> = vec![];
    for f in p.pages.iter().flat_map(|pg| &pg.fields) {
        rows.push((
            f.label.clone(),
            c.answers.get(&f.name).cloned().unwrap_or_default(),
        ));
    }
    let findings = s.findings(c);
    let decide = |id: &str, decision: &str, label: &str| {
        form(id, format!("/staff/cases/{}", c.id), "post")
            .child(hidden("decision", decision))
            .child(button(&format!("{id}-submit"), label))
    };
    let mut main = vec![
        h1(&format!("Case {}", c.id), &p.title),
        div("card")
            .id("staff-answers")
            .child(badge("case-status", &c.status))
            .child(kv(rows)),
    ];
    for (name, text) in &c.attachments {
        main.push(
            div("card").child(el("h2").text(name)).child(
                el("pre")
                    .class("body")
                    .id(format!("sheet-{name}"))
                    .text(text),
            ),
        );
    }
    main.push(
        div("card")
            .id("findings")
            .child(el("h2").text("Automated plan check"))
            .child(if findings.is_empty() {
                el("p").text("No problems found.")
            } else {
                el("ol").each(&findings, |(o, r)| el("li").text(format!("[{o}] {r}")))
            }),
    );
    main.push(
        div("card")
            .id("decide")
            .child(el("h2").text("Decision"))
            .child(decide("approve", "approve", "Approve"))
            .child(
                form("request", format!("/staff/cases/{}", c.id), "post")
                    .child(hidden("decision", "corrections"))
                    .child(
                        div("field")
                            .child(label("request-comment", "Corrections (one per line)"))
                            .child(
                                el("textarea")
                                    .id("request-comment")
                                    .attr("name", "comment")
                                    .attr("rows", "4")
                                    .text(""),
                            ),
                    )
                    .child(button("request-submit", "Request corrections")),
            )
            .child(
                form("deny", format!("/staff/cases/{}", c.id), "post")
                    .child(hidden("decision", "reject"))
                    .child(
                        div("field")
                            .child(label("deny-comment", "Reasons for rejection"))
                            .child(
                                el("textarea")
                                    .id("deny-comment")
                                    .attr("name", "comment")
                                    .attr("rows", "3")
                                    .text(""),
                            ),
                    )
                    .child(button("deny-submit", "Reject")),
            ),
    );
    Shell { s, actor }.page(&format!("Case {}", c.id), "nav-staff", main)
}
