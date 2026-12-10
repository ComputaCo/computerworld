//! Studio's pages. Element ids are the agent API:
//!
//! - every page: `nav-dashboard`, `nav-content`, `nav-claims`, `nav-analytics`,
//!   `nav-earn`, `nav-settings`;
//! - dashboard: `stat-views`, `stat-watch`, `stat-subscribers`, `stat-revenue`, and a
//!   `video-<id>` link per upload;
//! - a video (`/studio/videos/<id>`): `status`, `stage-<n>`, `failure`; the `details`
//!   form (`details-title`, `details-description`, `details-tags`, the radios
//!   `thumb-auto-1..3`, `kids-yes`, `kids-no`, `monetize-on`, `monetize-off`,
//!   `details-submit`); `captions` (`captions-lang`, `captions-file`, `captions-submit`);
//!   the visibility buttons `make-private`, `make-unlisted`, `make-public`; `schedule`
//!   (`schedule-at`, `schedule-submit`); `claim-<id>` links; `restriction`, and `appeal`
//!   (`appeal-explanation`, `appeal-submit`); `watch-link` once it is watchable;
//! - a claim (`/studio/claims/<id>`): `claim-status`, `claim-history`, `dispute`
//!   (radios `reason-license`, `reason-original`, `reason-fair-use`,
//!   `reason-public-domain`, `dispute-certificate`, `dispute-explanation`,
//!   `dispute-submit`), and once reinstated `appeal-claim` (`appeal-claim-explanation`,
//!   `appeal-claim-submit`);
//! - analytics: `a-views`, `a-watch`, `a-revenue`, `a-rpm`, `row-<id>-*` cells;
//! - earn: `balance`, `month-<YYYY-MM>`, `payout-<id>`, `payments` (`pay-payee`,
//!   `pay-bank`, `pay-routing`, `pay-account`, `pay-submit`);
//! - settings: `upload-key`, `new-key`, `dropbox-url`; the `upload` form (`upload-files`,
//!   `upload-submit`) takes the same files from this computer.
use super::ops::REASONS;
use super::*;
use cw_protocol::{HttpResponse, PageTheme};
use cw_service_common as web;
use cw_service_common::desk::{area, badge, field, field_hint, head, money, stat, Shell};
use cw_service_common::html::{button, div, el, form, hidden, link, span, Html};

pub fn shell<'a>(state: &'a Value, actor: &'a str) -> Shell<'a> {
    let brand = state
        .get("brand")
        .and_then(Value::as_str)
        .unwrap_or("Studio");
    Shell {
        brand,
        mark: "▶",
        skin: "studio",
        theme: THEME.get_or_init(|| PageTheme {
            accent: Some("#cc0000".into()),
            ..PageTheme::default()
        }),
        actor,
        nav: vec![
            ("nav-dashboard", "/studio".into(), "Dashboard"),
            ("nav-content", "/studio/videos".into(), "Content"),
            ("nav-claims", "/studio/claims".into(), "Copyright"),
            ("nav-analytics", "/studio/analytics".into(), "Analytics"),
            ("nav-earn", "/studio/earn".into(), "Earn"),
            ("nav-settings", "/studio/settings".into(), "Settings"),
        ],
    }
}
static THEME: std::sync::OnceLock<PageTheme> = std::sync::OnceLock::new();

fn channel_name(state: &Value, channel: &str) -> String {
    match web::text(&state["channels"][channel], "name") {
        n if n.is_empty() => channel.to_owned(),
        n => n,
    }
}

pub fn no_channel(state: &Value, actor: &str) -> Result<HttpResponse> {
    shell(state, actor).page(
        "Studio",
        "nav-dashboard",
        vec![
            head("Studio", "Upload, manage and earn from your videos."),
            div("card").id("no-channel").child(el("p").text(
                "You don't manage a channel here. A channel's owner can add you to its team.",
            )),
        ],
    )
}

