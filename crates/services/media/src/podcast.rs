//! Podcast hosting (`kind: podcast`), as Buzzsprout or Transistor run it, and the
//! directory side of a listening app (Spotify for Podcasters) that ingests a show by its
//! RSS feed.
//!
//! **Hosting.** A show's team delivers each episode's sound to the show's upload folder
//! (`PUT /upload/<key>/<name>.wav`, `curl -T`); it lands as a draft named for the file.
//! In the dashboard they give it a title, description, season and number, and publish it
//! now or schedule it on the world clock. The host serves the show's feed at
//! `/shows/<id>/feed.xml` — RSS 2.0 with the iTunes tags directories read: one `<item>`
//! per published episode with a stable `<guid>`, an RFC 822 `<pubDate>`, an `<enclosure>`
//! the audio downloads from (`/episodes/<id>.wav`, counted), and `<itunes:duration>`.
//! Episodes are kept as delivered (the host is where the file lives), up to 2 MB each.
//!
//! **Ingest.** A video-less listening site (`mode: audio`) takes a feed's address at
//! `/podcasters` (`rss-url`, `rss-submit`); it fetches the feed over the network, adds the
//! show as an artist and each episode as a track of the show's album, and fetches the
//! feed again every hour, so an episode published on the host reaches every app reading
//! the catalogue — the desktop music players included — at the next poll.
//!
//! Host element ids: `show-<id>` links; on a show `upload-key`, `feed-url`, `episode-<id>`
//! links; on an episode `episode-status`, `episode` (`episode-title`,
//! `episode-description`, `episode-season`, `episode-number`, `episode-submit`),
//! `publish` (`publish-submit`), `schedule` (`schedule-at`, `schedule-submit`).
use cw_protocol::{HttpRequest, HttpResponse, PageTheme, Result};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_common as web;
use cw_service_common::civil::{self, HOUR_US};
use cw_service_common::desk::{self, area, field, field_hint, head, Shell};
use cw_service_common::html::{button, div, el, form, link, span};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub struct PodcastService;

