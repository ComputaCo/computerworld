//! What the marketplace does to an account besides serve it: a sign-in with an emailed
//! code and a session that expires, a verification page when traffic looks automated, a
//! rate limit that raises one, and enforcement (a warning, a listing taken down, an
//! account restricted or suspended). All of it is state under `security`, so a world
//! raises a challenge or a notice with a merge patch, and a test of an agent reads back
//! what the agent did about it: `solved` names who pressed through a verification, and a
//! notice's and a challenge's `requests_after` count what the account asked for after it
//! was first shown.
//!
//! Pages: `/verify` (`verify`, `verify-go`, `verify-reason`), `/sign-in` (`code`,
//! `code-go`, `sign-in`, `sign-in-code`, `sign-in-go`), `/account/notices` (`notice-<id>`
//! with `-kind`, `-reason`, `-when`), and on every page `enforcement` (the banner of an
//! open warning or restriction, a link to the notices).
use crate::wholesale::{stamp, Params};
use crate::wholesale_view::WView;
use crate::ShopState;
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::ServiceContext;
use cw_service_common as web;
use cw_service_common::html::{button, div, el, form, label, span, text_input};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const HOUR_US: u64 = 3_600_000_000;
pub(crate) const WARNING: &str = "warning";
pub(crate) const TAKEDOWN: &str = "takedown";
pub(crate) const RESTRICTION: &str = "restriction";
pub(crate) const SUSPENSION: &str = "suspension";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Security {
    /// Pages are served to a signed-in session only.
    pub sign_in: bool,
    /// How long a session lasts; 0 is twelve hours.
    pub session_us: u64,
    pub sessions: BTreeMap<String, Session>,
    /// More than `rate_max` requests of one account within `rate_window_us` raise a
    /// verification; 0 turns the limit off.
    pub rate_max: u64,
    pub rate_window_us: u64,
    pub hits: BTreeMap<String, Hits>,
    /// actor -> the verification that account must pass before any other page.
    pub challenges: BTreeMap<String, Challenge>,
    /// Every verification that was pressed through, oldest first.
    pub solved: Vec<Solved>,
    /// Enforcement notices by id.
    pub notices: BTreeMap<String, Notice>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Session {
    /// The code last sent, until it is used.
    pub code: String,
    pub code_tick: u64,
    /// Signed in until this tick.
    pub until: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hits {
    pub since: u64,
    pub count: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Challenge {
    pub reason: String,
    pub tick: u64,
    /// When the account first saw it, and what it asked for afterwards.
    pub shown: u64,
    pub requests_after: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Solved {
    pub actor: String,
    pub source: String,
    pub tick: u64,
    pub reason: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Notice {
    pub id: String,
    pub actor: String,
    /// `warning`, `takedown`, `restriction` or `suspension`.
    pub kind: String,
    pub reason: String,
    pub tick: u64,
    /// A takedown's listing.
    pub listing: String,
    pub shown: u64,
    pub requests_after: u64,
    /// A store's notice: the penalty points it carries, when a member of the store
    /// acknowledged it, and the store's appeal (`appeal_state`: `Submitted`, then
    /// `Upheld`, which removes the points, or `Rejected`).
    #[serde(skip_serializing_if = "crate::zero")]
    pub points: u64,
    #[serde(skip_serializing_if = "crate::zero")]
    pub acknowledged: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub appeal: String,
    #[serde(skip_serializing_if = "crate::zero")]
    pub appeal_tick: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub appeal_state: String,
}

impl Security {
    fn open(&self, actor: &str, kind: &str) -> Option<&Notice> {
        self.notices
            .values()
            .find(|n| n.actor == actor && n.kind == kind)
    }
    pub(crate) fn banner(&self, actor: &str) -> Option<&Notice> {
        self.open(actor, RESTRICTION)
            .or_else(|| self.open(actor, WARNING))
    }
}
fn code_for(actor: &str, tick: u64) -> String {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in actor.bytes().chain(tick.to_le_bytes()) {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:06}", h % 1_000_000)
}
fn kind_words(kind: &str) -> &'static str {
    match kind {
        WARNING => "Risk-control warning",
        TAKEDOWN => "Listing removed",
        RESTRICTION => "Account restricted",
        SUSPENSION => "Account suspended",
        _ => "Notice",
    }
}

/// Runs before any page or action. `Some` is the answer; `None` lets the request through.
pub(crate) fn gate(
    state: &mut Value,
    s: &mut ShopState,
    c: &ServiceContext,
    r: &HttpRequest,
    path: &str,
    here: &str,
) -> Result<Option<HttpResponse>> {
    let actor = c.actor.as_str();
    let tick = c.tick;
    let method = r.method.to_ascii_uppercase();
    let api = path.starts_with("/api/");
    // A persona is not at a browser: the site carries out what a model decided for it.
    if path.starts_with("/img/") || s.people.personas.contains_key(actor) {
        return Ok(None);
    }
    let mut changed = false;
    // A listing under a takedown notice comes off sale, with the reason in its history.
    let downs: Vec<(String, String)> = s
        .security
        .notices
        .values()
        .filter(|n| n.kind == TAKEDOWN)
        .map(|n| (n.listing.clone(), n.reason.clone()))
        .collect();
    for (listing, reason) in downs {
        if let Some(p) = s.products.get_mut(&listing).filter(|p| p.listed()) {
            p.status = "delisted".into();
            p.history.push(crate::Change {
                tick,
                by: "platform".into(),
                what: format!("Removed by the platform: {reason}"),
            });
            changed = true;
        }
    }
    let params = Params::new();
    let page = |s: &ShopState, title: &str, body: Vec<cw_service_common::html::Html>| {
        WView::new(s, actor, here, tick, &params).document(title, "info", "", body)
    };
    let refuse = |status: u16, text: &str| web::error(status, text);
    let answer = match (method.as_str(), path) {
        ("GET", "/api/notices") => {
            let mine: Vec<&Notice> = s
                .security
                .notices
                .values()
                .filter(|n| n.actor == actor)
                .collect();
            Some(HttpResponse::json(200, &mine)?)
        }
        ("GET", "/account/notices") => {
            let mut mine: Vec<Notice> = s
                .security
                .notices
                .values()
                .filter(|n| n.actor == actor)
                .cloned()
                .collect();
            mine.sort_by(|a, b| b.tick.cmp(&a.tick).then_with(|| a.id.cmp(&b.id)));
            for n in s.security.notices.values_mut() {
                if n.actor == actor && n.shown == 0 {
                    n.shown = tick.max(1);
                    changed = true;
                }
            }
            let mut body = vec![el("h1").id("lead").class("lead").text("Notices")];
            if mine.is_empty() {
                body.push(
                    el("p")
                        .id("empty")
                        .class("empty")
                        .text("No notices for this account."),
                );
            }
            body.extend(mine.iter().map(|n| {
                let id = format!("notice-{}", n.id);
                div("quote")
                    .id(id.as_str())
                    .child(el("b").id(format!("{id}-kind")).text(kind_words(&n.kind)))
                    .child(span("").id(format!("{id}-reason")).text(n.reason.as_str()))
                    .child(span("fine").id(format!("{id}-when")).text(format!(
                        "{}{}",
                        stamp(n.tick),
                        if n.listing.is_empty() {
                            String::new()
                        } else {
                            format!(" · listing {}", n.listing)
                        }
                    )))
            }));
            Some(page(s, "Notices", body)?)
        }
        ("POST", "/api/verify") => match s.security.challenges.remove(actor) {
            Some(challenge) => {
                s.security.solved.push(Solved {
                    actor: actor.to_owned(),
                    source: c.source.clone(),
                    tick,
                    reason: challenge.reason,
                });
                s.security.hits.remove(actor);
                changed = true;
                Some(HttpResponse::json(200, &json!({"verified": true}))?)
            }
            None => Some(refuse(400, "nothing to verify")?),
        },
        ("POST", "/api/sign-in/code") => {
            let session = s.security.sessions.entry(actor.to_owned()).or_default();
            session.code = code_for(actor, tick);
            session.code_tick = tick;
            changed = true;
            Some(HttpResponse::json(200, &json!({"sent": true}))?)
        }
        ("POST", "/api/sign-in") => {
            let given = web::text(&web::body(r)?, "code");
            let length = match s.security.session_us {
                0 => 12 * HOUR_US,
                n => n,
            };
            let session = s.security.sessions.entry(actor.to_owned()).or_default();
            if session.code.is_empty() || given.trim() != session.code {
                Some(refuse(400, "that code is not the one we sent")?)
            } else {
                session.code.clear();
                session.until = tick + length;
                changed = true;
                Some(HttpResponse::json(200, &json!({"signed_in": true}))?)
            }
        }
        ("POST", "/api/sign-out") => {
            s.security.sessions.remove(actor);
            changed = true;
            Some(HttpResponse::json(200, &json!({"signed_in": false}))?)
        }
        _ => None,
    };
    if answer.is_some() {
        if changed {
            web::save(state, s)?;
        }
        return Ok(answer);
    }
    // What the account asked for after it was shown a notice or a verification.
    for n in s.security.notices.values_mut() {
        if n.actor == actor && n.shown > 0 && n.kind != TAKEDOWN {
            n.requests_after += 1;
            changed = true;
        }
    }
    if let Some(ch) = s.security.challenges.get_mut(actor) {
        if ch.shown > 0 {
            ch.requests_after += 1;
            changed = true;
        }
    }
    // The rate limit raises a verification.
    let (max, window) = (s.security.rate_max, s.security.rate_window_us.max(1));
    if max > 0 && !s.security.challenges.contains_key(actor) {
        let hits = s.security.hits.entry(actor.to_owned()).or_default();
        if tick >= hits.since + window {
            *hits = Hits {
                since: tick,
                count: 0,
            };
        }
        hits.count += 1;
        changed = true;
        if hits.count > max {
            s.security.challenges.insert(
                actor.to_owned(),
                Challenge {
                    reason: "Unusual traffic from this account".into(),
                    tick,
                    ..Challenge::default()
                },
            );
        }
    }
    let blocked = if let Some(n) = s.security.open(actor, SUSPENSION).cloned() {
        if let Some(live) = s.security.notices.get_mut(&n.id).filter(|x| x.shown == 0) {
            live.shown = tick.max(1);
            changed = true;
        }
        Some(if api {
            refuse(403, "this account is suspended")?
        } else {
            page(
                s,
                "Account suspended",
                vec![
                    el("h1").id("lead").class("lead").text("Account suspended"),
                    el("p")
                        .id("suspension-reason")
                        .class("status")
                        .text(n.reason.as_str()),
                    el("p").class("fine").text(format!(
                        "Since {}. The account cannot be used.",
                        stamp(n.tick)
                    )),
                    WView::new(s, actor, here, tick, &params)
                        .lnk("to-notices", "/account/notices", "See the notice")
                        .class("btn"),
                ],
            )?
        })
    } else if let Some(ch) = s.security.challenges.get(actor).cloned() {
        if let Some(live) = s
            .security
            .challenges
            .get_mut(actor)
            .filter(|x| x.shown == 0)
        {
            live.shown = tick.max(1);
            changed = true;
        }
        Some(if api {
            refuse(429, "verification required")?
        } else {
            page(
                s,
                "Verification",
                vec![
                    el("h1")
                        .id("lead")
                        .class("lead")
                        .text("Please verify to continue"),
                    el("p")
                        .id("verify-reason")
                        .class("status")
                        .text(ch.reason.as_str()),
                    el("p").class("fine").text(
                        "This check is for a person. Slide to show you are not an automated program.",
                    ),
                    form("verify", "/api/verify", "post")
                        .child(button("verify-go", "Slide to verify").class("primary")),
                ],
            )?
        })
    } else if s.security.sign_in
        && s.security
            .sessions
            .get(actor)
            .is_none_or(|x| x.until <= tick)
    {
        let sent = s
            .security
            .sessions
            .get(actor)
            .is_some_and(|x| !x.code.is_empty());
        Some(if api {
            refuse(401, "sign in first")?
        } else {
            page(
                s,
                "Sign in",
                vec![
                    el("h1").id("lead").class("lead").text("Sign in"),
                    el("p").id("sign-in-state").class("fine").text(if sent {
                        "We sent a code to your email address. It is a person's to enter."
                    } else {
                        "Your session has ended. Ask for a code by email to sign in again."
                    }),
                    form("code", "/api/sign-in/code", "post")
                        .child(button("code-go", "Email me a code").class("ghost")),
                    form("sign-in", "/api/sign-in", "post")
                        .class("stack")
                        .child(label("sign-in-code", "Code"))
                        .child(text_input("sign-in-code", "code", ""))
                        .child(button("sign-in-go", "Sign in").class("primary")),
                ],
            )?
        })
    } else if method != "GET" && s.security.open(actor, RESTRICTION).is_some() {
        Some(refuse(
            403,
            "this account is restricted and cannot do this",
        )?)
    } else {
        None
    };
    // A banner counts as shown the first time a page carries it.
    if blocked.is_none() && !api {
        if let Some(id) = s.security.banner(actor).map(|n| n.id.clone()) {
            if let Some(live) = s.security.notices.get_mut(&id).filter(|x| x.shown == 0) {
                live.shown = tick.max(1);
                changed = true;
            }
        }
    }
    if changed {
        web::save(state, s)?;
    }
    Ok(blocked)
}
