//! The creator side of a video platform, as YouTube Studio runs it: delivery, processing,
//! rights, policy, audience and money. A video site (`mode: video`) carries it under the
//! `studio` key of its state; the rest of the site is the catalogue viewers browse, and a
//! video this module publishes becomes an ordinary item there.
//!
//! - **Delivery.** A channel's upload key (Studio → Settings) lets a pipeline drop files
//!   into the channel's delivery folder over HTTP, the way a broadcaster delivers to a
//!   platform's dropbox: `PUT /dropbox/<key>/<name>.wav` brings the sound, and
//!   `PUT /dropbox/<key>/<name>.apng` the picture, whose arrival completes the delivery
//!   (`curl -T`). The platform keeps what it read from the files — size, digest, frame
//!   size, running time, the sound's fingerprint — not the files.
//! - **Processing.** A queue on the world clock: the upload is verified, transcoded to the
//!   renditions its frame size allows (SD, then HD), then checked for copyright and
//!   against the community guidelines. Each stage is a timer; a malformed file fails at
//!   the first.
//! - **Visibility.** Private until the owner says otherwise: unlisted, public, or
//!   scheduled for a moment on the world clock. Public waits for processing and for the
//!   audience setting (made for kids or not), and is refused while a claim blocks it.
//! - **Metadata.** Title (100), description (5,000), tags (500 characters in all), a
//!   thumbnail from three frames, chapters read from the description's timestamps by the
//!   platform's rules, and caption tracks in SubRip or WebVTT.
//! - **Rights.** Reference works registered by rights holders (a stock library, a label)
//!   are fetched from where they live and matched against each upload's sound. A match is
//!   a claim with the work's policy: monetize (the ad revenue goes to the claimant), track
//!   or block. A dispute cites a license; the platform fetches the certificate from the
//!   licensor, and the claimant releases or reinstates the claim when the review period
//!   ends. A reinstated claim can be appealed once; a failed appeal is a takedown and a
//!   copyright strike.
//! - **Policy.** Deterministic rules over the title, description, tags and captions:
//!   age-restriction, limited ads or removal (a removal is a strike; a channel's first is
//!   a warning). An appeal is reviewed on the clock and succeeds when the video now gives
//!   educational, documentary, scientific or artistic context the rule accepts.
//! - **Audience and money.** Once a day the audience model counts each public video's
//!   views and watch time from its channel's reach and the video's age, seeded by the
//!   instance and the video, so every run counts the same. Monetized playbacks earn the
//!   platform's CPM; the creator's share (55%) accrues to the month, a month is finalized
//!   on the 1st, and on the payout day a balance over the threshold is paid to the
//!   creator's bank account.
use cw_protocol::{HttpRequest, Result};
use cw_sdk::{ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_common::civil::{self, DAY_US};
use cw_service_common::desk;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

mod ops;
mod pages;
pub mod probe;
mod routes;
pub mod text;

pub use routes::{on_effect, owns, route};

pub const TOKEN: &str = "studio:";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Studio {
    pub policy: Policy,
    /// Upload key -> the channel it delivers to.
    pub keys: BTreeMap<String, Key>,
    /// Sounds delivered ahead of their picture, by `<channel>/<name>`.
    pub sounds: BTreeMap<String, Sound>,
    pub uploads: BTreeMap<String, Upload>,
    pub next_upload: u64,
    /// Content ID reference works.
    pub works: BTreeMap<String, Work>,
    pub claims: BTreeMap<String, Claim>,
    pub next_claim: u64,
    /// Community-guideline rules, applied in order; the first that matches decides.
    pub rules: Vec<Rule>,
    pub strikes: BTreeMap<String, Strike>,
    pub next_strike: u64,
    /// Channel -> its monetization account.
    pub partners: BTreeMap<String, Partner>,
    pub payouts: BTreeMap<String, Payout>,
    pub next_payout: u64,
    /// The first world day the audience model has not counted yet, and whether its
    /// daily timer is running.
    pub rollup_day: u64,
    pub rollup_armed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Policy {
    /// The creator's share of net ad revenue, in basis points.
    pub creator_share_bps: u64,
    /// What advertisers pay per thousand monetized playbacks, and the lower rate for
    /// audiences set as made for kids (non-personalized ads only).
    pub cpm_cents: u64,
    pub kids_cpm_cents: u64,
    /// The share of views that carry an ad.
    pub fill_bps: u64,
    /// The share of a channel's subscribers that watch a new video on its first day.
    pub reach_bps: u64,
    pub threshold_cents: u64,
    /// Day of the month payments are issued.
    pub payout_day: i64,
    /// World time to transcode one second of video to one rendition.
    pub transcode_us_per_s: u64,
    pub check_us: u64,
    pub dispute_review_us: u64,
    pub appeal_review_us: u64,
    /// Longest upload an unverified channel may deliver.
    pub max_unverified_ms: u64,
    /// The ad server whose tag fills the pre-roll slot on a monetized video, and the
    /// placement it sells.
    pub ad_host: String,
    pub ad_placement: String,
    /// Where a payment is sent: the platform's bank's ACH origination endpoint, which
    /// answers 2xx when it accepts the credit. Empty: payments are issued and wait there.
    pub payout_url: String,
    /// The platform's own account at that bank, the credits' source.
    pub payout_account: String,
    /// The originator's name a creator's bank statement shows.
    pub payer: String,
}
impl Default for Policy {
    fn default() -> Self {
        Policy {
            creator_share_bps: 5_500,
            cpm_cents: 700,
            kids_cpm_cents: 250,
            fill_bps: 6_000,
            reach_bps: 400,
            threshold_cents: 10_000,
            payout_day: 21,
            transcode_us_per_s: 500_000,
            check_us: 30_000_000,
            dispute_review_us: 30 * DAY_US,
            appeal_review_us: 3 * DAY_US,
            max_unverified_ms: 15 * 60 * 1000,
            ad_host: String::new(),
            ad_placement: String::new(),
            payout_url: String::new(),
            payout_account: String::new(),
            payer: "Video Platform Payments".into(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Key {
    pub key: String,
    pub channel: String,
    pub created_by: String,
    pub created: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Sound {
    pub name: String,
    pub bytes: u64,
    pub digest: String,
    pub rate: u32,
    pub duration_ms: u64,
    /// Aligned block hashes ([`probe::BLOCK`] samples each).
    pub blocks: Vec<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Stage {
    pub name: String,
    /// `queued`, `running`, `done` or `failed`.
    pub state: String,
    pub started: u64,
    pub finished: u64,
    pub note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Captions {
    pub lang: String,
    /// `srt` or `vtt`, as delivered.
    pub format: String,
    pub cues: Vec<Cue>,
    pub by: String,
    pub tick: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Chapter {
    pub start_s: u64,
    pub title: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Day {
    pub views: u64,
    pub watch_ms: u64,
    pub gross_cents: u64,
    pub creator_cents: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Stats {
    pub views: u64,
    pub watch_ms: u64,
    pub monetized: u64,
    pub gross_cents: u64,
    pub creator_cents: u64,
    pub claimant_cents: u64,
    /// `YYYY-MM-DD` -> that day's figures.
    pub days: BTreeMap<String, Day>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Upload {
    pub id: String,
    pub channel: String,
    pub uploader: String,
    pub created: u64,
    pub filename: String,
    pub bytes: u64,
    pub digest: String,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub duration_ms: u64,
    /// The sound delivered with it, if any.
    pub sound: Option<Sound>,
    /// `processing`, `ready` or `failed`.
    pub status: String,
    pub failure: String,
    pub stages: Vec<Stage>,
    pub renditions: Vec<String>,
    /// `private`, `unlisted`, `public` or `scheduled`, as the owner set it.
    pub visibility: String,
    pub publish_at: u64,
    pub published_at: u64,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    /// `auto-1`, `auto-2` or `auto-3`: a frame at a quarter, half or three quarters in.
    pub thumbnail: String,
    /// `yes`, `no`, or empty while the owner has not said.
    pub made_for_kids: String,
    /// The owner's wish to run ads; whether it does is [`Upload::ads`].
    pub monetize: bool,
    pub chapters: Vec<Chapter>,
    pub captions: BTreeMap<String, Captions>,
    /// Reference matches found while checking, by work, before they become claims.
    pub matches: BTreeMap<String, Match>,
    pub claims: Vec<String>,
    /// `age` (age-restricted), `limited` (limited ads), `removed`, or empty.
    pub restriction: String,
    pub restriction_rule: String,
    pub stats: Stats,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Match {
    pub work: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub reference_ms: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Work {
    pub id: String,
    pub title: String,
    pub artist: String,
    /// Who claims it: the rights holder's name.
    pub claimant: String,
    /// `monetize`, `track` or `block`.
    pub policy: String,
    /// Where the reference sound is fetched from.
    pub reference: String,
    /// The licensor's id for it, which a license certificate names.
    pub asset: String,
    /// Shortest run, in milliseconds, that counts as a match.
    pub min_ms: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Dispute {
    /// `license`, `original`, `fair-use` or `public-domain`.
    pub reason: String,
    pub certificate: String,
    pub explanation: String,
    pub filed: u64,
    pub by: String,
    /// What the license certificate said when it was fetched.
    pub evidence: Value,
    pub decided: u64,
    pub appealed: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Claim {
    pub id: String,
    pub upload: String,
    pub channel: String,
    pub work: String,
    pub claimant: String,
    pub policy: String,
    /// `active`, `disputed`, `released`, `reinstated`, `appealed` or `taken-down`.
    pub status: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub created: u64,
    pub dispute: Option<Dispute>,
    pub history: Vec<Note>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Note {
    pub tick: u64,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Rule {
    pub id: String,
    /// The policy as the notice names it: "Harmful or dangerous content".
    pub policy: String,
    /// Any of these, as a word or phrase in the title, description, tags or captions.
    pub terms: Vec<String>,
    /// `age`, `limited` or `remove`.
    pub action: String,
    /// Context that makes the same words acceptable on appeal.
    pub context: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Strike {
    pub id: String,
    pub channel: String,
    pub upload: String,
    /// `guidelines` or `copyright`.
    pub kind: String,
    pub rule: String,
    /// `warning`, `active`, `appealed`, `overturned` or `upheld`.
    pub status: String,
    pub issued: u64,
    pub expires: u64,
    pub appeal: String,
    pub appealed: u64,
    pub decided: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Month {
    pub estimated_cents: u64,
    pub finalized: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Partner {
    pub channel: String,
    /// Accepted into the partner program: its videos may run ads.
    pub enrolled: bool,
    /// Identity verified: longer uploads.
    pub verified: bool,
    pub payee: String,
    pub bank_name: String,
    pub routing: String,
    pub account: String,
    /// Finalized earnings not yet paid.
    pub balance_cents: u64,
    pub months: BTreeMap<String, Month>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Payout {
    pub id: String,
    pub channel: String,
    pub amount_cents: u64,
    /// The months it pays, `2026-09`.
    pub period: Vec<String>,
    pub payee: String,
    pub routing: String,
    pub account: String,
    pub created: u64,
    /// `issued` (waiting to be sent), `sent`, `paid` or `returned`.
    pub status: String,
    pub trace: String,
    pub note: String,
}

impl Studio {
    pub fn load(state: &Value) -> Studio {
        state
            .get("studio")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, state: &mut Value) -> Result<()> {
        state["studio"] = serde_json::to_value(self)?;
        Ok(())
    }
    fn partner(&mut self, channel: &str) -> &mut Partner {
        self.partners
            .entry(channel.to_owned())
            .or_insert_with(|| Partner {
                channel: channel.to_owned(),
                ..Partner::default()
            })
    }
}

impl Upload {
    /// Ads run when the owner wants them, the channel is a partner, no claim takes the
    /// revenue and the guidelines allow it.
    pub fn ads(&self, studio: &Studio) -> &'static str {
        if !self.monetize {
            return "off";
        }
        if !studio
            .partners
            .get(&self.channel)
            .is_some_and(|p| p.enrolled)
        {
            return "not eligible";
        }
        if self.restriction == "removed" || self.restriction == "age" {
            return "off";
        }
        if self.claims.iter().any(|c| {
            studio
                .claims
                .get(c)
                .is_some_and(|c| c.policy == "monetize" && claim_live(c))
        }) {
            return "claimed";
        }
        if self.restriction == "limited" {
            return "limited";
        }
        "on"
    }
    pub fn blocked(&self, studio: &Studio) -> bool {
        self.claims.iter().any(|c| {
            studio
                .claims
                .get(c)
                .is_some_and(|c| c.policy == "block" && claim_live(c))
        })
    }
    pub fn listed(&self) -> bool {
        !self.published_at.eq(&0) && self.visibility != "unlisted"
    }
}

/// A claim that still has its effect.
pub fn claim_live(c: &Claim) -> bool {
    matches!(
        c.status.as_str(),
        "active" | "disputed" | "reinstated" | "appealed"
    )
}

/// The channel a person may manage: the first, by id, they own or are on the team of.
pub fn channel_of(state: &Value, actor: &str) -> Option<String> {
    let channels = state.get("channels")?.as_object()?;
    channels
        .iter()
        .find(|(_, c)| {
            c.get("owner").and_then(Value::as_str) == Some(actor)
                || cw_service_common::strings(c, "team")
                    .iter()
                    .any(|m| m == actor)
        })
        .map(|(id, _)| id.clone())
}

fn rendition_ladder(height: u32) -> Vec<String> {
    let all = [144u32, 240, 360, 480, 720, 1080, 1440, 2160];
    let mut out: Vec<String> = all
        .iter()
        .filter(|h| **h <= height.max(144))
        .map(|h| format!("{h}p"))
        .collect();
    if out.is_empty() {
        out.push("144p".into());
    }
    out
}

/// The stages an upload goes through, in order.
fn stages(height: u32) -> Vec<Stage> {
    let mut names = vec!["Upload".to_owned(), "Transcode SD".to_owned()];
    if height >= 720 {
        names.push("Transcode HD".into());
    }
    names.push("Checks".into());
    names
        .into_iter()
        .map(|name| Stage {
            name,
            state: "queued".into(),
            ..Stage::default()
        })
        .collect()
}

fn schedule(delay_us: u64, token: String) -> ServiceEffect {
    ServiceEffect::Schedule {
        delay_us,
        token,
        data: Value::Null,
    }
}

fn fetch(url: &str, token: String) -> ServiceEffect {
    ServiceEffect::Http {
        request: HttpRequest::get(url),
        reply_token: token,
    }
}

impl Studio {
    pub fn key_channel(&self, key: &str) -> std::result::Result<String, String> {
        self.keys
            .get(key)
            .map(|k| k.channel.clone())
            .ok_or_else(|| "that upload key is not valid".into())
    }
    pub fn create_key(&mut self, channel: &str, actor: &str, tick: u64, instance: &str) -> String {
        let n = self.keys.len().to_string();
        let key = format!("ck_{}", desk::code(&[instance, channel, &n], 20));
        self.keys.insert(
            key.clone(),
            Key {
                key: key.clone(),
                channel: channel.to_owned(),
                created_by: actor.to_owned(),
                created: tick,
            },
        );
        key
    }

    /// A sound arriving ahead of its picture.
    pub fn deliver_sound(
        &mut self,
        channel: &str,
        name: &str,
        bytes: &[u8],
    ) -> std::result::Result<Value, String> {
        let pcm = probe::sound(bytes).map_err(|e| format!("{name}: {e}"))?;
        let stem = stem(name);
        let sound = Sound {
            name: name.to_owned(),
            bytes: bytes.len() as u64,
            digest: desk::digest(bytes),
            rate: pcm.rate,
            duration_ms: pcm.samples.len() as u64 * 1000 / u64::from(pcm.rate.max(1)),
            blocks: probe::blocks(&pcm.samples),
        };
        let out = json!({"received": name, "bytes": sound.bytes, "duration_ms": sound.duration_ms,
                         "waiting_for": format!("{stem}.apng")});
        self.sounds.insert(format!("{channel}/{stem}"), sound);
        Ok(out)
    }

    /// A picture completing a delivery: a new upload, processing from now on.
    pub fn deliver_picture(
        &mut self,
        channel: &str,
        name: &str,
        bytes: &[u8],
        ctx: &ServiceContext,
    ) -> (String, Vec<ServiceEffect>) {
        self.next_upload = self.next_upload.max(1);
        let n = self.next_upload;
        self.next_upload += 1;
        let id = desk::code(&[&ctx.instance, channel, &n.to_string()], 11);
        let stem = stem(name);
        let sound = self.sounds.remove(&format!("{channel}/{stem}"));
        let mut up = Upload {
            id: id.clone(),
            channel: channel.to_owned(),
            uploader: ctx.actor.clone(),
            created: ctx.tick,
            filename: name.to_owned(),
            bytes: bytes.len() as u64,
            digest: desk::digest(bytes),
            sound,
            status: "processing".into(),
            visibility: "private".into(),
            title: title_of(&stem),
            thumbnail: "auto-2".into(),
            monetize: true,
            ..Upload::default()
        };
        let verified = self.partners.get(channel).is_some_and(|p| p.verified);
        let checked = probe::picture(bytes).and_then(|p| {
            if !verified && p.duration_ms > self.policy.max_unverified_ms {
                Err(format!(
                    "the video is {} long; verify the channel to upload videos longer than {}",
                    text::clock_ms(p.duration_ms),
                    text::clock_ms(self.policy.max_unverified_ms)
                ))
            } else {
                Ok(p)
            }
        });
        let mut effects = vec![];
        match checked {
            Ok(p) => {
                up.width = p.width;
                up.height = p.height;
                up.frames = p.frames;
                up.duration_ms = p.duration_ms;
                up.stages = stages(p.height);
                up.renditions = rendition_ladder(p.height);
                let s = &mut up.stages[0];
                s.state = "done".into();
                s.started = ctx.tick;
                s.finished = ctx.tick;
                s.note = format!(
                    "{} received, {}×{}, {} frames",
                    desk::grouped(up.bytes),
                    p.width,
                    p.height,
                    p.frames
                );
                effects.extend(self.start_stage(&mut up, 1, ctx.tick));
            }
            Err(e) => {
                up.status = "failed".into();
                up.failure = format!("Processing abandoned: {e}");
                up.stages = stages(0);
                up.stages[0].state = "failed".into();
                up.stages[0].started = ctx.tick;
                up.stages[0].finished = ctx.tick;
                up.stages[0].note = e;
            }
        }
        self.uploads.insert(id.clone(), up);
        (id, effects)
    }

    /// Start stage `n`; a transcode takes its rendition count times the running time
    /// times the per-second rate, the checks fetch every reference work.
    fn start_stage(&mut self, up: &mut Upload, n: usize, tick: u64) -> Vec<ServiceEffect> {
        let Some(stage) = up.stages.get_mut(n) else {
            return vec![];
        };
        stage.state = "running".into();
        stage.started = tick;
        let seconds = up.duration_ms.div_ceil(1000).max(1);
        let token = format!("{TOKEN}stage:{}:{n}", up.id);
        match stage.name.as_str() {
            "Transcode SD" | "Transcode HD" => {
                let hd = stage.name.ends_with("HD");
                let count = up
                    .renditions
                    .iter()
                    .filter(|r| {
                        let h: u32 = r.trim_end_matches('p').parse().unwrap_or(0);
                        if hd {
                            h >= 720
                        } else {
                            h < 720
                        }
                    })
                    .count()
                    .max(1) as u64;
                stage.note = format!("{count} rendition(s)");
                vec![schedule(
                    seconds * count * self.policy.transcode_us_per_s.max(1),
                    token,
                )]
            }
            _ => {
                let mut effects = vec![schedule(self.policy.check_us.max(1), token)];
                if up.sound.is_some() {
                    for w in self.works.values() {
                        if !w.reference.is_empty() {
                            effects.push(fetch(
                                &w.reference,
                                format!("{TOKEN}ref:{}:{}", up.id, w.id),
                            ));
                        }
                    }
                }
                stage.note = format!("{} reference work(s)", self.works.len());
                effects
            }
        }
    }

    /// A stage's timer: it is done, and the next starts (or the upload is ready).
    fn stage_done(
        &mut self,
        state: &mut Value,
        id: &str,
        n: usize,
        ctx: &ServiceContext,
    ) -> Vec<ServiceEffect> {
        let Some(mut up) = self.uploads.remove(id) else {
            return vec![];
        };
        let mut effects = vec![];
        if up.status == "processing" && up.stages.get(n).is_some_and(|s| s.state == "running") {
            let checks = up.stages[n].name == "Checks";
            up.stages[n].state = "done".into();
            up.stages[n].finished = ctx.tick;
            if checks {
                self.finish_checks(&mut up, ctx.tick);
                up.status = "ready".into();
                effects.extend(self.maybe_publish(state, &mut up, ctx));
            } else {
                effects.extend(self.start_stage(&mut up, n + 1, ctx.tick));
            }
        }
        self.uploads.insert(id.to_owned(), up);
        effects
    }

    /// A reference work's sound, fetched while checking: match it against the upload.
    fn reference_arrived(&mut self, id: &str, work: &str, body: &[u8]) {
        let Some(w) = self.works.get(work).cloned() else {
            return;
        };
        let Some(up) = self.uploads.get_mut(id) else {
            return;
        };
        let Some(sound) = &up.sound else { return };
        let Ok(reference) = probe::sound(body) else {
            return;
        };
        if reference.rate != sound.rate {
            return;
        }
        let Some(found) = probe::scan(&reference.samples, &sound.blocks) else {
            return;
        };
        let rate = u64::from(sound.rate.max(1));
        let block = probe::BLOCK as u64;
        let ms = |samples: u64| samples * 1000 / rate;
        let run_ms = ms(found.blocks as u64 * block);
        if run_ms < w.min_ms.max(1) {
            return;
        }
        up.matches.insert(
            work.to_owned(),
            Match {
                work: work.to_owned(),
                start_ms: ms(found.first_block as u64 * block),
                end_ms: ms((found.last_block as u64 + 1) * block),
                reference_ms: ms(found.reference_at as u64),
            },
        );
    }

    fn finish_checks(&mut self, up: &mut Upload, tick: u64) {
        let found: Vec<Match> = up.matches.values().cloned().collect();
        for m in found {
            if up
                .claims
                .iter()
                .any(|c| self.claims.get(c).is_some_and(|c| c.work == m.work))
            {
                continue;
            }
            let Some(w) = self.works.get(&m.work).cloned() else {
                continue;
            };
            self.next_claim = self.next_claim.max(1);
            let cid = format!("claim-{}", self.next_claim);
            self.next_claim += 1;
            self.claims.insert(
                cid.clone(),
                Claim {
                    id: cid.clone(),
                    upload: up.id.clone(),
                    channel: up.channel.clone(),
                    work: w.id.clone(),
                    claimant: w.claimant.clone(),
                    policy: w.policy.clone(),
                    status: "active".into(),
                    start_ms: m.start_ms,
                    end_ms: m.end_ms,
                    created: tick,
                    dispute: None,
                    history: vec![Note {
                        tick,
                        text: format!(
                            "Content ID matched \"{}\" by {} at {}–{}; claimed by {} ({}).",
                            w.title,
                            w.artist,
                            text::clock_ms(m.start_ms),
                            text::clock_ms(m.end_ms),
                            w.claimant,
                            policy_words(&w.policy)
                        ),
                    }],
                },
            );
            up.claims.push(cid);
        }
        self.review_guidelines(up, tick);
    }

    /// The guideline rules over what the video says about itself. A removal is a strike.
    pub fn review_guidelines(&mut self, up: &mut Upload, tick: u64) {
        let hay = up.searchable();
        let hit = self
            .rules
            .iter()
            .find(|r| r.terms.iter().any(|t| text::has_phrase(&hay, t)))
            .cloned();
        let Some(rule) = hit else {
            if up.restriction != "removed" {
                up.restriction.clear();
                up.restriction_rule.clear();
            }
            return;
        };
        if up.restriction == "removed" {
            return;
        }
        up.restriction = rule.action.clone();
        up.restriction_rule = rule.id.clone();
        if rule.action == "remove" {
            self.strike(up, "guidelines", &rule.id, tick);
        }
    }

    fn strike(&mut self, up: &Upload, kind: &str, rule: &str, tick: u64) -> String {
        let first = !self
            .strikes
            .values()
            .any(|s| s.channel == up.channel && s.status != "overturned");
        self.next_strike = self.next_strike.max(1);
        let id = format!("strike-{}", self.next_strike);
        self.next_strike += 1;
        self.strikes.insert(
            id.clone(),
            Strike {
                id: id.clone(),
                channel: up.channel.clone(),
                upload: up.id.clone(),
                kind: kind.into(),
                rule: rule.into(),
                // A channel's first guideline violation is a warning; copyright strikes
                // count from the first.
                status: if first && kind == "guidelines" {
                    "warning".into()
                } else {
                    "active".into()
                },
                issued: tick,
                expires: tick + 90 * DAY_US,
                ..Strike::default()
            },
        );
        id
    }

    /// Publish when the owner's visibility and the upload's state allow it.
    fn maybe_publish(
        &mut self,
        state: &mut Value,
        up: &mut Upload,
        ctx: &ServiceContext,
    ) -> Vec<ServiceEffect> {
        let due = match up.visibility.as_str() {
            "public" | "unlisted" => true,
            "scheduled" => up.publish_at <= ctx.tick,
            _ => false,
        };
        if !due || up.status != "ready" || up.restriction == "removed" || up.blocked(self) {
            return vec![];
        }
        if up.visibility == "scheduled" {
            up.visibility = "public".into();
        }
        if up.published_at == 0 {
            up.published_at = ctx.tick;
        }
        self.sync_item(state, up);
        self.arm_rollup(ctx.tick)
    }

    /// The catalogue's copy of the upload: present while it may be watched.
    pub fn sync_item(&self, state: &mut Value, up: &Upload) {
        let visible = up.published_at != 0
            && up.status == "ready"
            && up.restriction != "removed"
            && !up.blocked(self)
            && matches!(up.visibility.as_str(), "public" | "unlisted");
        let items = state
            .as_object_mut()
            .expect("state is an object")
            .entry("items")
            .or_insert_with(|| json!({}));
        let Some(items) = items.as_object_mut() else {
            return;
        };
        if !visible {
            items.remove(&up.id);
            return;
        }
        let existing = items.get(&up.id).cloned().unwrap_or(Value::Null);
        let mut badges = vec![];
        if up.height >= 720 {
            badges.push(json!("HD"));
        }
        if !up.captions.is_empty() {
            badges.push(json!("CC"));
        }
        let mut item = json!({
            "id": up.id,
            "channel": up.channel,
            "title": up.title,
            "description": up.description,
            "duration_s": up.duration_ms.div_ceil(1000),
            "published": civil::civil(up.published_at).date(),
            "published_tick": up.published_at,
            "views": existing.get("views").cloned().unwrap_or(json!(0)),
            "likes": existing.get("likes").cloned().unwrap_or(json!(0)),
            "tags": up.tags,
            "badges": badges,
            "comments": existing.get("comments").cloned().unwrap_or(json!([])),
            "related": existing.get("related").cloned().unwrap_or(json!([])),
            "studio": true,
        });
        if up.visibility == "unlisted" {
            item["unlisted"] = json!(true);
        }
        if up.restriction == "age" {
            item["age_restricted"] = json!(true);
        }
        if !up.chapters.is_empty() {
            item["chapters"] = serde_json::to_value(&up.chapters).unwrap_or(Value::Null);
        }
        if let Some(c) = up.captions.values().next() {
            item["captions"] = json!(c
                .cues
                .iter()
                .map(|q| json!({"start_ms": q.start_ms, "text": q.text}))
                .collect::<Vec<_>>());
        }
        if matches!(up.ads(self), "on" | "limited")
            && !self.policy.ad_host.is_empty()
            && !self.policy.ad_placement.is_empty()
        {
            item["preroll"] = json!({"host": self.policy.ad_host,
                                         "placement": self.policy.ad_placement});
        }
        items.insert(up.id.clone(), item);
    }

    fn arm_rollup(&mut self, tick: u64) -> Vec<ServiceEffect> {
        if self.rollup_armed {
            return vec![];
        }
        self.rollup_armed = true;
        let today = tick / DAY_US;
        if self.rollup_day == 0 {
            self.rollup_day = today;
        }
        vec![schedule((today + 1) * DAY_US - tick, format!("{TOKEN}day"))]
    }

    /// The scheduled-publish timer.
    fn publish_due(
        &mut self,
        state: &mut Value,
        id: &str,
        ctx: &ServiceContext,
    ) -> Vec<ServiceEffect> {
        let Some(mut up) = self.uploads.remove(id) else {
            return vec![];
        };
        let effects = if up.visibility == "scheduled" && up.publish_at <= ctx.tick {
            self.maybe_publish(state, &mut up, ctx)
        } else {
            vec![]
        };
        self.uploads.insert(id.to_owned(), up);
        effects
    }
}

/// `launch-teaser` -> `Launch teaser`: the working title a delivery starts with.
pub fn title_of(stem: &str) -> String {
    let words = stem.replace(['-', '_'], " ");
    let mut c = words.trim().chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => "Untitled".into(),
    }
}

pub fn stem(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    match base.rsplit_once('.') {
        Some((s, _)) => s.to_owned(),
        None => base.to_owned(),
    }
}

pub fn policy_words(policy: &str) -> &'static str {
    match policy {
        "monetize" => "monetize: ads run, the revenue goes to the claimant",
        "block" => "block: the video can't be viewed",
        _ => "track: the claimant sees the video's statistics",
    }
}

impl Upload {
    /// What the guideline rules read.
    pub fn searchable(&self) -> String {
        let mut hay = format!(
            "{}\n{}\n{}",
            self.title,
            self.description,
            self.tags.join(", ")
        );
        for c in self.captions.values() {
            for q in &c.cues {
                hay.push('\n');
                hay.push_str(&q.text);
            }
        }
        hay
    }
}

#[cfg(test)]
mod tests;