const MAX_AUDIO: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PodcastState {
    pub brand: String,
    pub skin: String,
    pub theme: PageTheme,
    /// The origin feeds and enclosures are addressed from: `http://feeds.buzzsprout.com`.
    pub origin: String,
    pub shows: BTreeMap<String, Show>,
    pub episodes: BTreeMap<String, Episode>,
    pub next_episode: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Show {
    pub id: String,
    pub title: String,
    pub author: String,
    pub owner: String,
    pub team: Vec<String>,
    pub description: String,
    pub category: String,
    pub language: String,
    pub explicit: bool,
    pub link: String,
    pub key: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Episode {
    pub id: String,
    pub show: String,
    pub guid: String,
    pub title: String,
    pub description: String,
    pub season: u64,
    pub number: u64,
    pub file: String,
    pub bytes: u64,
    pub digest: String,
    pub duration_ms: u64,
    /// The file, base64.
    pub data: String,
    /// `draft`, `scheduled` or `published`.
    pub status: String,
    pub publish_at: u64,
    pub published_at: u64,
    pub created: u64,
    pub downloads: u64,
}

// ---------------------------------------------------------------------------------
// Base64, standard alphabet with padding: the host keeps each episode's file.

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn b64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
pub fn b64_decode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let Some(v) = B64.iter().position(|b| *b == c) else {
            continue;
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

fn xml(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c => o.push(c),
        }
    }
    o
}
fn unxml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// `Thu, 17 Sep 2026 09:00:00 GMT`: RFC 822, as feeds date their items.
pub fn rfc822(us: u64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    let c = civil::civil(us);
    let date = c.date();
    let (mon_day, year) = date.split_once(", ").unwrap_or(("", ""));
    let (mon, day) = mon_day.split_once(' ').unwrap_or(("", ""));
    // The epoch, 2026-09-17, is a Thursday; the clock starts at 09:00.
    let weekday = DAYS[(((us / civil::MINUTE_US + 540) / 1440) % 7) as usize];
    format!(
        "{weekday}, {day:0>2} {mon} {year} {:02}:{:02}:00 GMT",
        c.hour, c.minute
    )
}

fn hms(ms: u64) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

impl PodcastState {
    fn show_of(&self, actor: &str, id: &str) -> std::result::Result<&Show, String> {
        self.shows
            .get(id)
            .filter(|s| s.owner == actor || s.team.iter().any(|m| m == actor))
            .ok_or_else(|| format!("you don't manage a show {id}"))
    }
    pub fn feed(&self, show: &str) -> Option<String> {
        let s = self.shows.get(show)?;
        let mut eps: Vec<&Episode> = self
            .episodes
            .values()
            .filter(|e| e.show == show && e.status == "published")
            .collect();
        eps.sort_by(|a, b| b.published_at.cmp(&a.published_at).then(b.id.cmp(&a.id)));
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\" xmlns:itunes=\"http://www.itunes.com/dtds/podcast-1.0.dtd\">\n<channel>\n",
        );
        out += &format!(
            "<title>{}</title>\n<link>{}</link>\n<description>{}</description>\n<language>{}</language>\n<itunes:author>{}</itunes:author>\n<itunes:category text=\"{}\"/>\n<itunes:explicit>{}</itunes:explicit>\n",
            xml(&s.title),
            xml(&s.link),
            xml(&s.description),
            xml(if s.language.is_empty() { "en" } else { &s.language }),
            xml(&s.author),
            xml(&s.category),
            if s.explicit { "true" } else { "false" }
        );
        for e in eps {
            out += &format!(
                "<item>\n<title>{}</title>\n<description>{}</description>\n<guid isPermaLink=\"false\">{}</guid>\n<pubDate>{}</pubDate>\n<enclosure url=\"{}/episodes/{}.wav\" length=\"{}\" type=\"audio/wav\"/>\n<itunes:duration>{}</itunes:duration>\n<itunes:season>{}</itunes:season>\n<itunes:episode>{}</itunes:episode>\n<itunes:episodeType>full</itunes:episodeType>\n</item>\n",
                xml(&e.title),
                xml(&e.description),
                xml(&e.guid),
                rfc822(e.published_at),
                self.origin.trim_end_matches('/'),
                e.id,
                e.bytes,
                hms(e.duration_ms),
                e.season,
                e.number
            );
        }
        out += "</channel>\n</rss>\n";
        Some(out)
    }
    fn deliver(
        &mut self,
        key: &str,
        name: &str,
        bytes: &[u8],
        ctx: &ServiceContext,
    ) -> std::result::Result<String, String> {
        let show = self
            .shows
            .values()
            .find(|s| !s.key.is_empty() && s.key == key)
            .map(|s| s.id.clone())
            .ok_or("that upload key is not valid")?;
        if bytes.len() > MAX_AUDIO {
            return Err(format!("{name} is larger than {} bytes", MAX_AUDIO));
        }
        let pcm = cw_video::wav::decode(bytes).map_err(|e| format!("{name}: {e}"))?;
        self.next_episode = self.next_episode.max(1);
        let n = self.next_episode;
        self.next_episode += 1;
        let id = format!("ep-{n}");
        let number = self.episodes.values().filter(|e| e.show == show).count() as u64 + 1;
        let stem = crate::creator::stem(name);
        self.episodes.insert(
            id.clone(),
            Episode {
                id: id.clone(),
                show: show.clone(),
                guid: format!(
                    "{}-{}",
                    show,
                    desk::code(&[&ctx.instance, &show, &n.to_string()], 12)
                ),
                title: crate::creator::title_of(&stem),
                season: 1,
                number,
                file: name.to_owned(),
                bytes: bytes.len() as u64,
                digest: desk::digest(bytes),
                duration_ms: pcm.samples.len() as u64 * 1000 / u64::from(pcm.rate.max(1)),
                data: b64_encode(bytes),
                status: "draft".into(),
                created: ctx.tick,
                ..Episode::default()
            },
        );
        Ok(id)
    }
    fn edit(&mut self, actor: &str, id: &str, form: &Value) -> std::result::Result<String, String> {
        let show = self
            .episodes
            .get(id)
            .map(|e| e.show.clone())
            .ok_or("no such episode")?;
        self.show_of(actor, &show)?;
        let e = self.episodes.get_mut(id).expect("checked");
        let t = |k: &str| {
            form.get(k)
                .and_then(Value::as_str)
                .map(|s| s.trim().to_owned())
        };
        if let Some(title) = t("title") {
            if title.is_empty() {
                return Err("an episode needs a title".into());
            }
            e.title = title;
        }
        if let Some(d) = t("description") {
            e.description = d;
        }
        for (k, slot) in [("season", &mut e.season), ("number", &mut e.number)] {
            if let Some(v) = t(k) {
                *slot = v
                    .parse()
                    .map_err(|_| format!("{k} must be a whole number"))?;
            }
        }
        Ok(show)
    }
}