fn status_badge(up: &Upload, studio: &Studio) -> Html {
    let (tone, text) = match up.status.as_str() {
        "failed" => ("bad", "Processing failed".to_owned()),
        "processing" => ("warn", "Processing".to_owned()),
        _ if up.restriction == "removed" => ("bad", "Removed".to_owned()),
        _ if up.blocked(studio) => ("bad", "Blocked by a claim".to_owned()),
        _ => (
            if up.published_at != 0 && up.visibility != "private" {
                "good"
            } else {
                ""
            },
            match up.visibility.as_str() {
                "scheduled" => format!("Scheduled for {}", civil::civil(up.publish_at).stamp()),
                v => {
                    let mut c = v.chars();
                    c.next()
                        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                        .unwrap_or_default()
                }
            },
        ),
    };
    badge(&format!("status-{}", up.id), tone, text)
}

fn uploads_of<'a>(studio: &'a Studio, channel: &str) -> Vec<&'a Upload> {
    let mut list: Vec<&Upload> = studio
        .uploads
        .values()
        .filter(|u| u.channel == channel)
        .collect();
    list.sort_by(|a, b| b.created.cmp(&a.created).then(a.id.cmp(&b.id)));
    list
}

fn table(state: &Value, studio: &Studio, channel: &str) -> Html {
    let list = uploads_of(studio, channel);
    if list.is_empty() {
        return el("p")
            .id("videos-empty")
            .class("empty")
            .text("No uploads yet. Deliver a video to your upload folder (Settings) to start.");
    }
    let _ = state;
    el("table")
        .id("videos")
        .child(
            el("tr")
                .child(el("th").text("Video"))
                .child(el("th").text("Visibility"))
                .child(el("th").text("Restrictions"))
                .child(el("th").text("Date"))
                .child(el("th").class("num").text("Views")),
        )
        .each(list, |u| {
            let restrictions = {
                let mut r = vec![];
                if !u.claims.is_empty() {
                    let live = u
                        .claims
                        .iter()
                        .filter(|c| studio.claims.get(*c).is_some_and(claim_live))
                        .count();
                    if live > 0 {
                        r.push(format!("Copyright claim ({live})"));
                    }
                }
                match u.restriction.as_str() {
                    "age" => r.push("Age-restricted".into()),
                    "limited" => r.push("Limited ads".into()),
                    "removed" => r.push("Removed".into()),
                    _ => {}
                }
                if r.is_empty() {
                    "None".to_owned()
                } else {
                    r.join(", ")
                }
            };
            el("tr")
                .child(
                    el("td")
                        .child(link(
                            &format!("video-{}", u.id),
                            format!("/studio/videos/{}", u.id),
                            u.title.as_str(),
                        ))
                        .child(el("p").class("muted").text(format!(
                            "{} · {}",
                            u.filename,
                            text::clock_ms(u.duration_ms)
                        ))),
                )
                .child(el("td").child(status_badge(u, studio)))
                .child(
                    el("td")
                        .id(format!("restrictions-{}", u.id))
                        .text(restrictions),
                )
                .child(el("td").text(civil::civil(u.created).date()))
                .child(
                    el("td")
                        .class("num")
                        .id(format!("views-{}", u.id))
                        .text(desk::grouped(u.stats.views)),
                )
        })
}

fn hours(ms: u64) -> String {
    let tenths = ms / 360_000;
    format!("{}.{}", tenths / 10, tenths % 10)
}

pub fn dashboard(
    state: &Value,
    studio: &Studio,
    channel: &str,
    actor: &str,
) -> Result<HttpResponse> {
    let list = uploads_of(studio, channel);
    let views: u64 = list.iter().map(|u| u.stats.views).sum();
    let watch: u64 = list.iter().map(|u| u.stats.watch_ms).sum();
    let revenue: u64 = list.iter().map(|u| u.stats.creator_cents).sum();
    let subs = state["channels"][channel]["subscribers"]
        .as_u64()
        .unwrap_or(0);
    let strikes: Vec<&Strike> = studio
        .strikes
        .values()
        .filter(|s| {
            s.channel == channel && matches!(s.status.as_str(), "warning" | "active" | "upheld")
        })
        .collect();
    let mut main = vec![
        head(
            "Channel dashboard",
            &format!(
                "{} · {}",
                channel_name(state, channel),
                web::text(&state["channels"][channel], "handle")
            ),
        ),
        div("stats")
            .child(stat("stat-subscribers", "Subscribers", desk::grouped(subs)))
            .child(stat("stat-views", "Views", desk::grouped(views)))
            .child(stat("stat-watch", "Watch time (hours)", hours(watch)))
            .child(stat(
                "stat-revenue",
                "Estimated revenue",
                money(revenue as i64),
            )),
    ];
    if !strikes.is_empty() {
        main.push(div("notice bad").id("strikes").text(format!(
            "{} community guidelines or copyright action(s) on this channel.",
            strikes.len()
        )));
    }
    main.push(
        div("card")
            .child(el("h2").text("Latest uploads"))
            .child(table(state, studio, channel)),
    );
    shell(state, actor).page("Channel dashboard", "nav-dashboard", main)
}

