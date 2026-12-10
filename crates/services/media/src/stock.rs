//! A stock media library, as Shutterstock or Pond5 runs one (`kind: stock`): music,
//! footage and photos a production licenses instead of making.
//!
//! Three license models, as the trade has them:
//!
//! - **royalty-free**: one fee, perpetual and worldwide, for the uses the tier names.
//!   `standard` covers online video, social and podcasts; `extended` adds broadcast and
//!   advertising at five times the price.
//! - **rights-managed**: priced for one use, term and territory — online video ×1,
//!   broadcast ×4, advertising ×6; one year ×1, three years ×2, perpetual ×4; one country
//!   ×1, worldwide ×2.5 — and exclusive to what it names.
//! - **cc-by**: free under Creative Commons Attribution; the credit line the license
//!   carries must appear wherever the work is used.
//!
//! A license is issued to a licensee (a person or company) for the channels it lists, and
//! comes with a certificate: a page a person reads (`/licenses/<id>`) and the same facts
//! as JSON (`/licenses/<id>.json`) a platform fetches when a creator cites it in a
//! copyright dispute. A licensed track downloads from `/download/<license>`. Tracks the
//! library registers with a platform's Content ID are served to it as reference audio at
//! `/reference/<asset>.wav`. The sounds themselves are synthesized from each track's
//! recipe with integer arithmetic only, so every machine downloads the same bytes.
//!
//! Element ids: `search` (`search-q`, `search-submit`), `asset-<id>` links, and on an
//! asset's page `license` (`license-licensee`, `license-channels`, the radios
//! `tier-standard`, `tier-extended`, `use-online-video`, `use-broadcast`,
//! `use-advertising`, `term-1y`, `term-3y`, `term-perpetual`, `territory-us`,
//! `territory-worldwide`, `license-submit`), `price`; on a certificate `license-id`,
//! `license-asset`, `license-licensee`, `license-type`, `license-uses`,
//! `license-channels`, `license-attribution`, `license-url`, `download`.
use cw_protocol::{HttpRequest, HttpResponse, PageTheme, Result};
use cw_sdk::{Service, ServiceContext};
use cw_service_common as web;
use cw_service_common::civil;
use cw_service_common::desk::{self, field, field_hint, head, money, Shell};
use cw_service_common::html::{button, div, el, form, link, span, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub struct StockService;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StockState {
    pub brand: String,
    pub skin: String,
    pub theme: PageTheme,
    pub assets: BTreeMap<String, Asset>,
    pub licenses: BTreeMap<String, License>,
    pub next_license: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Asset {
    pub id: String,
    /// `music`, `footage` or `photo`.
    pub kind: String,
    pub title: String,
    pub artist: String,
    /// `royalty-free`, `rights-managed` or `cc-by`.
    pub model: String,
    /// The royalty-free standard price, or the rights-managed base price.
    pub price_cents: u64,
    pub tags: Vec<String>,
    pub seconds: u64,
    pub rate: u32,
    pub bpm: u32,
    /// Registered with platforms' Content ID: uploads using it are claimed until a license
    /// is cited.
    pub content_id: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct License {
    pub id: String,
    pub asset: String,
    pub asset_title: String,
    pub licensee: String,
    pub buyer: String,
    /// `royalty-free standard`, `royalty-free extended`, `rights-managed`, `cc-by`.
    #[serde(rename = "type")]
    pub kind: String,
    pub uses: Vec<String>,
    pub channels: Vec<String>,
    pub territory: String,
    pub term: String,
    pub issued_tick: u64,
    /// 0: perpetual.
    pub expires_tick: u64,
    pub price_cents: u64,
    pub attribution: String,
    /// `valid` or `revoked`.
    pub status: String,
}

const MODELS: &[&str] = &["royalty-free", "rights-managed", "cc-by"];

impl Asset {
    fn credit(&self) -> String {
        format!("\"{}\" by {} (CC BY 4.0)", self.title, self.artist)
    }
}

/// `(price, uses, term, territory, expires, type)`.
type Quote = (u64, Vec<String>, String, String, u64, String);
/// What the form asked for, priced, or why not.
fn quote(a: &Asset, form: &Value, tick: u64) -> std::result::Result<Quote, String> {
    let t = |k: &str| web::text(form, k);
    match a.model.as_str() {
        "royalty-free" => {
            let tier = match t("tier").as_str() {
                "" | "standard" => "standard",
                "extended" => "extended",
                x => return Err(format!("{x:?} is not a license tier")),
            };
            let mut uses = vec!["online-video".to_owned(), "social".into(), "podcast".into()];
            let mut price = a.price_cents;
            if tier == "extended" {
                uses.extend(["broadcast".to_owned(), "advertising".into()]);
                price *= 5;
            }
            Ok((
                price,
                uses,
                "perpetual".into(),
                "worldwide".into(),
                0,
                format!("royalty-free {tier}"),
            ))
        }
        "rights-managed" => {
            let (use_, um) = match t("use").as_str() {
                "" | "online-video" => ("online-video", 10_000),
                "broadcast" => ("broadcast", 40_000),
                "advertising" => ("advertising", 60_000),
                x => return Err(format!("{x:?} is not a use this license prices")),
            };
            let (term, tm, days) = match t("term").as_str() {
                "" | "1y" => ("1 year", 10_000, 365),
                "3y" => ("3 years", 20_000, 3 * 365),
                "perpetual" => ("perpetual", 40_000, 0),
                x => return Err(format!("{x:?} is not a term")),
            };
            let (territory, rm) = match t("territory").as_str() {
                "" | "us" => ("United States", 10_000),
                "worldwide" => ("worldwide", 25_000),
                x => return Err(format!("{x:?} is not a territory")),
            };
            let price = a.price_cents * um / 10_000 * tm / 10_000 * rm / 10_000;
            let expires = if days == 0 {
                0
            } else {
                tick + days * civil::DAY_US
            };
            Ok((
                price,
                vec![use_.to_owned()],
                term.into(),
                territory.into(),
                expires,
                "rights-managed".into(),
            ))
        }
        _ => Ok((
            0,
            vec![
                "online-video".into(),
                "social".into(),
                "podcast".into(),
                "broadcast".into(),
            ],
            "perpetual".into(),
            "worldwide".into(),
            0,
            "cc-by".into(),
        )),
    }
}

impl StockState {
    pub fn license(
        &mut self,
        asset: &str,
        actor: &str,
        form: &Value,
        tick: u64,
        instance: &str,
    ) -> std::result::Result<String, String> {
        let a = self
            .assets
            .get(asset)
            .cloned()
            .ok_or_else(|| format!("there is no asset {asset}"))?;
        let licensee = web::text(form, "licensee").trim().to_owned();
        if licensee.is_empty() {
            return Err("name the licensee: the person or company the license is for".into());
        }
        let channels = desk::list(&web::text(form, "channels"));
        let (price, uses, term, territory, expires, kind) = quote(&a, form, tick)?;
        if kind == "rights-managed"
            && self.licenses.values().any(|l| {
                l.asset == asset
                    && l.status == "valid"
                    && l.kind == "rights-managed"
                    && (l.expires_tick == 0 || l.expires_tick > tick)
                    && l.uses == uses
                    && (l.territory == territory
                        || l.territory == "worldwide"
                        || territory == "worldwide")
            })
        {
            return Err(format!(
                "\"{}\" is licensed exclusively for that use and territory until the current license ends",
                a.title
            ));
        }
        self.next_license = self.next_license.max(1);
        let n = self.next_license;
        self.next_license += 1;
        let code = desk::code(&[instance, asset, &n.to_string()], 8).to_uppercase();
        let id = format!("LIC-{}-{}", &code[..4], &code[4..]);
        self.licenses.insert(
            id.clone(),
            License {
                id: id.clone(),
                asset: asset.to_owned(),
                asset_title: a.title.clone(),
                licensee,
                buyer: actor.to_owned(),
                kind,
                uses,
                channels,
                territory,
                term,
                issued_tick: tick,
                expires_tick: expires,
                price_cents: price,
                attribution: if a.model == "cc-by" {
                    a.credit()
                } else {
                    String::new()
                },
                status: "valid".into(),
            },
        );
        Ok(id)
    }
}

// ---------------------------------------------------------------------------------
// The sound: a melody from the track's id, as integer triangle waves.

/// Pentatonic pitches in millihertz, A3 to A5.
const PITCHES: [u64; 11] = [
    220_000, 261_626, 293_665, 329_628, 391_995, 440_000, 523_251, 587_330, 659_255, 783_991,
    880_000,
];

pub fn samples(a: &Asset) -> Vec<i16> {
    let rate = u64::from(a.rate.max(8000));
    let total = (a.seconds.clamp(1, 120) * rate) as usize;
    let beat = (rate * 60 / u64::from(a.bpm.clamp(40, 240))) as usize;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in a.id.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mut out = Vec::with_capacity(total);
    let mut phase: u32 = 0;
    let mut bass: u32 = 0;
    let mut inc = 0u64;
    let mut bass_inc = 0u64;
    for i in 0..total {
        let in_beat = i % beat;
        if in_beat == 0 {
            h = h
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let pitch = PITCHES[((h >> 33) % PITCHES.len() as u64) as usize];
            inc = (pitch << 32) / (rate * 1000);
            bass_inc = ((PITCHES[(i / beat / 4) % 3] / 2) << 32) / (rate * 1000);
        }
        phase = phase.wrapping_add(inc as u32);
        bass = bass.wrapping_add(bass_inc as u32);
        let tri = |p: u32| -> i64 {
            let p = i64::from(p >> 16);
            (if p < 32_768 { p } else { 65_535 - p }) * 2 - 32_767
        };
        // A short attack and a decay over the beat.
        let attack = (rate / 200) as usize;
        let env = if in_beat < attack {
            in_beat as i64 * 1000 / attack as i64
        } else {
            1000 - (in_beat as i64 * 600 / beat as i64)
        };
        let v = tri(phase) * 9 / 32 * env / 1000 + tri(bass) * 5 / 32;
        out.push(v.clamp(-32_767, 32_767) as i16);
    }
    out
}

fn wav(a: &Asset) -> Vec<u8> {
    cw_video::wav::encode(&cw_video::wav::Pcm {
        rate: a.rate.max(8000),
        samples: samples(a),
    })
}

// ---------------------------------------------------------------------------------
// Pages.

fn shell<'a>(s: &'a StockState, actor: &'a str) -> Shell<'a> {
    Shell {
        brand: &s.brand,
        mark: "◆",
        skin: &s.skin,
        theme: &s.theme,
        actor,
        nav: vec![
            ("nav-library", "/".into(), "Library"),
            ("nav-licenses", "/licenses".into(), "My licenses"),
        ],
    }
}

fn model_words(model: &str) -> &'static str {
    match model {
        "royalty-free" => "Royalty-free",
        "rights-managed" => "Rights-managed",
        _ => "Creative Commons BY",
    }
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

fn library(s: &StockState, actor: &str, q: &str) -> Result<HttpResponse> {
    let needle = q.trim().to_lowercase();
    let hits: Vec<&Asset> = s
        .assets
        .values()
        .filter(|a| {
            needle.is_empty()
                || format!("{} {} {}", a.title, a.artist, a.tags.join(" "))
                    .to_lowercase()
                    .contains(&needle)
        })
        .collect();
    let table = el("table")
        .id("assets")
        .child(
            el("tr")
                .child(el("th").text("Title"))
                .child(el("th").text("Type"))
                .child(el("th").text("License"))
                .child(el("th").class("num").text("From")),
        )
        .each(hits, |a| {
            el("tr")
                .child(
                    el("td")
                        .child(link(
                            &format!("asset-{}", a.id),
                            format!("/assets/{}", a.id),
                            a.title.as_str(),
                        ))
                        .child(el("p").class("muted").text(format!(
                            "{} · {}",
                            a.artist,
                            a.tags.join(", ")
                        ))),
                )
                .child(el("td").text(format!("{} · {}", a.kind, clock(a.seconds))))
                .child(el("td").text(model_words(&a.model)))
                .child(el("td").class("num").text(if a.model == "cc-by" {
                    "Free".to_owned()
                } else {
                    money(a.price_cents as i64)
                }))
        });
    shell(s, actor).page(
        "Library",
        "nav-library",
        vec![
            head(
                &s.brand,
                "Licensed music, footage and photos for productions",
            ),
            div("card").child(
                form("search", "/", "get")
                    .child(field("search-q", "q", "Search", q))
                    .child(button("search-submit", "Search")),
            ),
            div("card").child(table),
        ],
    )
}

fn clock(s: u64) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

fn asset_page(s: &StockState, actor: &str, a: &Asset) -> Result<HttpResponse> {
    let mut f = form("license", format!("/assets/{}/license", a.id), "post")
        .child(field(
            "license-licensee",
            "licensee",
            "Licensee (person or company)",
            "",
        ))
        .child(field_hint(
            "license-channels",
            "channels",
            "Channels",
            "",
            "Where it will be used: channel names or handles, separated by commas",
        ));
    match a.model.as_str() {
        "royalty-free" => {
            f = f.child(
                div("field")
                    .child(el("p").class("label").text("License"))
                    .child(radio(
                        "tier-standard",
                        "tier",
                        "standard",
                        &format!("Standard — {}", money(a.price_cents as i64)),
                        true,
                    ))
                    .child(radio(
                        "tier-extended",
                        "tier",
                        "extended",
                        &format!("Extended — {}", money(a.price_cents as i64 * 5)),
                        false,
                    )),
            );
        }
        "rights-managed" => {
            f = f
                .child(
                    div("field")
                        .child(el("p").class("label").text("Use"))
                        .child(radio(
                            "use-online-video",
                            "use",
                            "online-video",
                            "Online video",
                            true,
                        ))
                        .child(radio(
                            "use-broadcast",
                            "use",
                            "broadcast",
                            "Broadcast",
                            false,
                        ))
                        .child(radio(
                            "use-advertising",
                            "use",
                            "advertising",
                            "Advertising",
                            false,
                        )),
                )
                .child(
                    div("field")
                        .child(el("p").class("label").text("Term"))
                        .child(radio("term-1y", "term", "1y", "1 year", true))
                        .child(radio("term-3y", "term", "3y", "3 years", false))
                        .child(radio(
                            "term-perpetual",
                            "term",
                            "perpetual",
                            "Perpetual",
                            false,
                        )),
                )
                .child(
                    div("field")
                        .child(el("p").class("label").text("Territory"))
                        .child(radio(
                            "territory-us",
                            "territory",
                            "us",
                            "United States",
                            true,
                        ))
                        .child(radio(
                            "territory-worldwide",
                            "territory",
                            "worldwide",
                            "Worldwide",
                            false,
                        )),
                );
        }
        _ => {
            f = f.child(
                el("p")
                    .class("hint")
                    .text(format!("Credit required: {}", a.credit())),
            );
        }
    }
    f = f.child(button(
        "license-submit",
        if a.model == "cc-by" {
            "Get license"
        } else {
            "License"
        },
    ));
    let mut facts = el("dl")
        .class("kv")
        .child(el("dt").text("Artist"))
        .child(el("dd").text(a.artist.as_str()))
        .child(el("dt").text("Length"))
        .child(el("dd").text(clock(a.seconds)))
        .child(el("dt").text("License model"))
        .child(el("dd").id("model").text(model_words(&a.model)))
        .child(el("dt").text("Price"))
        .child(el("dd").id("price").text(if a.model == "cc-by" {
            "Free with attribution".to_owned()
        } else {
            format!("from {}", money(a.price_cents as i64))
        }));
    if a.content_id {
        facts = facts
            .child(el("dt").text("Content ID"))
            .child(el("dd").id("content-id").text(
                "Registered. Uploads that use it are claimed; cite your license certificate to release the claim.",
            ));
    }
    shell(s, actor).page(
        &a.title,
        "nav-library",
        vec![
            head(&a.title, &format!("{} · {}", a.artist, a.kind)),
            div("card").child(facts),
            div("card")
                .child(el("h2").text("License this track"))
                .child(f),
        ],
    )
}

fn certificate(s: &StockState, actor: &str, l: &License, origin: &str) -> Result<HttpResponse> {
    let url = format!("{origin}/licenses/{}.json", l.id);
    let row = |id: &str, k: &str, v: String| [el("dt").text(k), el("dd").id(id).text(v)];
    let mut kv = el("dl").class("kv");
    for pair in [
        row("license-id", "Certificate", l.id.clone()),
        row(
            "license-asset",
            "Asset",
            format!("{} ({})", l.asset_title, l.asset),
        ),
        row("license-licensee", "Licensee", l.licensee.clone()),
        row("license-type", "License", l.kind.clone()),
        row("license-uses", "Uses", l.uses.join(", ")),
        row(
            "license-channels",
            "Channels",
            if l.channels.is_empty() {
                "Any".into()
            } else {
                l.channels.join(", ")
            },
        ),
        row("license-territory", "Territory", l.territory.clone()),
        row(
            "license-term",
            "Term",
            if l.expires_tick == 0 {
                l.term.clone()
            } else {
                format!("{} (until {})", l.term, civil::civil(l.expires_tick).date())
            },
        ),
        row(
            "license-issued",
            "Issued",
            civil::civil(l.issued_tick).stamp(),
        ),
        row("license-price", "Fee", money(l.price_cents as i64)),
        row("license-status", "Status", l.status.clone()),
    ] {
        kv = kv.children(pair);
    }
    if !l.attribution.is_empty() {
        kv = kv.children(row(
            "license-attribution",
            "Credit line (required)",
            l.attribution.clone(),
        ));
    }
    shell(s, actor).page(
        &format!("License {}", l.id),
        "nav-licenses",
        vec![div("certificate")
            .id("certificate")
            .child(el("h1").text(format!("{} license certificate", s.brand)))
            .child(kv)
            .child(
                el("p")
                    .child(span("muted").text("Verify: "))
                    .child(span("mono").id("license-url").text(url)),
            )
            .child(el("p").child(link(
                "download",
                format!("/download/{}", l.id),
                "Download the licensed file",
            )))],
    )
}

fn certificate_json(l: &License) -> Value {
    json!({
        "id": l.id, "asset": l.asset, "asset_title": l.asset_title, "licensee": l.licensee,
        "type": l.kind, "uses": l.uses, "channels": l.channels, "territory": l.territory,
        "term": l.term, "issued_tick": l.issued_tick, "expires_tick": l.expires_tick,
        "attribution": l.attribution, "status": l.status,
    })
}

impl Service for StockService {
    fn kind(&self) -> &str {
        "stock"
    }
    fn initialize(&self, initial: Value, _: &ServiceContext) -> Result<Value> {
        let gated = web::shape(initial, &["theme", "assets", "licenses"], &[])?;
        web::theme(&gated)?;
        let mut s: StockState = web::load(&gated)?;
        if s.brand.is_empty() {
            s.brand = "Stock".into();
        }
        if s.skin.is_empty() {
            s.skin = desk::slug(&s.brand);
        }
        for (id, a) in s.assets.iter_mut() {
            a.id = id.clone();
            if !MODELS.contains(&a.model.as_str()) {
                return Err(cw_protocol::SimError::invalid(format!(
                    "asset {id}: model must be one of {}",
                    MODELS.join(", ")
                )));
            }
            if a.kind.is_empty() {
                a.kind = "music".into();
            }
            if a.rate == 0 {
                a.rate = 22_050;
            }
            if a.seconds == 0 {
                a.seconds = 8;
            }
            if a.bpm == 0 {
                a.bpm = 120;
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
        let mut s: StockState = web::load(state)?;
        let actor = c.actor.as_str();
        let path = web::path(r);
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let origin = url::Url::parse(&r.url)
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or_default();
        if r.method == "GET" {
            return match parts.as_slice() {
                [""] => library(&s, actor, &web::query(r, "q").unwrap_or_default()),
                ["assets", id] => match s.assets.get(*id) {
                    Some(a) => asset_page(&s, actor, a),
                    None => web::error(404, "asset not found"),
                },
                ["licenses"] => {
                    let mine: Vec<&License> =
                        s.licenses.values().filter(|l| l.buyer == actor).collect();
                    shell(&s, actor).page(
                        "My licenses",
                        "nav-licenses",
                        vec![
                            head("My licenses", "Certificates for everything you licensed"),
                            div("card").child(if mine.is_empty() {
                                el("p")
                                    .id("licenses-empty")
                                    .class("empty")
                                    .text("No licenses yet.")
                            } else {
                                el("ul").class("list").id("licenses").each(mine, |l| {
                                    el("li")
                                        .child(link(
                                            &format!("cert-{}", l.id),
                                            format!("/licenses/{}", l.id),
                                            l.id.as_str(),
                                        ))
                                        .child(span("").text(format!(
                                            "{} · {} · {}",
                                            l.asset_title, l.kind, l.licensee
                                        )))
                                })
                            }),
                        ],
                    )
                }
                ["licenses", id] => {
                    if let Some(id) = id.strip_suffix(".json") {
                        return match s.licenses.get(id) {
                            Some(l) => HttpResponse::json(200, &certificate_json(l)),
                            None => web::error(404, "no such license certificate"),
                        };
                    }
                    match s.licenses.get(*id) {
                        Some(l) => certificate(&s, actor, l, &origin),
                        None => web::error(404, "no such license certificate"),
                    }
                }
                ["download", id] => match s.licenses.get(*id) {
                    Some(l) if l.status == "valid" && l.buyer == actor => {
                        match s.assets.get(&l.asset) {
                            Some(a) => Ok(desk::typed(200, "audio/wav", wav(a))),
                            None => web::error(404, "asset not found"),
                        }
                    }
                    Some(_) => web::error(403, "only the buyer of a valid license can download"),
                    None => web::error(404, "no such license"),
                },
                ["reference", file] => {
                    let id = file.strip_suffix(".wav").unwrap_or(file);
                    match s.assets.get(id).filter(|a| a.content_id) {
                        Some(a) => Ok(desk::typed(200, "audio/wav", wav(a))),
                        None => web::error(404, "no reference for that asset"),
                    }
                }
                _ => web::error(404, "route not found"),
            };
        }
        if r.method != "POST" {
            return web::error(405, "method not allowed");
        }
        let form = web::body(r)?;
        match parts.as_slice() {
            ["assets", id, "license"] => match s.license(id, actor, &form, c.tick, &c.instance) {
                Ok(lic) => {
                    let out = certificate_json(&s.licenses[&lic]);
                    web::save(state, &s)?;
                    if desk::submitted(r) {
                        Ok(desk::see_other(&format!("/licenses/{lic}")))
                    } else {
                        HttpResponse::json(200, &out)
                    }
                }
                Err(e) => desk::refuse(&shell(&s, actor), r, &e, &format!("/assets/{id}")),
            },
            _ => web::error(404, "route not found"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ctx(actor: &str) -> ServiceContext {
        ServiceContext {
            actor: actor.into(),
            source: "m".into(),
            tick: 5,
            seed: 1,
            instance: "stock".into(),
        }
    }
    pub fn seed() -> Value {
        json!({"brand": "Shutterstock", "assets": {
            "brightside": {"title": "Bright Side", "artist": "Ambient Works", "model": "royalty-free",
                           "price_cents": 4900, "content_id": true, "seconds": 6, "tags": ["upbeat"]},
            "nightdrive": {"title": "Night Drive", "artist": "Kilo", "model": "rights-managed",
                           "price_cents": 20000},
            "fieldnotes": {"title": "Field Notes", "artist": "Ola", "model": "cc-by"}
        }})
    }
    fn post(state: &mut Value, actor: &str, url: &str, body: Value) -> HttpResponse {
        let mut r = HttpRequest::get(url);
        r.method = "POST".into();
        r.body = serde_json::to_vec(&body).unwrap();
        StockService.handle(state, &ctx(actor), &r).unwrap()
    }
    fn get(state: &mut Value, actor: &str, url: &str) -> HttpResponse {
        StockService
            .handle(state, &ctx(actor), &HttpRequest::get(url))
            .unwrap()
    }
    #[test]
    fn licenses_are_priced_by_model_and_certified() {
        let mut s = StockService.initialize(seed(), &ctx("a")).unwrap();
        let r = post(
            &mut s,
            "kenji",
            "http://shutterstock.com/assets/brightside/license",
            json!({"licensee": "Lantern Media", "channels": "Lantern Media, @lanternmedia"}),
        );
        assert_eq!(r.status, 200);
        let lic: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(lic["type"], "royalty-free standard");
        assert_eq!(lic["uses"][0], "online-video");
        let id = lic["id"].as_str().unwrap().to_owned();
        assert!(id.starts_with("LIC-"));
        let cert = get(
            &mut s,
            "anyone",
            &format!("http://shutterstock.com/licenses/{id}.json"),
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&cert.body).unwrap()["licensee"],
            "Lantern Media"
        );
        // The buyer downloads the track, a stranger can't; the reference is public.
        let dl = get(
            &mut s,
            "kenji",
            &format!("http://shutterstock.com/download/{id}"),
        );
        let pcm = cw_video::wav::decode(&dl.body).unwrap();
        assert_eq!(pcm.samples.len(), 6 * 22_050);
        assert_eq!(
            get(
                &mut s,
                "bob",
                &format!("http://shutterstock.com/download/{id}")
            )
            .status,
            403
        );
        assert_eq!(
            get(
                &mut s,
                "x",
                "http://shutterstock.com/reference/brightside.wav"
            )
            .body,
            dl.body
        );
        // Rights-managed: priced by use, term and territory, and exclusive.
        let rm = post(
            &mut s,
            "kenji",
            "http://shutterstock.com/assets/nightdrive/license",
            json!({"licensee": "Lantern", "use": "broadcast", "term": "3y", "territory": "worldwide"}),
        );
        let rm: Value = serde_json::from_slice(&rm.body).unwrap();
        assert_eq!(
            s["licenses"][rm["id"].as_str().unwrap()]["price_cents"],
            20000 * 4 * 2 * 5 / 2
        );
        let again = post(
            &mut s,
            "bob",
            "http://shutterstock.com/assets/nightdrive/license",
            json!({"licensee": "Other", "use": "broadcast", "territory": "us"}),
        );
        assert_eq!(again.status, 400);
        let cc = post(
            &mut s,
            "kenji",
            "http://shutterstock.com/assets/fieldnotes/license",
            json!({"licensee": "L"}),
        );
        let cc: Value = serde_json::from_slice(&cc.body).unwrap();
        assert_eq!(cc["attribution"], "\"Field Notes\" by Ola (CC BY 4.0)");
    }
    #[test]
    fn every_page_is_strict_html() {
        let mut s = StockService.initialize(seed(), &ctx("a")).unwrap();
        post(
            &mut s,
            "kenji",
            "http://shutterstock.com/assets/brightside/license",
            json!({"licensee": "L"}),
        );
        let id = s["licenses"]
            .as_object()
            .unwrap()
            .keys()
            .next()
            .unwrap()
            .clone();
        for url in [
            "/",
            "/?q=bright",
            "/assets/brightside",
            "/assets/nightdrive",
            "/assets/fieldnotes",
            "/licenses",
            &format!("/licenses/{id}"),
        ] {
            let r = get(&mut s, "kenji", &format!("http://shutterstock.com{url}"));
            assert_eq!(r.status, 200, "{url}");
            cw_service_common::html::validate_strict(&String::from_utf8(r.body).unwrap())
                .unwrap_or_else(|e| panic!("{url}: {e:?}"));
        }
    }
}