fn shell<'a>(s: &'a PodcastState, actor: &'a str) -> Shell<'a> {
    Shell {
        brand: &s.brand,
        mark: "◉",
        skin: &s.skin,
        theme: &s.theme,
        actor,
        nav: vec![("nav-shows", "/".into(), "Podcasts")],
    }
}

fn page_show(s: &PodcastState, actor: &str, show: &Show) -> Result<HttpResponse> {
    let mut eps: Vec<&Episode> = s.episodes.values().filter(|e| e.show == show.id).collect();
    eps.sort_by(|a, b| b.created.cmp(&a.created).then(b.id.cmp(&a.id)));
    let feed = format!(
        "{}/shows/{}/feed.xml",
        s.origin.trim_end_matches('/'),
        show.id
    );
    shell(s, actor).page(
        &show.title,
        "nav-shows",
        vec![
            head(&show.title, &format!("{} · {}", show.author, show.category)),
            div("card")
                .child(el("p").child(span("muted").text("RSS feed: ")).child(span("mono").id("feed-url").text(feed)))
                .child(el("p").child(span("muted").text("Upload key: ")).child(span("mono").id("upload-key").text(show.key.as_str())))
                .child(el("p").class("hint").text("Deliver an episode's audio with PUT /upload/<key>/<name>.wav; it arrives as a draft.")),
            div("card").child(el("h2").text("Episodes")).child(if eps.is_empty() {
                el("p").id("episodes-empty").class("empty").text("No episodes yet.")
            } else {
                el("ul").class("list").id("episodes").each(eps, |e| {
                    el("li")
                        .child(link(&format!("episode-{}", e.id), format!("/episodes/{}", e.id), format!("S{}E{} · {}", e.season, e.number, e.title)))
                        .child(span("muted").text(format!("{} · {} downloads", e.status, e.downloads)))
                })
            }),
        ],
    )
}

fn page_episode(s: &PodcastState, actor: &str, e: &Episode, tick: u64) -> Result<HttpResponse> {
    let status = match e.status.as_str() {
        "scheduled" => format!("Scheduled for {}", civil::civil(e.publish_at).stamp()),
        "published" => format!("Published {}", civil::civil(e.published_at).stamp()),
        _ => "Draft".into(),
    };
    let base = format!("/episodes/{}", e.id);
    shell(s, actor).page(
        &e.title,
        "nav-shows",
        vec![
            head(&e.title, &format!("{} · {}", e.file, hms(e.duration_ms))),
            div("card")
                .child(el("p").id("episode-status").text(status))
                .child(
                    form("publish", format!("{base}/publish"), "post")
                        .child(button("publish-submit", "Publish now")),
                ),
            div("card").child(
                form("episode", base.clone(), "post")
                    .child(field("episode-title", "title", "Title", &e.title))
                    .child(area(
                        "episode-description",
                        "description",
                        "Show notes",
                        &e.description,
                        5,
                    ))
                    .child(
                        div("row")
                            .child(field(
                                "episode-season",
                                "season",
                                "Season",
                                &e.season.to_string(),
                            ))
                            .child(field(
                                "episode-number",
                                "number",
                                "Episode",
                                &e.number.to_string(),
                            )),
                    )
                    .child(button("episode-submit", "Save")),
            ),
            div("card").child(
                form("schedule", format!("{base}/schedule"), "post")
                    .child(field_hint(
                        "schedule-at",
                        "at",
                        "Schedule",
                        &civil::civil(tick + civil::DAY_US).input(),
                        "YYYY-MM-DD HH:MM",
                    ))
                    .child(button("schedule-submit", "Schedule")),
            ),
        ],
    )
}