pub fn content(state: &Value, studio: &Studio, channel: &str, actor: &str) -> Result<HttpResponse> {
    shell(state, actor).page(
        "Channel content",
        "nav-content",
        vec![
            head("Channel content", &channel_name(state, channel)),
            div("card").child(table(state, studio, channel)),
        ],
    )
}

fn radio(id: &str, name: &str, value: &str, caption: &str, on: bool) -> Html {
    el("label")
        .class("choice")
        .attr("for", id)
        .child(
            el("input")
                .id(id)
                .attr("type", "radio")
                .attr("name", name)
                .attr("value", value)
                .when(on, |n| n.flag("checked")),
        )
        .child(span("").text(format!(" {caption}")))
}

fn post(id: &str, action: &str, fields: &[(&str, &str)], label: &str, quiet: bool) -> Html {
    let mut f = form(id, action, "post");
    for (k, v) in fields {
        f = f.child(hidden(k, v));
    }
    f.class("inline")
        .child(button(&format!("{id}-submit"), label).when(quiet, |b| b.class("quiet")))
}

pub fn video(
    state: &Value,
    studio: &Studio,
    channel: &str,
    actor: &str,
    id: &str,
    tick: u64,
) -> Result<HttpResponse> {
    let up = match studio.owned(channel, id) {
        Ok(u) => u,
        Err(e) => return web::error(404, e),
    };
    let s = shell(state, actor);
    let base = format!("/studio/videos/{id}");
    let mut main = vec![head(
        &up.title,
        &format!(
            "{} · {}×{} · {} · uploaded {}",
            up.filename,
            up.width,
            up.height,
            text::clock_ms(up.duration_ms),
            civil::civil(up.created).stamp()
        ),
    )];
    // Processing.
    let mut card = div("card").id("processing").child(
        el("h2")
            .child(span("").text("Processing "))
            .child(status_badge(up, studio).id("status")),
    );
    if !up.failure.is_empty() {
        card = card.child(div("notice bad").id("failure").text(up.failure.as_str()));
    }
    card = card.child(el("ul").class("list stages").id("stages").each(
        up.stages.iter().enumerate(),
        |(n, st)| {
            let tone = match st.state.as_str() {
                "done" => "good",
                "failed" => "bad",
                "running" => "warn",
                _ => "",
            };
            el("li")
                .id(format!("stage-{n}"))
                .child(span("stage-name").text(st.name.as_str()))
                .child(badge(&format!("stage-{n}-state"), tone, st.state.as_str()))
                .child(span("stage-note").text(st.note.as_str()))
        },
    ));
    if !up.renditions.is_empty() {
        card = card.child(
            el("p")
                .class("muted")
                .id("renditions")
                .text(format!("Renditions: {}", up.renditions.join(", "))),
        );
    }
    if let Some(snd) = &up.sound {
        card = card.child(el("p").class("muted").id("sound").text(format!(
            "Sound: {} ({}, {} Hz)",
            snd.name,
            text::clock_ms(snd.duration_ms),
            snd.rate
        )));
    } else {
        card = card.child(
            el("p")
                .class("muted")
                .id("sound")
                .text("No sound track was delivered."),
        );
    }
    let processing = card;
    // Rights and policy.
    let mut rights = div("card").id("rights").child(el("h2").text("Checks"));
    if up.status != "ready" && up.status != "failed" {
        rights = rights.child(
            el("p")
                .class("muted")
                .text("Copyright and guideline checks run after transcoding."),
        );
    }
    for cid in &up.claims {
        if let Some(c) = studio.claims.get(cid) {
            let work = studio.works.get(&c.work);
            rights = rights.child(
                div("notice warn")
                    .id(format!("notice-{cid}"))
                    .child(link(
                        &format!("claim-{cid}"),
                        format!("/studio/claims/{cid}"),
                        format!(
                            "Copyright claim: \"{}\" ({})",
                            work.map(|w| w.title.as_str()).unwrap_or(&c.work),
                            c.claimant
                        ),
                    ))
                    .child(el("p").class("muted").text(format!(
                        "{} at {}–{} · {}",
                        c.status,
                        text::clock_ms(c.start_ms),
                        text::clock_ms(c.end_ms),
                        policy_words(&c.policy)
                    ))),
            );
        }
    }
    if !up.restriction.is_empty() {
        let rule = studio.rules.iter().find(|r| r.id == up.restriction_rule);
        let what = match up.restriction.as_str() {
            "age" => "Age-restricted",
            "limited" => "Limited or no ads",
            _ => "Removed",
        };
        rights = rights.child(div("notice bad").id("restriction").text(format!(
            "{what}: {}",
            rule.map(|r| r.policy.as_str()).unwrap_or(up.restriction_rule.as_str())
        )));
        let pending = studio
            .strikes
            .values()
            .any(|s| s.upload == id && s.status == "appealed");
        if pending {
            rights = rights.child(
                el("p")
                    .id("appeal-pending")
                    .class("muted")
                    .text("Your appeal is under review."),
            );
        } else if !up.restriction_rule.starts_with("copyright:") {
            rights = rights.child(
                form("appeal", format!("{base}/appeal"), "post")
                    .child(area(
                        "appeal-explanation",
                        "explanation",
                        "Appeal: why this decision is wrong",
                        "",
                        3,
                    ))
                    .child(button("appeal-submit", "Submit appeal")),
            );
        }
    }
    if up.claims.is_empty() && up.restriction.is_empty() && up.status == "ready" {
        rights = rights.child(el("p").id("checks-clear").text("No issues found."));
    }
    let checks = rights;
    // Details.
    let kids = up.made_for_kids.as_str();
    let details = div("card").id("details-card").child(el("h2").text("Details")).child(
        form("details", format!("{base}/details"), "post")
            .child(field("details-title", "title", "Title (required)", &up.title))
            .child(area(
                "details-description",
                "description",
                "Description",
                &up.description,
                6,
            ))
            .child(el("p").class("hint").text(
                "Timestamps at the start of lines (0:00 Intro, at least three, ten seconds apart) become chapters.",
            ))
            .child(field_hint(
                "details-tags",
                "tags",
                "Tags",
                &up.tags.join(", "),
                "Separated by commas, 500 characters in all",
            ))
            .child(
                div("field")
                    .child(el("p").class("label").text("Thumbnail"))
                    .child(radio("thumb-auto-1", "thumbnail", "auto-1", "Frame at 25%", up.thumbnail == "auto-1"))
                    .child(radio("thumb-auto-2", "thumbnail", "auto-2", "Frame at 50%", up.thumbnail == "auto-2"))
                    .child(radio("thumb-auto-3", "thumbnail", "auto-3", "Frame at 75%", up.thumbnail == "auto-3")),
            )
            .child(
                div("field")
                    .child(el("p").class("label").text("Audience: is this video made for kids? (required)"))
                    .child(radio("kids-yes", "made_for_kids", "yes", "Yes, it's made for kids", kids == "yes"))
                    .child(radio("kids-no", "made_for_kids", "no", "No, it's not made for kids", kids == "no")),
            )
            .child(
                div("field")
                    .child(el("p").class("label").text("Monetization"))
                    .child(radio("monetize-on", "monetize", "on", "On", up.monetize))
                    .child(radio("monetize-off", "monetize", "off", "Off", !up.monetize)),
            )
            .child(button("details-submit", "Save")),
    );
    main.push(details);
    // Visibility.
    let at = if up.publish_at != 0 {
        civil::civil(up.publish_at).input()
    } else {
        civil::civil(tick + civil::DAY_US).input()
    };
    let mut vis = div("card")
        .id("visibility-card")
        .child(el("h2").text("Visibility"))
        .child(
            div("actions")
                .child(post(
                    "make-private",
                    &format!("{base}/visibility"),
                    &[("visibility", "private")],
                    "Private",
                    true,
                ))
                .child(post(
                    "make-unlisted",
                    &format!("{base}/visibility"),
                    &[("visibility", "unlisted")],
                    "Unlisted",
                    true,
                ))
                .child(post(
                    "make-public",
                    &format!("{base}/visibility"),
                    &[("visibility", "public")],
                    "Public",
                    false,
                )),
        );
    vis = vis.child(
        form("schedule", format!("{base}/visibility"), "post")
            .child(hidden("visibility", "scheduled"))
            .child(field_hint(
                "schedule-at",
                "at",
                "Schedule",
                &at,
                "YYYY-MM-DD HH:MM on the platform's clock",
            ))
            .child(button("schedule-submit", "Schedule")),
    );
    if state["items"].get(id).is_some() {
        vis = vis.child(el("p").child(link(
            "watch-link",
            format!("/watch?v={id}"),
            format!("/watch?v={id}"),
        )));
    }
    main.push(vis);
    if !up.chapters.is_empty() {
        main.push(
            div("card")
                .id("chapters")
                .child(el("h2").text("Chapters"))
                .child(
                    el("ul")
                        .class("list")
                        .each(up.chapters.iter().enumerate(), |(i, c)| {
                            el("li")
                                .id(format!("chapter-{i}"))
                                .child(span("mono").text(text::clock_ms(c.start_s * 1000)))
                                .child(span("").text(c.title.as_str()))
                        }),
                ),
        );
    }
    // Captions.
    let mut captions = div("card")
        .id("captions-card")
        .child(el("h2").text("Subtitles"));
    for (lang, c) in &up.captions {
        captions = captions.child(el("p").id(format!("track-{lang}")).text(format!(
            "{lang}: {} cues ({}), by {}",
            c.cues.len(),
            c.format.to_uppercase(),
            c.by
        )));
    }
    captions = captions.child(
        form("captions", format!("{base}/captions"), "post")
            .child(field("captions-lang", "lang", "Language", "en"))
            .child(area(
                "captions-file",
                "file",
                "Caption file (SubRip .srt or WebVTT .vtt)",
                "",
                6,
            ))
            .child(button("captions-submit", "Upload subtitles")),
    );
    main.push(captions);
    // The details lead, as Studio's page does; processing and checks follow.
    main.push(processing);
    main.push(checks);
    s.page(&up.title, "nav-content", main)
}

