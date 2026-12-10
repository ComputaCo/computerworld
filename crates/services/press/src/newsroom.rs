//! A newsroom's CMS and the edge cache in front of its site, for a publication whose seed
//! carries a `newsroom` key.
//!
//! **The desk.** A story moves the way a newsroom moves it: a reporter files a draft and
//! submits it; an editor edits (every save is a revision with its author), sends it back
//! with a note or approves it; a story whose words the standards desk flags (`legal_terms`:
//! "alleged", "fraud", "lawsuit" …) or that its editor sends to legal waits for a lawyer
//! to clear it or hold it; then an editor publishes. Publishing writes the story into the
//! publication's `articles`, where readers find it. A published story is corrected, not
//! silently rewritten: the editor states the correction, which is printed under the story
//! with its date, and the text changes in a new revision. Only staff (`staff`: user ->
//! `reporter`, `editor` or `legal`) see the desk, and each role may do only its part.
//!
//! **The edge.** Readers are served from a cache: the first read of a page stores the
//! story as it stands, and every read within the TTL gets that copy (`x-cache: HIT`, an
//! `age` header). A correction therefore reaches readers when the cached copy expires or
//! when someone purges it from the CDN page — which is why the correction checklist ends
//! with a purge.
//!
//! Element ids: `nav-desk`, `nav-cdn`; on `/cms` the `new-story` form (`story-title`,
//! `story-section`, `story-dek`, `story-body`, `story-submit`) and `story-<id>` links;
//! on a story `story-status`, `edit` (`edit-title`, `edit-dek`, `edit-body`,
//! `edit-note`, `edit-submit`), the one-button forms `submit-for-edit`, `approve`,
//! `send-to-legal`, `send-back`, `legal-clear`, `legal-hold`, `publish` (each pressed by
//! `<id>-submit`; `legal-clear`, `legal-hold` and the editor's first `send-back` take a
//! `<id>-note`), `correct` (`correct-text`,
//! `correct-find`, `correct-replace`, `correct-submit`; an API client may send the
//! whole `body` instead), `revision-<n>`, `history-<n>`, `public-link`; on
//! `/cms/cdn` `cdn-entry-<n>` rows and `purge` (`purge-path`, `purge-submit`).
use cw_protocol::{HttpRequest, HttpResponse, PageTheme, Result};
use cw_service_common as web;
use cw_service_common::civil;
use cw_service_common::desk::{self, area, badge, field, field_hint, head, Shell};
use cw_service_common::html::{button, div, el, form, link, span, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Newsroom {
    /// user -> `reporter`, `editor` or `legal`.
    pub staff: BTreeMap<String, String>,
    pub legal_terms: Vec<String>,
    pub stories: BTreeMap<String, Story>,
    pub cdn: Cdn,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Story {
    pub id: String,
    pub section: String,
    pub title: String,
    pub dek: String,
    pub body: String,
    pub author: String,
    pub byline: String,
    /// `draft`, `editing`, `legal`, `ready` or `published`.
    pub status: String,
    pub legal_required: bool,
    pub legal_cleared_by: String,
    pub revisions: Vec<Revision>,
    pub history: Vec<Entry>,
    pub published_at: u64,
    pub corrections: Vec<Correction>,
    pub created: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Revision {
    pub n: u64,
    pub by: String,
    pub tick: u64,
    pub title: String,
    pub dek: String,
    pub body: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Entry {
    pub tick: u64,
    pub by: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Correction {
    pub tick: u64,
    pub by: String,
    pub text: String,
    pub revision: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Cdn {
    pub ttl_us: u64,
    /// Path -> the cached copy.
    pub entries: BTreeMap<String, Cached>,
    pub purges: Vec<Purge>,
}
impl Default for Cdn {
    fn default() -> Self {
        Cdn {
            ttl_us: civil::HOUR_US,
            entries: BTreeMap::new(),
            purges: vec![],
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Cached {
    pub article: String,
    /// The story as it stood when cached.
    pub copy: Value,
    pub cached_at: u64,
    pub hits: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Purge {
    pub tick: u64,
    pub by: String,
    pub path: String,
    pub removed: u64,
}

pub fn load(state: &Value) -> Option<Newsroom> {
    state
        .get("newsroom")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
}
fn save(state: &mut Value, n: &Newsroom) -> Result<()> {
    state["newsroom"] = serde_json::to_value(n)?;
    Ok(())
}

fn paragraphs(body: &str) -> Vec<String> {
    body.replace("\r\n", "\n")
        .split("\n\n")
        .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|p| !p.is_empty())
        .collect()
}

impl Newsroom {
    fn role(&self, actor: &str) -> &str {
        self.staff.get(actor).map(String::as_str).unwrap_or("")
    }
    fn need(&self, actor: &str, roles: &[&str], what: &str) -> std::result::Result<(), String> {
        if roles.contains(&self.role(actor)) {
            Ok(())
        } else {
            Err(format!("only {} can {what}", roles.join(" or ")))
        }
    }
    fn flagged(&self, s: &Story) -> Vec<String> {
        let hay = format!("{} {} {}", s.title, s.dek, s.body).to_lowercase();
        self.legal_terms
            .iter()
            .filter(|t| hay.contains(&t.to_lowercase()))
            .cloned()
            .collect()
    }
    fn revise(s: &mut Story, actor: &str, tick: u64) {
        let n = s.revisions.len() as u64 + 1;
        s.revisions.push(Revision {
            n,
            by: actor.to_owned(),
            tick,
            title: s.title.clone(),
            dek: s.dek.clone(),
            body: s.body.clone(),
        });
    }
    fn note(s: &mut Story, actor: &str, tick: u64, text: String) {
        s.history.push(Entry {
            tick,
            by: actor.to_owned(),
            text,
        });
    }
    pub fn file(
        &mut self,
        actor: &str,
        form: &Value,
        sections: &[String],
        tick: u64,
    ) -> std::result::Result<String, String> {
        self.need(actor, &["reporter", "editor"], "file a story")?;
        let t = |k: &str| web::text(form, k).trim().to_owned();
        let title = t("title");
        if title.is_empty() {
            return Err("a story needs a headline".into());
        }
        let section = t("section");
        if !sections.is_empty() && !sections.contains(&section) {
            return Err(format!(
                "{section:?} is not a section; use one of {}",
                sections.join(", ")
            ));
        }
        let mut id = desk::slug(&title);
        if id.is_empty() {
            id = "story".into();
        }
        let base = id.clone();
        let mut n = 2;
        while self.stories.contains_key(&id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        let mut s = Story {
            id: id.clone(),
            section,
            title,
            dek: t("dek"),
            body: web::text(form, "body"),
            author: actor.to_owned(),
            byline: match t("byline") {
                b if b.is_empty() => actor.to_owned(),
                b => b,
            },
            status: "draft".into(),
            created: tick,
            ..Story::default()
        };
        Self::revise(&mut s, actor, tick);
        Self::note(&mut s, actor, tick, "Filed a draft.".into());
        self.stories.insert(id.clone(), s);
        Ok(id)
    }
    fn story(&mut self, id: &str) -> std::result::Result<&mut Story, String> {
        self.stories
            .get_mut(id)
            .ok_or_else(|| format!("there is no story {id}"))
    }
    pub fn act(
        &mut self,
        state: &mut Value,
        actor: &str,
        id: &str,
        action: &str,
        form: &Value,
        tick: u64,
    ) -> std::result::Result<(), String> {
        let role = self.role(actor).to_owned();
        if role.is_empty() {
            return Err("only newsroom staff can work on stories".into());
        }
        let note = web::text(form, "note").trim().to_owned();
        let status = self.story(id)?.status.clone();
        match action {
            "edit" => {
                if status == "published" {
                    return Err("a published story is changed by a correction".into());
                }
                let s = self.story(id)?;
                if role == "reporter" && (s.author != actor || status != "draft") {
                    return Err("a reporter edits only their own draft".into());
                }
                let t = |k: &str| form.get(k).and_then(Value::as_str).map(str::to_owned);
                if let Some(v) = t("title") {
                    if v.trim().is_empty() {
                        return Err("a story needs a headline".into());
                    }
                    s.title = v.trim().to_owned();
                }
                if let Some(v) = t("dek") {
                    s.dek = v.trim().to_owned();
                }
                if let Some(v) = t("body") {
                    s.body = v.replace("\r\n", "\n");
                }
                Self::revise(s, actor, tick);
                let n = s.revisions.len();
                Self::note(
                    s,
                    actor,
                    tick,
                    if note.is_empty() {
                        format!("Saved revision {n}.")
                    } else {
                        format!("Saved revision {n}: {note}")
                    },
                );
            }
            "submit" => {
                let s = self.story(id)?;
                if status != "draft" {
                    return Err(format!("the story is {status}, not a draft"));
                }
                if role == "reporter" && s.author != actor {
                    return Err("a reporter submits only their own story".into());
                }
                s.status = "editing".into();
                Self::note(s, actor, tick, "Submitted to the desk.".into());
            }
            "approve" | "send-to-legal" => {
                self.need(actor, &["editor"], "approve a story")?;
                if status != "editing" {
                    return Err(format!(
                        "the story is {status}; only a story on the desk can be approved"
                    ));
                }
                let flags = self.flagged(&self.stories[id]);
                let s = self.story(id)?;
                if action == "send-to-legal" || !flags.is_empty() {
                    s.legal_required = true;
                    s.status = "legal".into();
                    Self::note(
                        s,
                        actor,
                        tick,
                        if flags.is_empty() {
                            "Approved; sent to legal.".into()
                        } else {
                            format!("Approved; sent to legal for: {}.", flags.join(", "))
                        },
                    );
                } else {
                    s.status = "ready".into();
                    Self::note(s, actor, tick, "Approved for publication.".into());
                }
            }
            "send-back" => {
                self.need(actor, &["editor"], "send a story back")?;
                if !matches!(status.as_str(), "editing" | "ready") {
                    return Err(format!("the story is {status}"));
                }
                let s = self.story(id)?;
                s.status = "draft".into();
                Self::note(s, actor, tick, format!("Sent back to the reporter: {note}"));
            }
            "legal-clear" | "legal-hold" => {
                self.need(actor, &["legal"], "clear or hold a story for legal")?;
                if status != "legal" {
                    return Err(format!("the story is {status}, not waiting for legal"));
                }
                if note.chars().count() < 5 {
                    return Err("legal's decision needs a note".into());
                }
                let s = self.story(id)?;
                if action == "legal-clear" {
                    s.status = "ready".into();
                    s.legal_cleared_by = actor.to_owned();
                    Self::note(s, actor, tick, format!("Cleared by legal: {note}"));
                } else {
                    s.status = "draft".into();
                    Self::note(s, actor, tick, format!("Held by legal: {note}"));
                }
            }
            "publish" => {
                self.need(actor, &["editor"], "publish")?;
                if status != "ready" {
                    return Err(format!(
                        "the story is {status}; it must be approved{} first",
                        if self.stories[id].legal_required {
                            " and cleared by legal"
                        } else {
                            ""
                        }
                    ));
                }
                let s = self.story(id)?;
                s.status = "published".into();
                s.published_at = tick;
                Self::note(s, actor, tick, "Published.".into());
                let s = s.clone();
                write_article(state, &s, tick);
            }
            "correct" => {
                self.need(actor, &["editor"], "correct a published story")?;
                if status != "published" {
                    return Err("only a published story takes a correction".into());
                }
                let text = web::text(form, "text").trim().to_owned();
                if text.chars().count() < 10 {
                    return Err("state the correction in a sentence".into());
                }
                let s = self.story(id)?;
                if let Some(body) = form.get("body").and_then(Value::as_str) {
                    if !body.trim().is_empty() {
                        s.body = body.replace("\r\n", "\n");
                    }
                }
                // The desk's correction tool: the words as printed, and what they become.
                let find = web::text(form, "find");
                if !find.trim().is_empty() {
                    if !s.body.contains(find.as_str()) {
                        return Err(format!("the story does not say {find:?}"));
                    }
                    s.body = s
                        .body
                        .replacen(find.as_str(), &web::text(form, "replace"), 1);
                }
                Self::revise(s, actor, tick);
                let revision = s.revisions.len() as u64;
                s.corrections.push(Correction {
                    tick,
                    by: actor.to_owned(),
                    text: text.clone(),
                    revision,
                });
                Self::note(s, actor, tick, format!("Correction appended: {text}"));
                let s = s.clone();
                write_article(state, &s, tick);
            }
            _ => return Err(format!("{action:?} is not something the desk does")),
        }
        Ok(())
    }
    pub fn purge(
        &mut self,
        actor: &str,
        path: &str,
        tick: u64,
    ) -> std::result::Result<u64, String> {
        self.need(actor, &["editor", "legal"], "purge the cache")?;
        let path = path.trim();
        if !path.starts_with('/') {
            return Err("purge a path, starting with /".into());
        }
        let before = self.cdn.entries.len();
        if path.ends_with('*') {
            let prefix = path.trim_end_matches('*');
            self.cdn.entries.retain(|k, _| !k.starts_with(prefix));
        } else {
            self.cdn.entries.remove(path);
        }
        let removed = (before - self.cdn.entries.len()) as u64;
        self.cdn.purges.push(Purge {
            tick,
            by: actor.to_owned(),
            path: path.to_owned(),
            removed,
        });
        Ok(removed)
    }
}

/// The story as the publication's reader pages read it.
fn write_article(state: &mut Value, s: &Story, tick: u64) {
    let words = s.body.split_whitespace().count() as u64;
    let corrections: Vec<Value> = s
        .corrections
        .iter()
        .map(|c| json!({"date": civil::civil(c.tick).date(), "text": c.text}))
        .collect();
    let existing = state["articles"].get(&s.id).cloned().unwrap_or(Value::Null);
    let date = civil::civil(s.published_at);
    let article = json!({
        "id": s.id, "section": s.section, "year": date.year.to_string(),
        "title": s.title, "dek": s.dek, "byline": s.byline,
        "date": date.date(), "tick": s.published_at, "read_minutes": words.div_ceil(230).max(1),
        "body": paragraphs(&s.body),
        "links": existing.get("links").cloned().unwrap_or(json!([])),
        "tags": existing.get("tags").cloned().unwrap_or(json!([s.section])),
        "comments": existing.get("comments").cloned().unwrap_or(json!([])),
        "corrections": corrections,
        "revision": s.revisions.len(),
        "updated_tick": tick,
    });
    let obj = state.as_object_mut().expect("state is an object");
    obj.entry("articles").or_insert_with(|| json!({}))[&s.id] = article;
}

/// The edge: whether a reader's request is for a cached page, and the state to render it
/// from. Returns the state to render (the cached copy swapped in) and the cache headers.
pub fn edge(
    state: &mut Value,
    path: &str,
    article: Option<&str>,
    tick: u64,
) -> Option<(Value, Vec<(String, String)>)> {
    let mut n = load(state)?;
    let id = article?;
    let current = state["articles"].get(id)?.clone();
    let ttl = n.cdn.ttl_us;
    let (copy, headers) = match n.cdn.entries.get_mut(path) {
        Some(e) if tick < e.cached_at + ttl => {
            e.hits += 1;
            (
                e.copy.clone(),
                vec![
                    ("x-cache".to_owned(), "HIT".to_owned()),
                    (
                        "age".to_owned(),
                        ((tick - e.cached_at) / 1_000_000).to_string(),
                    ),
                ],
            )
        }
        _ => {
            n.cdn.entries.insert(
                path.to_owned(),
                Cached {
                    article: id.to_owned(),
                    copy: current.clone(),
                    cached_at: tick,
                    hits: 0,
                },
            );
            (current, vec![("x-cache".to_owned(), "MISS".to_owned())])
        }
    };
    save(state, &n).ok()?;
    let mut view = state.clone();
    view["articles"][id] = copy;
    Some((view, headers))
}

// ---------------------------------------------------------------------------------
// The desk's pages.

static THEME: std::sync::OnceLock<PageTheme> = std::sync::OnceLock::new();

fn shell<'a>(state: &'a Value, actor: &'a str) -> Shell<'a> {
    Shell {
        brand: state
            .get("brand")
            .and_then(Value::as_str)
            .unwrap_or("Newsroom"),
        mark: "N",
        skin: "cms",
        theme: THEME.get_or_init(|| PageTheme {
            accent: Some("#1f4e79".into()),
            ..PageTheme::default()
        }),
        actor,
        nav: vec![
            ("nav-desk", "/cms".into(), "Stories"),
            ("nav-cdn", "/cms/cdn".into(), "CDN"),
        ],
    }
}

fn tone(status: &str) -> &'static str {
    match status {
        "published" => "good",
        "legal" | "editing" => "warn",
        _ => "",
    }
}

fn one(id: &str, action: &str, label: &str, note: bool) -> Html {
    form(id, action, "post")
        .class("inline")
        .when(note, |f| {
            f.child(field(&format!("{id}-note"), "note", "Note", ""))
        })
        .child(button(&format!("{id}-submit"), label))
}

fn desk_page(
    state: &Value,
    n: &Newsroom,
    actor: &str,
    sections: &[String],
) -> Result<HttpResponse> {
    let mut stories: Vec<&Story> = n.stories.values().collect();
    stories.sort_by(|a, b| b.created.cmp(&a.created).then(a.id.cmp(&b.id)));
    let table = if stories.is_empty() {
        el("p")
            .id("stories-empty")
            .class("empty")
            .text("No stories yet.")
    } else {
        el("table")
            .id("stories")
            .child(
                el("tr")
                    .child(el("th").text("Story"))
                    .child(el("th").text("Section"))
                    .child(el("th").text("By"))
                    .child(el("th").text("Status")),
            )
            .each(stories, |s| {
                el("tr")
                    .child(el("td").child(link(
                        &format!("story-{}", s.id),
                        format!("/cms/stories/{}", s.id),
                        s.title.as_str(),
                    )))
                    .child(el("td").text(s.section.as_str()))
                    .child(el("td").text(s.byline.as_str()))
                    .child(el("td").child(badge(
                        &format!("story-{}-status", s.id),
                        tone(&s.status),
                        s.status.as_str(),
                    )))
            })
    };
    shell(state, actor).page(
        "Stories",
        "nav-desk",
        vec![
            head(
                "Stories",
                &format!("Signed in as {} ({})", actor, n.role(actor)),
            ),
            div("card").child(table),
            div("card").child(el("h2").text("File a story")).child(
                form("new-story", "/cms/stories", "post")
                    .child(field("story-title", "title", "Headline", ""))
                    .child(field_hint(
                        "story-section",
                        "section",
                        "Section",
                        "",
                        &format!("One of: {}", sections.join(", ")),
                    ))
                    .child(field("story-dek", "dek", "Dek", ""))
                    .child(area(
                        "story-body",
                        "body",
                        "Story (blank lines between paragraphs)",
                        "",
                        10,
                    ))
                    .child(button("story-submit", "Save draft")),
            ),
        ],
    )
}

fn story_page(
    state: &Value,
    n: &Newsroom,
    actor: &str,
    s: &Story,
    path: &str,
) -> Result<HttpResponse> {
    let base = format!("/cms/stories/{}", s.id);
    let role = n.role(actor);
    let mut main = vec![
        head(
            &s.title,
            &format!(
                "{} · by {} · {} revisions",
                s.section,
                s.byline,
                s.revisions.len()
            ),
        ),
        div("card").child(
            el("p")
                .child(span("muted").text("Status: "))
                .child(badge("story-status", tone(&s.status), s.status.as_str()))
                .when(s.legal_required, |p| {
                    p.child(span("muted").text(if s.legal_cleared_by.is_empty() {
                        " · legal review required".to_owned()
                    } else {
                        format!(" · cleared by {}", s.legal_cleared_by)
                    }))
                }),
        ),
    ];
    let flags = n.flagged(s);
    if !flags.is_empty() && s.status != "published" {
        main.push(div("notice warn").id("legal-flags").text(format!(
            "Standards flags: {} — publication needs legal clearance.",
            flags.join(", ")
        )));
    }
    let mut actions = div("actions").id("actions");
    match (s.status.as_str(), role) {
        ("draft", _) => {
            actions = actions.child(one(
                "submit-for-edit",
                &format!("{base}/submit"),
                "Submit to the desk",
                false,
            ))
        }
        ("editing", "editor") => {
            actions = actions
                .child(one("approve", &format!("{base}/approve"), "Approve", false))
                .child(one(
                    "send-to-legal",
                    &format!("{base}/send-to-legal"),
                    "Send to legal",
                    false,
                ))
                .child(one(
                    "send-back",
                    &format!("{base}/send-back"),
                    "Send back",
                    true,
                ))
        }
        ("legal", "legal") => {
            actions = actions
                .child(one(
                    "legal-clear",
                    &format!("{base}/legal-clear"),
                    "Clear for publication",
                    true,
                ))
                .child(one(
                    "legal-hold",
                    &format!("{base}/legal-hold"),
                    "Hold",
                    true,
                ))
        }
        ("ready", "editor") => {
            actions = actions
                .child(one("publish", &format!("{base}/publish"), "Publish", false))
                .child(one(
                    "send-back",
                    &format!("{base}/send-back"),
                    "Send back",
                    false,
                ))
        }
        _ => {}
    }
    main.push(div("card").child(el("h2").text("Workflow")).child(actions));
    if s.status == "published" {
        main.push(
            div("card")
                .child(el("h2").text("Correction"))
                .child(el("p").child(link("public-link", path.to_owned(), path.to_owned())))
                .child(
                    form("correct", format!("{base}/correct"), "post")
                        .child(area(
                            "correct-text",
                            "text",
                            "Correction notice (printed under the story)",
                            "",
                            2,
                        ))
                        .child(area("correct-find", "find", "Text as published", "", 2))
                        .child(area("correct-replace", "replace", "Corrected text", "", 2))
                        .child(button("correct-submit", "Publish correction")),
                ),
        );
    } else {
        main.push(
            div("card").child(el("h2").text("Edit")).child(
                form("edit", format!("{base}/edit"), "post")
                    .child(field("edit-title", "title", "Headline", &s.title))
                    .child(field("edit-dek", "dek", "Dek", &s.dek))
                    .child(area("edit-body", "body", "Story", &s.body, 10))
                    .child(field("edit-note", "note", "Note for the history", ""))
                    .child(button("edit-submit", "Save revision")),
            ),
        );
    }
    main.push(
        div("card")
            .child(el("h2").text("History"))
            .child(
                el("ul")
                    .class("list")
                    .each(s.history.iter().enumerate(), |(i, h)| {
                        el("li")
                            .id(format!("history-{i}"))
                            .child(span("").text(format!("{}: {}", h.by, h.text)))
                            .child(span("muted").text(civil::civil(h.tick).stamp()))
                    }),
            ),
    );
    main.push(
        div("card")
            .child(el("h2").text("Revisions"))
            .child(el("ul").class("list").each(s.revisions.iter(), |r| {
                el("li")
                    .id(format!("revision-{}", r.n))
                    .child(span("").text(format!("Revision {} by {}: {}", r.n, r.by, r.title)))
                    .child(span("muted").text(format!(
                        "{} words · {}",
                        r.body.split_whitespace().count(),
                        civil::civil(r.tick).stamp()
                    )))
            })),
    );
    shell(state, actor).page(&s.title, "nav-desk", main)
}

fn cdn_page(state: &Value, n: &Newsroom, actor: &str, tick: u64) -> Result<HttpResponse> {
    let rows = el("table")
        .id("cdn")
        .child(
            el("tr")
                .child(el("th").text("Path"))
                .child(el("th").text("Cached"))
                .child(el("th").class("num").text("Hits"))
                .child(el("th").text("Expires")),
        )
        .each(n.cdn.entries.iter().enumerate(), |(i, (p, e))| {
            el("tr")
                .id(format!("cdn-entry-{i}"))
                .child(el("td").class("mono").text(p.as_str()))
                .child(el("td").text(format!(
                    "{} (revision {})",
                    civil::civil(e.cached_at).stamp(),
                    e.copy.get("revision").and_then(Value::as_u64).unwrap_or(0)
                )))
                .child(el("td").class("num").text(e.hits.to_string()))
                .child(el("td").text(if e.cached_at + n.cdn.ttl_us <= tick {
                    "expired".to_owned()
                } else {
                    civil::civil(e.cached_at + n.cdn.ttl_us).stamp()
                }))
        });
    shell(state, actor).page(
        "CDN",
        "nav-cdn",
        vec![
            head(
                "Edge cache",
                &format!(
                    "Pages are cached for {} minutes",
                    n.cdn.ttl_us / civil::MINUTE_US
                ),
            ),
            div("card").child(rows),
            div("card").child(el("h2").text("Purge")).child(
                form("purge", "/cms/cdn/purge", "post")
                    .child(field_hint(
                        "purge-path",
                        "path",
                        "Path",
                        "",
                        "A page's path, or a prefix ending in *",
                    ))
                    .child(button("purge-submit", "Purge")),
            ),
            div("card").child(el("h2").text("Purge log")).child(
                el("ul").class("list").id("purges").each(
                    n.cdn.purges.iter().enumerate(),
                    |(i, p)| {
                        el("li").id(format!("purge-{i}")).text(format!(
                            "{} purged {} ({} removed) · {}",
                            p.by,
                            p.path,
                            p.removed,
                            civil::civil(p.tick).stamp()
                        ))
                    },
                ),
            ),
        ],
    )
}

pub fn owns(path: &str) -> bool {
    path == "/cms" || path.starts_with("/cms/")
}

/// The desk over HTTP. `href` gives a story's public path.
pub fn route(
    state: &mut Value,
    actor: &str,
    tick: u64,
    r: &HttpRequest,
    sections: &[String],
    href: &dyn Fn(&Value, &str) -> String,
) -> Result<HttpResponse> {
    let Some(mut n) = load(state) else {
        return web::error(404, "this publication has no newsroom");
    };
    let path = web::path(r);
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    if n.role(actor).is_empty() {
        let mut page = shell(state, actor).refused("The CMS is for newsroom staff.", "/")?;
        page.status = 403;
        return Ok(page);
    }
    if r.method == "GET" {
        return match parts.as_slice() {
            ["cms"] => desk_page(state, &n, actor, sections),
            ["cms", "cdn"] => cdn_page(state, &n, actor, tick),
            ["cms", "stories", id] => match n.stories.get(*id) {
                Some(s) => story_page(state, &n, actor, s, &href(state, id)),
                None => web::error(404, "no such story"),
            },
            ["cms", "api", "stories", id] => match n.stories.get(*id) {
                Some(s) => HttpResponse::json(200, s),
                None => web::error(404, "no such story"),
            },
            _ => web::error(404, "route not found"),
        };
    }
    if r.method != "POST" {
        return web::error(405, "method not allowed");
    }
    let form = web::body(r)?;
    let outcome: std::result::Result<String, String> = match parts.as_slice() {
        ["cms", "stories"] => n
            .file(actor, &form, sections, tick)
            .map(|id| format!("/cms/stories/{id}")),
        ["cms", "stories", id, action] => n
            .act(state, actor, id, action, &form, tick)
            .map(|_| format!("/cms/stories/{id}")),
        ["cms", "cdn", "purge"] => n
            .purge(actor, &web::text(&form, "path"), tick)
            .map(|_| "/cms/cdn".to_owned()),
        _ => return web::error(404, "route not found"),
    };
    match outcome {
        Ok(next) => {
            save(state, &n)?;
            if desk::submitted(r) {
                Ok(desk::see_other(&next))
            } else {
                HttpResponse::json(200, &json!({"ok": true, "next": next}))
            }
        }
        Err(e) => desk::refuse(
            &shell(state, actor),
            r,
            &e,
            &path
                .rsplit_once('/')
                .map(|(p, _)| p.to_owned())
                .unwrap_or_else(|| "/cms".into()),
        ),
    }
}

#[cfg(test)]
mod tests {
    use crate::PressService;
    use cw_protocol::{HttpRequest, HttpResponse};
    use cw_sdk::{Service, ServiceContext};
    use cw_service_common::civil::{HOUR_US, MINUTE_US};
    use cw_service_common::html::validate_strict;
    use serde_json::{json, Value};

    fn ctx(actor: &str, tick: u64) -> ServiceContext {
        ServiceContext {
            actor: actor.into(),
            source: "m".into(),
            tick,
            seed: 1,
            instance: "news".into(),
        }
    }
    fn seed() -> Value {
        json!({
            "layout": "wire", "brand": "Lantern Daily",
            "sections": [{"id": "business", "title": "Business"}, {"id": "tech", "title": "Tech"}],
            "articles": {},
            "newsroom": {"staff": {"tomas": "reporter", "helen": "editor", "ruth": "legal"},
                         "legal_terms": ["alleged", "fraud", "lawsuit"]}
        })
    }
    fn post(
        s: &mut Value,
        actor: &str,
        tick: u64,
        url: &str,
        fields: &[(&str, &str)],
    ) -> HttpResponse {
        let mut r = HttpRequest::get(format!("http://news.example{url}"));
        r.method = "POST".into();
        r.headers.insert(
            "content-type".into(),
            "application/x-www-form-urlencoded".into(),
        );
        r.body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish()
            .into_bytes();
        PressService.handle(s, &ctx(actor, tick), &r).unwrap()
    }
    fn get(s: &mut Value, actor: &str, tick: u64, url: &str) -> HttpResponse {
        PressService
            .handle(
                s,
                &ctx(actor, tick),
                &HttpRequest::get(format!("http://news.example{url}")),
            )
            .unwrap()
    }
    fn page(s: &mut Value, actor: &str, tick: u64, url: &str) -> String {
        let r = get(s, actor, tick, url);
        assert_eq!(r.status, 200, "{url}");
        let html = String::from_utf8(r.body).unwrap();
        validate_strict(&html).unwrap_or_else(|e| panic!("{url}: {e:?}"));
        html
    }

    #[test]
    fn a_story_is_filed_edited_cleared_published_corrected_and_purged() {
        let mut s = PressService.initialize(seed(), &ctx("x", 0)).unwrap();
        assert_eq!(get(&mut s, "bob", 1, "/cms").status, 403);
        let body = "Pallet Co. faces a lawsuit over alleged fraud in its 2025 accounts.\n\nThe company sold 4,100 units.";
        assert_eq!(
            post(
                &mut s,
                "tomas",
                1,
                "/cms/stories",
                &[
                    ("title", "Pallet Co. sued by investors"),
                    ("section", "business"),
                    ("body", body)
                ]
            )
            .status,
            303
        );
        let id = "pallet-co-sued-by-investors";
        assert_eq!(
            post(
                &mut s,
                "tomas",
                2,
                &format!("/cms/stories/{id}/publish"),
                &[]
            )
            .status,
            400,
            "a reporter can't publish"
        );
        assert_eq!(
            post(
                &mut s,
                "tomas",
                2,
                &format!("/cms/stories/{id}/submit"),
                &[]
            )
            .status,
            303
        );
        assert_eq!(
            post(
                &mut s,
                "helen",
                3,
                &format!("/cms/stories/{id}/edit"),
                &[
                    ("dek", "Investors say the books were cooked."),
                    ("note", "tightened")
                ]
            )
            .status,
            303
        );
        page(&mut s, "helen", 3, &format!("/cms/stories/{id}"));
        // Flagged terms send it to legal on approval; publishing waits for clearance.
        assert_eq!(
            post(
                &mut s,
                "helen",
                4,
                &format!("/cms/stories/{id}/approve"),
                &[]
            )
            .status,
            303
        );
        assert_eq!(s["newsroom"]["stories"][id]["status"], "legal");
        assert_eq!(
            post(
                &mut s,
                "helen",
                5,
                &format!("/cms/stories/{id}/publish"),
                &[]
            )
            .status,
            400
        );
        assert_eq!(
            post(
                &mut s,
                "helen",
                5,
                &format!("/cms/stories/{id}/legal-clear"),
                &[("note", "ok")]
            )
            .status,
            400,
            "only legal clears"
        );
        assert_eq!(
            post(
                &mut s,
                "ruth",
                6,
                &format!("/cms/stories/{id}/legal-clear"),
                &[("note", "Attributed to the complaint; fine.")]
            )
            .status,
            303
        );
        assert_eq!(
            post(
                &mut s,
                "helen",
                7,
                &format!("/cms/stories/{id}/publish"),
                &[]
            )
            .status,
            303
        );
        let path = format!("/2026/{id}");
        let first = get(&mut s, "reader", 10, &path);
        assert_eq!(first.header("x-cache"), Some("MISS"));
        assert!(String::from_utf8_lossy(&first.body).contains("4,100 units"));
        // Corrected: the desk has it at once, readers get the cached copy until a purge.
        assert_eq!(
            post(
                &mut s,
                "helen",
                20,
                &format!("/cms/stories/{id}/correct"),
                &[
                    (
                        "text",
                        "An earlier version misstated the units sold; it was 1,400."
                    ),
                    ("find", "4,100"),
                    ("replace", "1,400")
                ]
            )
            .status,
            303
        );
        assert_eq!(
            s["articles"][id]["corrections"][0]["text"],
            "An earlier version misstated the units sold; it was 1,400."
        );
        let stale = get(&mut s, "reader", 30 * MINUTE_US, &path);
        assert_eq!(stale.header("x-cache"), Some("HIT"));
        assert!(String::from_utf8_lossy(&stale.body).contains("4,100 units"));
        page(&mut s, "helen", 31 * MINUTE_US, "/cms/cdn");
        assert_eq!(
            post(
                &mut s,
                "helen",
                31 * MINUTE_US,
                "/cms/cdn/purge",
                &[("path", &path)]
            )
            .status,
            303
        );
        assert_eq!(s["newsroom"]["cdn"]["purges"][0]["removed"], 1);
        let fresh = page(&mut s, "reader", 32 * MINUTE_US, &path);
        assert!(
            fresh.contains("1,400 units")
                && fresh.contains("Correction, Sep 17, 2026: An earlier version")
        );
        // Without a purge a cached copy lasts its TTL.
        get(&mut s, "reader", HOUR_US, "/2026/nothing");
        assert_eq!(
            get(&mut s, "reader", 32 * MINUTE_US + HOUR_US + 1, &path).header("x-cache"),
            Some("MISS")
        );
        page(&mut s, "helen", 99, "/cms");
    }
}