impl Service for PodcastService {
    fn kind(&self) -> &str {
        "podcast"
    }
    fn initialize(&self, initial: Value, ctx: &ServiceContext) -> Result<Value> {
        let gated = web::shape(initial, &["theme", "shows", "episodes"], &[])?;
        web::theme(&gated)?;
        let mut s: PodcastState = web::load(&gated)?;
        if s.brand.is_empty() {
            s.brand = "Podcasts".into();
        }
        if s.skin.is_empty() {
            s.skin = desk::slug(&s.brand);
        }
        for (id, show) in s.shows.iter_mut() {
            show.id = id.clone();
            if show.key.is_empty() {
                show.key = format!("pk_{}", desk::code(&[&ctx.instance, id], 16));
            }
        }
        Ok(serde_json::to_value(s)?)
    }
    fn handle(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        r: &HttpRequest,
    ) -> Result<HttpResponse> {
        Ok(self.handle_with_effects(state, c, r)?.response)
    }
    fn handle_with_effects(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        r: &HttpRequest,
    ) -> Result<ServiceTransition> {
        let done = |response: Result<HttpResponse>| -> Result<ServiceTransition> {
            Ok(ServiceTransition {
                response: response?,
                effects: vec![],
            })
        };
        let mut s: PodcastState = web::load(state)?;
        let actor = c.actor.as_str();
        let path = web::path(r);
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        if r.method == "GET" {
            return done(match parts.as_slice() {
                [""] => {
                    let mine: Vec<&Show> = s
                        .shows
                        .values()
                        .filter(|x| x.owner == actor || x.team.iter().any(|m| m == actor))
                        .collect();
                    shell(&s, actor).page(
                        "Podcasts",
                        "nav-shows",
                        vec![
                            head("Your podcasts", "Episodes, feeds and downloads"),
                            div("card").child(if mine.is_empty() {
                                el("p")
                                    .id("shows-empty")
                                    .class("empty")
                                    .text("You don't manage a show here.")
                            } else {
                                el("ul").class("list shows").id("shows").each(mine, |x| {
                                    // Each show as its dashboard row: cover, what it is, and
                                    // how its published episodes have done.
                                    let eps: Vec<&Episode> =
                                        s.episodes.values().filter(|e| e.show == x.id).collect();
                                    let live = eps.iter().filter(|e| e.status == "published");
                                    let downloads: u64 = live.clone().map(|e| e.downloads).sum();
                                    let initials: String = x
                                        .title
                                        .split_whitespace()
                                        .filter_map(|w| w.chars().next())
                                        .filter(|c| c.is_alphanumeric())
                                        .take(2)
                                        .collect();
                                    el("li")
                                        .class("show-row")
                                        .child(
                                            span(&format!("cover tone-{}", x.id.len() % 4))
                                                .attr("aria-hidden", "true")
                                                .text(initials.to_uppercase()),
                                        )
                                        .child(
                                            div("show-what")
                                                .child(link(
                                                    &format!("show-{}", x.id),
                                                    format!("/shows/{}", x.id),
                                                    x.title.as_str(),
                                                ))
                                                .child(
                                                    el("p")
                                                        .class("muted")
                                                        .text(x.description.as_str()),
                                                ),
                                        )
                                        .child(
                                            div("show-stats")
                                                .child(span("stat").text(format!(
                                                    "{} published · {} in all",
                                                    live.count(),
                                                    eps.len()
                                                )))
                                                .child(span("stat strong").text(format!(
                                                    "{} downloads",
                                                    desk::grouped(downloads)
                                                ))),
                                        )
                                })
                            }),
                        ],
                    )
                }
                ["shows", id] => match s.show_of(actor, id) {
                    Ok(show) => page_show(&s, actor, show),
                    Err(e) => web::error(404, e),
                },
                ["shows", id, "feed.xml"] | ["shows", id, "rss"] => match s.feed(id) {
                    Some(f) => Ok(desk::typed(200, "application/rss+xml; charset=utf-8", f)),
                    None => web::error(404, "no such show"),
                },
                ["episodes", file] if file.ends_with(".wav") => {
                    let id = file.trim_end_matches(".wav");
                    match s.episodes.get_mut(id).filter(|e| e.status == "published") {
                        Some(e) => {
                            e.downloads += 1;
                            let bytes = b64_decode(&e.data);
                            web::save(state, &s)?;
                            Ok(desk::typed(200, "audio/wav", bytes))
                        }
                        None => web::error(404, "no such episode"),
                    }
                }
                ["episodes", id] => match s.episodes.get(*id) {
                    Some(e) if s.show_of(actor, &e.show).is_ok() => {
                        page_episode(&s, actor, e, c.tick)
                    }
                    _ => web::error(404, "no such episode"),
                },
                _ => web::error(404, "route not found"),
            });
        }
        if let ("PUT" | "POST", ["upload", key, name]) = (r.method.as_str(), parts.as_slice()) {
            return done(match s.deliver(key, name, &r.body, c) {
                Ok(id) => {
                    web::save(state, &s)?;
                    HttpResponse::json(
                        201,
                        &json!({"episode": id, "status": "draft",
                                                     "edit": format!("/episodes/{id}")}),
                    )
                }
                Err(e) => web::error(422, e),
            });
        }
        if r.method != "POST" {
            return done(web::error(405, "method not allowed"));
        }
        let form = web::body(r)?;
        let mut effects = vec![];
        let outcome: std::result::Result<String, String> = match parts.as_slice() {
            ["episodes", id] => s.edit(actor, id, &form).map(|_| format!("/episodes/{id}")),
            ["episodes", id, "publish"] => s.edit(actor, id, &json!({})).map(|_| {
                let e = s.episodes.get_mut(*id).expect("checked");
                e.status = "published".into();
                e.published_at = c.tick;
                format!("/episodes/{id}")
            }),
            ["episodes", id, "schedule"] => s.edit(actor, id, &json!({})).and_then(|_| {
                let at = web::text(&form, "at");
                let t =
                    civil::parse(&at).ok_or_else(|| format!("{at:?} is not a date and time"))?;
                if t <= c.tick {
                    return Err("schedule a time in the future".into());
                }
                let e = s.episodes.get_mut(*id).expect("checked");
                e.status = "scheduled".into();
                e.publish_at = t;
                effects.push(ServiceEffect::Schedule {
                    delay_us: t - c.tick,
                    token: format!("podcast:publish:{id}"),
                    data: Value::Null,
                });
                Ok(format!("/episodes/{id}"))
            }),
            _ => return done(web::error(404, "route not found")),
        };
        match outcome {
            Ok(next) => {
                web::save(state, &s)?;
                Ok(ServiceTransition {
                    response: if desk::submitted(r) {
                        desk::see_other(&next)
                    } else {
                        HttpResponse::json(200, &json!({"ok": true, "next": next}))?
                    },
                    effects,
                })
            }
            Err(e) => done(desk::refuse(&shell(&s, actor), r, &e, "/")),
        }
    }
    fn on_effect(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        token: &str,
        _: &ServiceEffectResult,
    ) -> Result<Vec<ServiceEffect>> {
        if let Some(id) = token.strip_prefix("podcast:publish:") {
            let mut s: PodcastState = web::load(state)?;
            if let Some(e) = s.episodes.get_mut(id) {
                if e.status == "scheduled" && e.publish_at <= c.tick {
                    e.status = "published".into();
                    e.published_at = c.tick;
                }
            }
            web::save(state, &s)?;
        }
        Ok(vec![])
    }
}

