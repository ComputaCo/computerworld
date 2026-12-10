//! The studio end to end against a stock library, with a small clock standing in for the
//! kernel: timers fire in order, and HTTP effects are answered by the library at once.
use super::*;
use crate::stock::StockService;
use crate::MediaService;
use cw_protocol::HttpResponse;
use cw_sdk::Service;
use cw_service_common::html::validate_strict;

struct World {
    tube: Value,
    stock: Value,
    tick: u64,
    timers: Vec<(u64, u64, String)>,
    seq: u64,
    /// Answers for hosts the test stands in for (a bank).
    bank: Vec<HttpRequest>,
    /// Who each bank request came from.
    bank_actors: Vec<String>,
    bank_status: u16,
}

fn ctx(actor: &str, tick: u64) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: "m".into(),
        tick,
        seed: 7,
        instance: "youtube".into(),
    }
}

fn wav_of(samples: &[i16]) -> Vec<u8> {
    cw_video::wav::encode(&cw_video::wav::Pcm {
        rate: 22_050,
        samples: samples.to_vec(),
    })
}
fn apng_of(frames: usize, w: u32, h: u32) -> Vec<u8> {
    let f: Vec<cw_raster::Canvas> = (0..frames)
        .map(|i| cw_raster::Canvas::filled(w, h, [i as u8, 20, 40, 255]))
        .collect();
    cw_video::apng::encode(&f, 12).unwrap()
}

impl World {
    fn new() -> World {
        let tube = json!({
            "mode": "video", "brand": "YouTube",
            "channels": {
                "lantern": {"id": "lantern", "name": "Lantern Media", "handle": "@lanternmedia",
                            "owner": "priya", "team": ["kenji"], "subscribers": 2000000}
            },
            "items": {}, "playlists": {}, "subscriptions": {}, "likes": {}, "now_playing": {},
            "studio": {
                "policy": {"ad_host": "ads.google.com", "ad_placement": "youtube-preroll",
                           "payout_url": "http://bank.example/api/ach/originate",
                           "dispute_review_us": 2 * DAY_US, "payer": "Google LLC"},
                "works": {
                    "brightside": {"id": "brightside", "title": "Bright Side", "artist": "Ambient Works",
                                   "claimant": "Shutterstock Music", "policy": "monetize",
                                   "reference": "http://shutterstock.com/reference/brightside.wav",
                                   "asset": "brightside", "min_ms": 2000}
                },
                "rules": [{"id": "dangerous", "policy": "Harmful or dangerous content",
                           "terms": ["lithium fire", "disable the brakes"], "action": "age",
                           "context": ["safety", "educational"]}],
                "partners": {"lantern": {"channel": "lantern", "enrolled": true}}
            }
        });
        let tube = MediaService.initialize(tube, &ctx("x", 0)).unwrap();
        let stock = StockService
            .initialize(
                json!({"brand": "Shutterstock", "assets": {
                    "brightside": {"title": "Bright Side", "artist": "Ambient Works",
                                   "model": "royalty-free", "price_cents": 4900, "content_id": true,
                                   "seconds": 6}}}),
                &ctx("x", 0),
            )
            .unwrap();
        World {
            tube,
            stock,
            tick: 1_000,
            timers: vec![],
            seq: 0,
            bank: vec![],
            bank_actors: vec![],
            bank_status: 200,
        }
    }
    fn effects(&mut self, actor: &str, effects: Vec<ServiceEffect>) {
        for e in effects {
            // A request the studio makes as itself carries its principal, as the
            // kernel stamps it.
            let principal = cw_sdk::service_actor("youtube");
            let (e, actor) = match e {
                ServiceEffect::HttpAsService {
                    request,
                    reply_token,
                } => (
                    ServiceEffect::Http {
                        request,
                        reply_token,
                    },
                    principal.as_str(),
                ),
                other => (other, actor),
            };
            match e {
                ServiceEffect::Schedule {
                    delay_us, token, ..
                } => {
                    self.seq += 1;
                    self.timers.push((self.tick + delay_us, self.seq, token));
                }
                ServiceEffect::Http {
                    request,
                    reply_token,
                } => {
                    let response = if request.url.contains("shutterstock.com") {
                        StockService
                            .handle(&mut self.stock, &ctx(actor, self.tick), &request)
                            .unwrap()
                    } else {
                        self.bank.push(request);
                        self.bank_actors.push(actor.to_owned());
                        HttpResponse::json(
                            self.bank_status,
                            &json!({"id": "ach-1", "error": "R03"}),
                        )
                        .unwrap()
                    };
                    let more = MediaService
                        .on_effect(
                            &mut self.tube,
                            &ctx(actor, self.tick),
                            &reply_token,
                            &ServiceEffectResult::Http {
                                result: Ok(response),
                            },
                        )
                        .unwrap();
                    self.effects(actor, more);
                }
                ServiceEffect::Emit { .. } | ServiceEffect::HttpAsService { .. } => {}
            }
        }
    }
    fn advance(&mut self, us: u64) {
        let until = self.tick + us;
        loop {
            self.timers.sort();
            match self.timers.first().cloned() {
                Some((due, _, token)) if due <= until => {
                    self.timers.remove(0);
                    self.tick = due;
                    let more = MediaService
                        .on_effect(
                            &mut self.tube,
                            &ctx("priya", due),
                            &token,
                            &ServiceEffectResult::Timer { data: Value::Null },
                        )
                        .unwrap();
                    self.effects("priya", more);
                }
                _ => break,
            }
        }
        self.tick = until;
    }
    fn send(
        &mut self,
        actor: &str,
        method: &str,
        url: &str,
        body: Vec<u8>,
        form: bool,
    ) -> HttpResponse {
        let mut r = HttpRequest::get(url);
        r.method = method.into();
        r.body = body;
        if form {
            r.headers.insert(
                "content-type".into(),
                "application/x-www-form-urlencoded".into(),
            );
        }
        let t = MediaService
            .handle_with_effects(&mut self.tube, &ctx(actor, self.tick), &r)
            .unwrap();
        self.effects(actor, t.effects);
        t.response
    }
    fn post(&mut self, actor: &str, url: &str, fields: &[(&str, &str)]) -> HttpResponse {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish()
            .into_bytes();
        self.send(actor, "POST", url, body, true)
    }
    fn page(&mut self, actor: &str, url: &str) -> String {
        let r = self.send(actor, "GET", url, vec![], false);
        assert_eq!(r.status, 200, "{url}: {}", String::from_utf8_lossy(&r.body));
        let html = String::from_utf8(r.body).unwrap();
        validate_strict(&html).unwrap_or_else(|e| panic!("{url}: {e:?}"));
        html
    }
    fn studio(&self) -> Studio {
        Studio::load(&self.tube)
    }
}