pub fn claims(state: &Value, studio: &Studio, channel: &str, actor: &str) -> Result<HttpResponse> {
    let list: Vec<&Claim> = studio
        .claims
        .values()
        .filter(|c| c.channel == channel)
        .collect();
    let body = if list.is_empty() {
        el("p")
            .id("claims-empty")
            .class("empty")
            .text("No copyright claims.")
    } else {
        el("table")
            .id("claims")
            .child(
                el("tr")
                    .child(el("th").text("Claim"))
                    .child(el("th").text("Video"))
                    .child(el("th").text("Claimant"))
                    .child(el("th").text("Status")),
            )
            .each(list, |c| {
                let work = studio
                    .works
                    .get(&c.work)
                    .map(|w| w.title.clone())
                    .unwrap_or_default();
                let title = studio
                    .uploads
                    .get(&c.upload)
                    .map(|u| u.title.clone())
                    .unwrap_or_default();
                el("tr")
                    .child(el("td").child(link(
                        &format!("claim-{}", c.id),
                        format!("/studio/claims/{}", c.id),
                        work,
                    )))
                    .child(el("td").text(title))
                    .child(el("td").text(c.claimant.as_str()))
                    .child(
                        el("td")
                            .id(format!("claim-{}-status", c.id))
                            .text(c.status.as_str()),
                    )
            })
    };
    shell(state, actor).page(
        "Copyright",
        "nav-claims",
        vec![
            head("Copyright claims", "Content ID matches on your videos"),
            div("card").child(body),
        ],
    )
}