// ---------------------------------------------------------------------------------
// The directory: a listening site ingesting feeds.

/// One `<item>` as a directory reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeedItem {
    pub guid: String,
    pub title: String,
    pub description: String,
    pub pub_date: String,
    pub enclosure: String,
    pub duration_s: u64,
    pub episode: u64,
}

fn tag<'a>(block: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}");
    let at = block.find(&open)?;
    let rest = &block[at + open.len()..];
    let gt = rest.find('>')?;
    if rest[..gt].ends_with('/') {
        return Some("");
    }
    let body = &rest[gt + 1..];
    let close = format!("</{name}>");
    Some(&body[..body.find(&close)?])
}
fn attr<'a>(block: &'a str, name: &str, key: &str) -> Option<&'a str> {
    let open = format!("<{name}");
    let at = block.find(&open)?;
    let rest = &block[at..];
    let end = rest.find('>')?;
    let head = &rest[..end];
    let k = format!("{key}=\"");
    let v = &head[head.find(&k)? + k.len()..];
    Some(&v[..v.find('"')?])
}

/// The show's title and author, and its items, from an RSS 2.0 feed.
pub fn parse_feed(
    text: &str,
) -> std::result::Result<(String, String, String, Vec<FeedItem>), String> {
    let channel = tag(text, "channel").ok_or("the feed has no <channel>")?;
    let head = channel.split("<item>").next().unwrap_or("");
    let title = unxml(tag(head, "title").ok_or("the feed has no title")?);
    let author = tag(head, "itunes:author").map(unxml).unwrap_or_default();
    let description = tag(head, "description").map(unxml).unwrap_or_default();
    let mut items = vec![];
    for block in channel.split("<item>").skip(1) {
        let block = block.split("</item>").next().unwrap_or("");
        let duration = tag(block, "itunes:duration").unwrap_or("0");
        let secs = duration
            .split(':')
            .try_fold(0u64, |acc, p| p.trim().parse::<u64>().map(|v| acc * 60 + v))
            .unwrap_or(0);
        items.push(FeedItem {
            guid: unxml(tag(block, "guid").ok_or("an item has no guid")?),
            title: unxml(tag(block, "title").unwrap_or("")),
            description: unxml(tag(block, "description").unwrap_or("")),
            pub_date: tag(block, "pubDate").unwrap_or("").to_owned(),
            enclosure: attr(block, "enclosure", "url")
                .map(unxml)
                .unwrap_or_default(),
            duration_s: secs,
            episode: tag(block, "itunes:episode")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0),
        });
    }
    Ok((title, author, description, items))
}