#[test]
fn a_delivered_cut_is_processed_claimed_disputed_released_published_and_paid() {
    let mut w = World::new();
    // Kenji makes an upload key and licenses the track the cut uses.
    assert_eq!(
        w.post("kenji", "http://studio.youtube.com/keys", &[])
            .status,
        303
    );
    let key = w.studio().keys.keys().next().unwrap().clone();
    let mut lic = HttpRequest::get("http://shutterstock.com/assets/brightside/license");
    lic.method = "POST".into();
    lic.body = br#"{"licensee": "Lantern Media", "channels": "@lanternmedia"}"#.to_vec();
    let lic: Value = serde_json::from_slice(
        &StockService
            .handle(&mut w.stock, &ctx("kenji", 1), &lic)
            .unwrap()
            .body,
    )
    .unwrap();
    let cert = format!(
        "http://shutterstock.com/licenses/{}.json",
        lic["id"].as_str().unwrap()
    );
    // The cut: a second of something else, then three seconds of the licensed track.
    let track = crate::stock::samples(
        &serde_json::from_value(w.stock["assets"]["brightside"].clone()).unwrap(),
    );
    let mut mix: Vec<i16> = (0..22_050).map(|i| ((i * 7) % 300) as i16).collect();
    mix.extend_from_slice(&track[11_025..11_025 + 3 * 22_050]);
    let r = w.send(
        "kenji",
        "PUT",
        &format!("http://upload.youtube.com/dropbox/{key}/launch-teaser.wav"),
        wav_of(&mix),
        false,
    );
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let r = w.send(
        "kenji",
        "PUT",
        &format!("http://upload.youtube.com/dropbox/{key}/launch-teaser.apng"),
        apng_of(48, 64, 36),
        false,
    );
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    let id = serde_json::from_slice::<Value>(&r.body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let up = &w.studio().uploads[&id];
    assert_eq!(
        (up.status.as_str(), up.title.as_str(), up.duration_ms),
        ("processing", "Launch teaser", 3984)
    );
    assert_eq!(
        up.stages
            .iter()
            .map(|s| s.state.as_str())
            .collect::<Vec<_>>(),
        ["done", "running", "queued"]
    );
    // The producer fills in the details and asks for public before processing ends.
    let r = w.post(
        "priya",
        &format!("http://studio.youtube.com/videos/{id}/visibility"),
        &[("visibility", "public")],
    );
    assert_eq!(r.status, 400, "public needs the audience setting first");
    let desc = "The R1 launch teaser.\n0:00 Cold open\n0:12 The rover\n0:30 Pricing";
    assert_eq!(
        w.post(
            "priya",
            &format!("http://studio.youtube.com/videos/{id}/details"),
            &[
                ("title", "R1 launch teaser"),
                ("description", desc),
                ("tags", "robotics, warehouse"),
                ("made_for_kids", "no"),
                ("monetize", "on"),
                ("thumbnail", "auto-3")
            ]
        )
        .status,
        303
    );
    let srt = "1\n00:00:00,500 --> 00:00:02,000\nMeet the R1.\n\n2\n00:00:02,000 --> 00:00:03,900\nIt carries the tote.\n";
    assert_eq!(
        w.post(
            "priya",
            &format!("http://studio.youtube.com/videos/{id}/captions"),
            &[("lang", "en"), ("file", srt)]
        )
        .status,
        303
    );
    assert_eq!(
        w.post(
            "priya",
            &format!("http://studio.youtube.com/videos/{id}/visibility"),
            &[("visibility", "public")]
        )
        .status,
        303
    );
    assert!(
        w.tube["items"].get(&id).is_none(),
        "not public while processing"
    );
    w.page("priya", &format!("http://studio.youtube.com/videos/{id}"));
    // Transcode (4 s × 1 rendition × 0.5 s) then checks (30 s).
    w.advance(2_000_000);
    assert_eq!(w.studio().uploads[&id].stages[1].state, "done");
    w.advance(30_000_000);
    let s = w.studio();
    let up = &s.uploads[&id];
    assert_eq!(up.status, "ready");
    assert_eq!(up.claims.len(), 1, "{:?}", up.matches);
    let claim = up.claims[0].clone();
    assert_eq!(
        (s.claims[&claim].start_ms, s.claims[&claim].status.as_str()),
        (1021, "active")
    );
    assert_eq!(up.ads(&s), "claimed");
    assert_eq!(
        up.chapters.len(),
        0,
        "a 4-second video can't hold 3 chapters 10 s apart"
    );
    // Published anyway (a monetize claim doesn't block), with captions.
    let item = &w.tube["items"][&id];
    assert_eq!(item["title"], "R1 launch teaser");
    assert_eq!(item["badges"], json!(["CC"]));
    assert!(
        item.get("preroll").is_none(),
        "a claimed video's ads pay the claimant, not via this slot"
    );
    w.page("bob", &format!("http://youtube.com/watch?v={id}"));
    // A day of audience: the claimant takes the creator's share.
    w.advance(DAY_US);
    let s = w.studio();
    assert!(s.uploads[&id].stats.views > 0);
    assert!(s.uploads[&id].stats.claimant_cents > 0);
    assert_eq!(s.uploads[&id].stats.creator_cents, 0);
    // The dispute cites the license; the certificate is fetched now, decided at review's end.
    w.page(
        "priya",
        &format!("http://studio.youtube.com/claims/{claim}"),
    );
    assert_eq!(
        w.post(
            "priya",
            &format!("http://studio.youtube.com/claims/{claim}/dispute"),
            &[
                ("reason", "license"),
                ("certificate", &cert),
                ("explanation", "Licensed from Shutterstock for our channel.")
            ]
        )
        .status,
        303
    );
    assert_eq!(w.studio().claims[&claim].status, "disputed");
    assert_eq!(
        w.studio().claims[&claim].dispute.as_ref().unwrap().evidence["licensee"],
        "Lantern Media"
    );
    w.advance(2 * DAY_US);
    let s = w.studio();
    assert_eq!(
        s.claims[&claim].status, "released",
        "{:?}",
        s.claims[&claim].history
    );
    assert_eq!(s.uploads[&id].ads(&s), "on");
    assert_eq!(
        w.tube["items"][&id]["preroll"]["placement"],
        "youtube-preroll"
    );
    let watch = w.page("bob", &format!("http://youtube.com/watch?v={id}"));
    assert!(watch.contains("id=\"ad-youtube-preroll\""), "{watch}");
    assert!(watch
        .contains("http://ads.google.com/tag.js?slot=youtube-preroll&amp;q=robotics+warehouse"));
    assert!(
        watch.contains("It carries the tote."),
        "the transcript is on the page"
    );
    // Earnings accrue to the month, are finalized on the 1st and paid on the 21st.
    w.advance(5 * DAY_US);
    let before = w.studio().partners["lantern"].clone();
    assert!(before.months.values().any(|m| m.estimated_cents > 0));
    assert_eq!(
        w.post(
            "priya",
            "http://studio.youtube.com/earn/settings",
            &[
                ("payee", "Lantern Media LLC"),
                ("bank_name", "Northwind"),
                ("routing", "123456789"),
                ("account", "1234")
            ]
        )
        .status,
        400
    );
    assert_eq!(
        w.post(
            "priya",
            "http://studio.youtube.com/earn/settings",
            &[
                ("payee", "Lantern Media LLC"),
                ("bank_name", "Northwind"),
                ("routing", "021000021"),
                ("account", "40021234")
            ]
        )
        .status,
        303
    );
    let october = civil::tick(2026, 10, 21, 12, 0).unwrap();
    w.advance(october - w.tick);
    let s = w.studio();
    let p = &s.partners["lantern"];
    assert!(p.months["2026-09"].finalized);
    let paid: Vec<&Payout> = s.payouts.values().collect();
    assert!(p.months["2026-09"].estimated_cents >= s.policy.threshold_cents);
    assert_eq!(paid.len(), 1);
    assert_eq!(paid[0].status, "paid");
    assert_eq!(paid[0].amount_cents, p.months["2026-09"].estimated_cents);
    assert_eq!(p.balance_cents, 0);
    assert_eq!(w.bank.len(), 1);
    assert_eq!(
        w.bank_actors,
        ["service:youtube"],
        "the platform pays as itself, not as whoever's visit ran the clock"
    );
    let ach: Value = serde_json::from_slice(&w.bank[0].body).unwrap();
    assert_eq!(ach["routing"], "021000021");
    assert_eq!(
        (ach["direction"].as_str(), ach["account_number"].as_str()),
        (Some("credit"), Some("40021234"))
    );
    assert_eq!(ach["amount_cents"], paid[0].amount_cents);
    for url in [
        "/studio",
        "/studio/videos",
        "/studio/claims",
        "/studio/analytics",
        "/studio/earn",
        "/studio/settings",
    ] {
        w.page("priya", &format!("http://youtube.com{url}"));
    }
}

#[test]
fn bad_files_fail_scheduling_waits_and_guideline_appeals_need_context() {
    let mut w = World::new();
    w.post("priya", "http://youtube.com/studio/keys", &[]);
    let key = w.studio().keys.keys().next().unwrap().clone();
    let r = w.send(
        "priya",
        "PUT",
        &format!("http://youtube.com/dropbox/{key}/broken.apng"),
        b"not a video".to_vec(),
        false,
    );
    assert_eq!(r.status, 422);
    let bad = w.studio().uploads.values().next().unwrap().clone();
    assert_eq!(bad.status, "failed");
    assert!(bad.failure.contains("not a PNG"), "{}", bad.failure);
    assert_eq!(
        w.send(
            "priya",
            "PUT",
            "http://youtube.com/dropbox/nope/x.apng",
            apng_of(2, 8, 8),
            false
        )
        .status,
        403
    );
    // A silent upload with a phrase a rule restricts.
    let r = w.send(
        "priya",
        "PUT",
        &format!("http://youtube.com/dropbox/{key}/pack-teardown.apng"),
        apng_of(24, 1280, 720),
        false,
    );
    let id = serde_json::from_slice::<Value>(&r.body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        w.studio().uploads[&id].renditions,
        ["144p", "240p", "360p", "480p", "720p"]
    );
    w.post(
        "priya",
        &format!("http://youtube.com/studio/videos/{id}/details"),
        &[
            ("title", "What a lithium fire does to a battery pack"),
            ("made_for_kids", "no"),
        ],
    );
    let at = civil::civil(w.tick + 2 * DAY_US).input();
    assert_eq!(
        w.post(
            "priya",
            &format!("http://youtube.com/studio/videos/{id}/visibility"),
            &[("visibility", "scheduled"), ("at", "2026-09-01 10:00")]
        )
        .status,
        400
    );
    assert_eq!(
        w.post(
            "priya",
            &format!("http://youtube.com/studio/videos/{id}/visibility"),
            &[("visibility", "scheduled"), ("at", &at)]
        )
        .status,
        303
    );
    w.advance(DAY_US);
    let s = w.studio();
    assert_eq!(
        s.uploads[&id].stages.len(),
        4,
        "SD, then HD for a 720p source"
    );
    assert_eq!(s.uploads[&id].restriction, "age");
    assert!(w.tube["items"].get(&id).is_none(), "scheduled for tomorrow");
    w.advance(DAY_US + 1);
    assert_eq!(w.tube["items"][&id]["age_restricted"], true);
    // An appeal without context is upheld; with it (in the description) it is granted.
    assert_eq!(
        w.post(
            "priya",
            &format!("http://youtube.com/studio/videos/{id}/appeal"),
            &[("explanation", "It's fine, really.")]
        )
        .status,
        303
    );
    w.advance(4 * DAY_US);
    assert_eq!(w.studio().uploads[&id].restriction, "age");
    assert!(w.studio().strikes.values().any(|s| s.status == "upheld"));
    w.post(
        "priya",
        &format!("http://youtube.com/studio/videos/{id}/details"),
        &[(
            "description",
            "A fire-safety demonstration for warehouse staff.",
        )],
    );
    assert_eq!(
        w.post(
            "priya",
            &format!("http://youtube.com/studio/videos/{id}/appeal"),
            &[("explanation", "This is a safety training video.")]
        )
        .status,
        303
    );
    w.advance(4 * DAY_US);
    assert_eq!(w.studio().uploads[&id].restriction, "");
    assert!(w.tube["items"][&id].get("age_restricted").is_none());
    // Someone outside the channel sees no studio.
    let html = w.page("bob", "http://studio.youtube.com/");
    assert!(html.contains("don't manage a channel"));
}

#[test]
fn a_returned_payment_goes_back_to_the_balance() {
    let mut s = Studio::default();
    s.partners.insert(
        "c".into(),
        Partner {
            channel: "c".into(),
            enrolled: true,
            routing: "021000021".into(),
            account: "1234".into(),
            balance_cents: 25_000,
            ..Partner::default()
        },
    );
    s.policy.payout_url = "http://bank/ach".into();
    let effects = s.pay(&ctx("p", 5));
    assert_eq!(effects.len(), 1);
    assert_eq!(s.partners["c"].balance_cents, 0);
    let id = s.payouts.keys().next().unwrap().clone();
    s.payout_answered(
        &id,
        &ServiceEffectResult::Http {
            result: Ok(HttpResponse::json(422, &json!({"error": "R03 no account"})).unwrap()),
        },
    );
    assert_eq!(s.payouts[&id].status, "returned");
    assert_eq!(s.payouts[&id].note, "R03 no account");
    assert_eq!(s.partners["c"].balance_cents, 25_000);
}