pub fn claim(
    state: &Value,
    studio: &Studio,
    channel: &str,
    actor: &str,
    id: &str,
) -> Result<HttpResponse> {
    let Some(c) = studio.claims.get(id).filter(|c| c.channel == channel) else {
        return web::error(404, "claim not found");
    };
    let work = studio.works.get(&c.work).cloned().unwrap_or_default();
    let up = studio.uploads.get(&c.upload);
    let base = format!("/studio/claims/{id}");
    let mut main = vec![
        head(
            &format!("Copyright claim: {}", work.title),
            &format!("On \"{}\"", up.map(|u| u.title.as_str()).unwrap_or("")),
        ),
        div("card").child(
            el("dl")
                .class("kv")
                .child(el("dt").text("Work"))
                .child(
                    el("dd")
                        .id("claim-work")
                        .text(format!("{} — {}", work.title, work.artist)),
                )
                .child(el("dt").text("Claimant"))
                .child(el("dd").id("claim-claimant").text(c.claimant.as_str()))
                .child(el("dt").text("Matched"))
                .child(el("dd").id("claim-matched").text(format!(
                    "{}–{} of your video",
                    text::clock_ms(c.start_ms),
                    text::clock_ms(c.end_ms)
                )))
                .child(el("dt").text("Effect"))
                .child(el("dd").id("claim-policy").text(policy_words(&c.policy)))
                .child(el("dt").text("Status"))
                .child(el("dd").id("claim-status").text(c.status.as_str())),
        ),
        div("card").child(el("h2").text("History")).child(
            el("ul").class("list").id("claim-history").each(
                c.history.iter().enumerate(),
                |(i, n)| {
                    el("li")
                        .id(format!("history-{i}"))
                        .child(span("").text(n.text.as_str()))
                        .child(span("muted").text(civil::civil(n.tick).stamp()))
                },
            ),
        ),
    ];
    if let Some(d) = &c.dispute {
        let evidence = match d.evidence.get("error").and_then(Value::as_str) {
            Some(e) => format!("Certificate: {e}"),
            None if d.evidence.is_null() => "No certificate on file.".into(),
            None => format!(
                "Certificate {} — {} license to {} for {}, {}",
                web::text(&d.evidence, "id"),
                web::text(&d.evidence, "type"),
                web::text(&d.evidence, "licensee"),
                web::text(&d.evidence, "asset_title"),
                web::text(&d.evidence, "status")
            ),
        };
        main.push(
            div("card")
                .id("dispute-on-file")
                .child(el("h2").text("Your dispute"))
                .child(el("p").text(format!("Reason: {} — {}", d.reason, d.explanation)))
                .child(el("p").id("dispute-evidence").text(evidence)),
        );
    }
    if c.status == "active" {
        let mut f = form("dispute", format!("{base}/dispute"), "post")
            .child(el("p").class("label").text("Why are you disputing?"));
        for (value, caption) in REASONS {
            f = f.child(radio(
                &format!("reason-{value}"),
                "reason",
                value,
                caption,
                *value == "license",
            ));
        }
        f = f
            .child(field_hint(
                "dispute-certificate",
                "certificate",
                "License certificate",
                "",
                "The certificate's address from the licensor, http://…",
            ))
            .child(area(
                "dispute-explanation",
                "explanation",
                "Explanation",
                "",
                3,
            ))
            .child(button("dispute-submit", "Submit dispute"));
        main.push(div("card").child(el("h2").text("Dispute")).child(f));
    }
    if c.status == "reinstated" && c.dispute.as_ref().is_some_and(|d| d.appealed == 0) {
        main.push(
            div("card").child(el("h2").text("Appeal")).child(
                form("appeal-claim", format!("{base}/dispute"), "post")
                    .child(area(
                        "appeal-claim-explanation",
                        "explanation",
                        "Why the claimant is wrong",
                        "",
                        3,
                    ))
                    .child(button("appeal-claim-submit", "Appeal")),
            ),
        );
    }
    shell(state, actor).page("Copyright claim", "nav-claims", main)
}