/// Whether a listening site's request is the podcasters' portal.
pub fn owns(r: &HttpRequest) -> bool {
    let p = web::path(r);
    p == "/podcasters" || p.starts_with("/podcasters/")
}

fn feeds(state: &Value) -> BTreeMap<String, Value> {
    state
        .get("podcasts")
        .and_then(Value::as_object)
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

pub fn route(
    state: &mut Value,
    ctx: &ServiceContext,
    r: &HttpRequest,
) -> Result<ServiceTransition> {
    let brand = web::text(state, "brand");
    let theme = PageTheme {
        accent: Some("#1db954".into()),
        ..PageTheme::default()
    };
    let shell = Shell {
        brand: &brand,
        mark: "◉",
        skin: "podcasters",
        theme: &theme,
        actor: &ctx.actor,
        nav: vec![("nav-podcasters", "/podcasters".into(), "Podcasters")],
    };
    if r.method == "GET" {
        let shows = feeds(state);
        let list = if shows.is_empty() {
            el("p")
                .id("feeds-empty")
                .class("empty")
                .text("No shows submitted yet.")
        } else {
            el("ul")
                .class("list")
                .id("feeds")
                .each(shows.iter(), |(id, f)| {
                    el("li")
                        .id(format!("feed-{id}"))
                        .child(span("").text(format!(
                            "{} — {}",
                            web::text(f, "title"),
                            web::text(f, "url")
                        )))
                        .child(span("muted").id(format!("feed-{id}-status")).text(format!(
                            "{} episode(s) · {}",
                            f["episodes"].as_u64().unwrap_or(0),
                            web::text(f, "status")
                        )))
                })
        };
        return Ok(ServiceTransition {
            response: shell.page(
                "Podcasters",
                "nav-podcasters",
                vec![
                    head(
                        &format!("{brand} for Podcasters"),
                        "Add your show by its RSS feed",
                    ),
                    div("card").child(
                        form("rss", "/podcasters/shows", "post")
                            .child(field("rss-url", "url", "RSS feed address", ""))
                            .child(button("rss-submit", "Submit")),
                    ),
                    div("card").child(el("h2").text("Shows")).child(list),
                ],
            )?,
            effects: vec![],
        });
    }
    let form = web::body(r)?;
    let url = web::text(&form, "url").trim().to_owned();
    if !url.starts_with("http") {
        return Ok(ServiceTransition {
            response: desk::refuse(
                &shell,
                r,
                "enter the feed's address, http://…",
                "/podcasters",
            )?,
            effects: vec![],
        });
    }
    let id = desk::slug(
        url.trim_start_matches("http://")
            .trim_start_matches("https://"),
    );
    let record = state
        .as_object_mut()
        .expect("state is an object")
        .entry("podcasts")
        .or_insert_with(|| json!({}));
    record[&id] = json!({"url": url, "title": url, "status": "fetching", "episodes": 0,
                         "submitted_by": ctx.actor, "submitted": ctx.tick});
    Ok(ServiceTransition {
        response: if desk::submitted(r) {
            desk::see_other("/podcasters")
        } else {
            HttpResponse::json(202, &json!({"feed": id, "status": "fetching"}))?
        },
        effects: vec![ServiceEffect::Http {
            request: HttpRequest::get(&url),
            reply_token: format!("podcasts:feed:{id}"),
        }],
    })
}

/// A feed fetched: the show and its episodes into the catalogue, and the next poll.
pub fn on_effect(
    state: &mut Value,
    ctx: &ServiceContext,
    token: &str,
    result: &ServiceEffectResult,
) -> Result<Vec<ServiceEffect>> {
    if let Some(id) = token.strip_prefix("podcasts:poll:") {
        let url = web::text(&state["podcasts"][id], "url");
        if url.is_empty() {
            return Ok(vec![]);
        }
        return Ok(vec![ServiceEffect::Http {
            request: HttpRequest::get(&url),
            reply_token: format!("podcasts:feed:{id}"),
        }]);
    }
    let Some(id) = token.strip_prefix("podcasts:feed:") else {
        return Ok(vec![]);
    };
    let poll = ServiceEffect::Schedule {
        delay_us: HOUR_US,
        token: format!("podcasts:poll:{id}"),
        data: Value::Null,
    };
    let body = match result {
        ServiceEffectResult::Http { result: Ok(r) } if r.status < 300 => {
            String::from_utf8_lossy(&r.body).into_owned()
        }
        ServiceEffectResult::Http { result: Ok(r) } => {
            state["podcasts"][id]["status"] = json!(format!("the feed answered {}", r.status));
            return Ok(vec![poll]);
        }
        ServiceEffectResult::Http { result: Err(e) } => {
            state["podcasts"][id]["status"] = json!(format!("unreachable: {}", e.message));
            return Ok(vec![poll]);
        }
        _ => return Ok(vec![]),
    };
    let (title, author, about, items) = match parse_feed(&body) {
        Ok(v) => v,
        Err(e) => {
            state["podcasts"][id]["status"] = json!(format!("not a podcast feed: {e}"));
            return Ok(vec![poll]);
        }
    };
    let channel = format!("show-{}", desk::slug(&title));
    let obj = state.as_object_mut().expect("state is an object");
    let channels = obj.entry("channels").or_insert_with(|| json!({}));
    if channels.get(&channel).is_none() {
        channels[&channel] = json!({"id": channel, "name": title, "subscribers": 0,
                                   "about": about, "podcast": true, "author": author});
    }
    let albums = obj.entry("albums").or_insert_with(|| json!({}));
    let album_key = desk::slug(&title);
    albums[&album_key] = json!({"genre": "Podcast", "title": title});
    let items_map = obj.entry("items").or_insert_with(|| json!({}));
    for it in &items {
        let item_id = format!("pod-{}", desk::slug(&it.guid));
        let existing = items_map.get(&item_id).cloned().unwrap_or(Value::Null);
        items_map[&item_id] = json!({
            "id": item_id, "channel": channel, "title": it.title, "album": title,
            "track": it.episode, "duration_s": it.duration_s, "published": it.pub_date.get(5..16).unwrap_or(""),
            "published_tick": existing.get("published_tick").cloned().unwrap_or(json!(ctx.tick)),
            "plays": existing.get("plays").cloned().unwrap_or(json!(0)),
            "likes": existing.get("likes").cloned().unwrap_or(json!(0)),
            "tags": ["podcast"], "description": it.description, "audio": it.enclosure,
            "kind": "episode",
        });
    }
    state["podcasts"][id]["title"] = json!(title);
    state["podcasts"][id]["episodes"] = json!(items.len());
    state["podcasts"][id]["status"] = json!(format!("fetched {}", civil::civil(ctx.tick).stamp()));
    state["podcasts"][id]["channel"] = json!(channel);
    Ok(vec![poll])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base64_round_trips() {
        for n in 0..10 {
            let bytes: Vec<u8> = (0..n as u8).map(|b| b.wrapping_mul(37)).collect();
            assert_eq!(b64_decode(&b64_encode(&bytes)), bytes);
        }
        assert_eq!(b64_encode(b"Man"), "TWFu");
        assert_eq!(b64_encode(b"Ma"), "TWE=");
    }
    #[test]
    fn dates_are_rfc822() {
        assert_eq!(rfc822(0), "Thu, 17 Sep 2026 09:00:00 GMT");
        assert_eq!(
            rfc822(civil::DAY_US * 3 + HOUR_US),
            "Sun, 20 Sep 2026 10:00:00 GMT"
        );
    }
    fn ctx(actor: &str, tick: u64) -> ServiceContext {
        ServiceContext {
            actor: actor.into(),
            source: "m".into(),
            tick,
            seed: 1,
            instance: "buzzsprout".into(),
        }
    }
    fn call(
        s: &mut Value,
        actor: &str,
        tick: u64,
        method: &str,
        url: &str,
        body: Vec<u8>,
        form: bool,
    ) -> ServiceTransition {
        let mut r = HttpRequest::get(url);
        r.method = method.into();
        r.body = body;
        if form {
            r.headers.insert(
                "content-type".into(),
                "application/x-www-form-urlencoded".into(),
            );
        }
        PodcastService
            .handle_with_effects(s, &ctx(actor, tick), &r)
            .unwrap()
    }
    #[test]
    fn an_episode_is_delivered_published_fed_and_ingested_by_a_directory() {
        let mut s = PodcastService.initialize(json!({"brand": "Buzzsprout", "origin": "http://feeds.buzzsprout.com",
            "shows": {"floor-notes": {"title": "Floor Notes", "author": "Lantern Media", "owner": "priya",
                                      "team": ["kenji"], "category": "Technology", "link": "http://lantern.example"}}}),
            &ctx("x", 0)).unwrap();
        let key = s["shows"]["floor-notes"]["key"]
            .as_str()
            .unwrap()
            .to_owned();
        let wav = cw_video::wav::encode(&cw_video::wav::Pcm {
            rate: 8000,
            samples: vec![3; 8000 * 3],
        });
        let t = call(
            &mut s,
            "kenji",
            5,
            "PUT",
            &format!("http://buzzsprout.com/upload/{key}/ep-1-the-dock.wav"),
            wav.clone(),
            false,
        );
        assert_eq!(t.response.status, 201);
        let feed = |s: &mut Value| {
            String::from_utf8(
                call(
                    s,
                    "anyone",
                    9,
                    "GET",
                    "http://feeds.buzzsprout.com/shows/floor-notes/feed.xml",
                    vec![],
                    false,
                )
                .response
                .body,
            )
            .unwrap()
        };
        assert!(
            !feed(&mut s).contains("<item>"),
            "a draft is not in the feed"
        );
        let edit = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("title", "The dock & the tote"),
                ("description", "How the R1 docks."),
                ("number", "1"),
            ])
            .finish();
        assert_eq!(
            call(
                &mut s,
                "priya",
                6,
                "POST",
                "http://buzzsprout.com/episodes/ep-1",
                edit.into_bytes(),
                true
            )
            .response
            .status,
            303
        );
        assert_eq!(
            call(
                &mut s,
                "priya",
                7,
                "POST",
                "http://buzzsprout.com/episodes/ep-1/publish",
                vec![],
                true
            )
            .response
            .status,
            303
        );
        let rss = feed(&mut s);
        assert!(
            rss.contains("<title>The dock &amp; the tote</title>"),
            "{rss}"
        );
        assert!(rss.contains("<enclosure url=\"http://feeds.buzzsprout.com/episodes/ep-1.wav\""));
        assert!(rss.contains("<itunes:duration>00:00:03</itunes:duration>"));
        let audio = call(
            &mut s,
            "listener",
            8,
            "GET",
            "http://feeds.buzzsprout.com/episodes/ep-1.wav",
            vec![],
            false,
        );
        assert_eq!(audio.response.body, wav);
        assert_eq!(s["episodes"]["ep-1"]["downloads"], 1);
        for url in ["/", "/shows/floor-notes", "/episodes/ep-1"] {
            let r = call(
                &mut s,
                "priya",
                9,
                "GET",
                &format!("http://buzzsprout.com{url}"),
                vec![],
                false,
            )
            .response;
            cw_service_common::html::validate_strict(&String::from_utf8(r.body).unwrap()).unwrap();
        }
        // The directory: submit, fetch, parse, catalogue, poll again in an hour.
        let mut spotify = json!({"mode": "audio", "brand": "Spotify", "channels": {}, "items": {}});
        let mut r = HttpRequest::get("http://spotify.com/podcasters/shows");
        r.method = "POST".into();
        r.body = br#"{"url": "http://feeds.buzzsprout.com/shows/floor-notes/feed.xml"}"#.to_vec();
        let t = route(&mut spotify, &ctx("priya", 10), &r).unwrap();
        let [ServiceEffect::Http { reply_token, .. }] = t.effects.as_slice() else {
            panic!()
        };
        let fetched = ServiceEffectResult::Http {
            result: Ok(desk::typed(200, "application/rss+xml", rss)),
        };
        let next = on_effect(&mut spotify, &ctx("priya", 11), reply_token, &fetched).unwrap();
        assert!(
            matches!(next.as_slice(), [ServiceEffect::Schedule { delay_us, .. }] if *delay_us == HOUR_US)
        );
        let item = spotify["items"]
            .as_object()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .clone();
        assert_eq!(item["title"], "The dock & the tote");
        assert_eq!(item["album"], "Floor Notes");
        assert_eq!(item["duration_s"], 3);
        assert_eq!(
            spotify["podcasts"]
                .as_object()
                .unwrap()
                .values()
                .next()
                .unwrap()["episodes"],
            1
        );
    }
}