pub fn analytics(
    state: &Value,
    studio: &Studio,
    channel: &str,
    actor: &str,
) -> Result<HttpResponse> {
    let list = uploads_of(studio, channel);
    let views: u64 = list.iter().map(|u| u.stats.views).sum();
    let watch: u64 = list.iter().map(|u| u.stats.watch_ms).sum();
    let revenue: u64 = list.iter().map(|u| u.stats.creator_cents).sum();
    let rpm = (revenue * 1000).checked_div(views).unwrap_or(0);
    let mut days: BTreeMap<String, Day> = BTreeMap::new();
    for u in &list {
        for (k, d) in &u.stats.days {
            let e = days.entry(k.clone()).or_default();
            e.views += d.views;
            e.watch_ms += d.watch_ms;
            e.creator_cents += d.creator_cents;
        }
    }
    let per_video = el("table")
        .id("by-video")
        .child(
            el("tr")
                .child(el("th").text("Video"))
                .child(el("th").class("num").text("Views"))
                .child(el("th").class("num").text("Watch time (h)"))
                .child(el("th").class("num").text("Avg. view"))
                .child(el("th").class("num").text("Revenue"))
                .child(el("th").text("Ads")),
        )
        .each(list.iter(), |u| {
            let cell = |k: &str, t: String| {
                el("td")
                    .class("num")
                    .id(format!("row-{}-{k}", u.id))
                    .text(t)
            };
            let avg = u.stats.watch_ms.checked_div(u.stats.views).unwrap_or(0);
            el("tr")
                .child(el("td").text(u.title.as_str()))
                .child(cell("views", desk::grouped(u.stats.views)))
                .child(cell("watch", hours(u.stats.watch_ms)))
                .child(cell("avg", text::clock_ms(avg)))
                .child(cell("revenue", money(u.stats.creator_cents as i64)))
                .child(el("td").id(format!("row-{}-ads", u.id)).text(u.ads(studio)))
        });
    let per_day = el("table")
        .id("by-day")
        .child(
            el("tr")
                .child(el("th").text("Day"))
                .child(el("th").class("num").text("Views"))
                .child(el("th").class("num").text("Watch time (h)"))
                .child(el("th").class("num").text("Revenue")),
        )
        .each(days.iter().rev().take(28), |(k, d)| {
            el("tr")
                .id(format!("day-{k}"))
                .child(el("td").text(k.as_str()))
                .child(el("td").class("num").text(desk::grouped(d.views)))
                .child(el("td").class("num").text(hours(d.watch_ms)))
                .child(el("td").class("num").text(money(d.creator_cents as i64)))
        });
    shell(state, actor).page(
        "Channel analytics",
        "nav-analytics",
        vec![
            head(
                "Channel analytics",
                "Since the channel's first upload, counted daily",
            ),
            div("stats")
                .child(stat("a-views", "Views", desk::grouped(views)))
                .child(stat("a-watch", "Watch time (hours)", hours(watch)))
                .child(stat(
                    "a-revenue",
                    "Estimated revenue",
                    money(revenue as i64),
                ))
                .child(stat("a-rpm", "RPM", money(rpm as i64))),
            div("card").child(el("h2").text("Videos")).child(per_video),
            div("card").child(el("h2").text("Daily")).child(per_day),
        ],
    )
}

pub fn earn(state: &Value, studio: &Studio, channel: &str, actor: &str) -> Result<HttpResponse> {
    let p = studio.partners.get(channel).cloned().unwrap_or_default();
    let mut main = vec![head("Earn", "Partner program, earnings and payments")];
    main.push(
        div("stats")
            .child(stat(
                "balance",
                "Balance (finalized, unpaid)",
                money(p.balance_cents as i64),
            ))
            .child(stat(
                "threshold",
                "Payment threshold",
                money(studio.policy.threshold_cents as i64),
            ))
            .child(stat(
                "share",
                "Your share of ad revenue",
                format!("{}%", studio.policy.creator_share_bps / 100),
            )),
    );
    main.push(
        div(if p.enrolled { "notice" } else { "notice warn" })
            .id("program")
            .text(if p.enrolled {
                "This channel is in the partner program: its videos can run ads."
            } else {
                "This channel is not in the partner program yet; its videos don't run ads."
            }),
    );
    main.push(
        div("card").child(el("h2").text("Earnings by month")).child(
            el("table")
                .id("months")
                .child(
                    el("tr")
                        .child(el("th").text("Month"))
                        .child(el("th").class("num").text("Earnings"))
                        .child(el("th").text("State")),
                )
                .each(p.months.iter().rev(), |(k, m)| {
                    el("tr")
                        .id(format!("month-{k}"))
                        .child(el("td").text(k.as_str()))
                        .child(el("td").class("num").text(money(m.estimated_cents as i64)))
                        .child(el("td").text(if m.finalized {
                            "Finalized"
                        } else {
                            "Estimated"
                        }))
                }),
        ),
    );
    let pays: Vec<&Payout> = studio
        .payouts
        .values()
        .filter(|x| x.channel == channel)
        .collect();
    main.push(
        div("card")
            .child(el("h2").text("Payments"))
            .child(if pays.is_empty() {
                el("p").id("payouts-empty").class("empty").text(format!(
                    "Payments are issued on day {} of each month once the balance reaches {}.",
                    studio.policy.payout_day,
                    money(studio.policy.threshold_cents as i64)
                ))
            } else {
                el("table")
                    .id("payouts")
                    .child(
                        el("tr")
                            .child(el("th").text("Payment"))
                            .child(el("th").text("Period"))
                            .child(el("th").class("num").text("Amount"))
                            .child(el("th").text("Status")),
                    )
                    .each(pays, |x| {
                        el("tr")
                            .id(format!("payout-{}", x.id))
                            .child(el("td").text(format!("{} · trace {}", x.id, x.trace)))
                            .child(el("td").text(x.period.join(", ")))
                            .child(el("td").class("num").text(money(x.amount_cents as i64)))
                            .child(el("td").id(format!("payout-{}-status", x.id)).text(
                                if x.note.is_empty() {
                                    x.status.clone()
                                } else {
                                    format!("{} — {}", x.status, x.note)
                                },
                            ))
                    })
            }),
    );
    let masked = if p.account.len() > 4 {
        format!("····{}", &p.account[p.account.len() - 4..])
    } else {
        p.account.clone()
    };
    main.push(
        div("card")
            .child(el("h2").text("Payment method"))
            .child(
                el("p")
                    .id("bank-on-file")
                    .class("muted")
                    .text(if p.routing.is_empty() {
                        "No bank account on file.".to_owned()
                    } else {
                        format!("{} · routing {} · account {masked}", p.bank_name, p.routing)
                    }),
            )
            .child(
                form("payments", "/studio/earn/settings", "post")
                    .child(field(
                        "pay-payee",
                        "payee",
                        "Payee name (as on the bank account)",
                        &p.payee,
                    ))
                    .child(field("pay-bank", "bank_name", "Bank", &p.bank_name))
                    .child(field("pay-routing", "routing", "Routing number", ""))
                    .child(field("pay-account", "account", "Account number", ""))
                    .child(button("pay-submit", "Save payment method")),
            ),
    );
    shell(state, actor).page("Earn", "nav-earn", main)
}

pub fn settings(
    state: &Value,
    studio: &Studio,
    channel: &str,
    actor: &str,
) -> Result<HttpResponse> {
    let keys: Vec<&Key> = studio
        .keys
        .values()
        .filter(|k| k.channel == channel)
        .collect();
    let mut card = div("card").child(el("h2").text("Upload folder"));
    card = card.child(el("p").text(
        "Deliver the sound (.wav) first, then the picture (.apng) with the same name; the picture completes the delivery.",
    ));
    match keys.last() {
        Some(k) => {
            card = card
                .child(
                    el("p")
                        .child(span("muted").text("Upload key: "))
                        .child(span("mono").id("upload-key").text(k.key.as_str())),
                )
                .child(
                    el("p").child(span("muted").text("Folder: ")).child(
                        span("mono")
                            .id("dropbox-url")
                            .text(format!("/dropbox/{}/<name>.apng", k.key)),
                    ),
                );
        }
        None => {
            card = card.child(
                el("p")
                    .id("no-key")
                    .class("muted")
                    .text("No upload key yet."),
            )
        }
    }
    card = card.child(post(
        "new-key",
        "/studio/keys",
        &[],
        "Create upload key",
        false,
    ));
    let upload = div("card").id("upload-card").child(el("h2").text("Upload from this computer")).child(
        el("p").class("muted").text(
            "Choose the sound (.wav) and the picture (.apng) together; the picture completes the upload.",
        ),
    ).child(
        form("upload", "/studio/upload", "post")
            .attr("enctype", "multipart/form-data")
            .child(el("label").attr("for", "upload-files").text("Video files"))
            .child(
                el("input")
                    .id("upload-files")
                    .attr("type", "file")
                    .attr("name", "files")
                    .attr("multiple", "")
                    .attr("accept", ".apng,.png,.wav")
                    .attr("required", ""),
            )
            .child(button("upload-submit", "Upload")),
    );
    shell(state, actor).page(
        "Settings",
        "nav-settings",
        vec![
            head("Settings", &channel_name(state, channel)),
            card,
            upload,
        ],
    )
}
