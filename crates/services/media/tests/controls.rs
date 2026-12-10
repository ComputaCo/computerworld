//! No dead controls. Every page of every skin is swept: every link is followed, every form
//! and `formaction` is probed against the service's own router, and every page is audited on
//! its own for the subtler lies — a decorative `<button>`, a field outside a form, a fake
//! `role`, an inert element drawn with a pointer cursor or lighting up under one.
//!
//! The sweep only sees this site. A link that leaves it is checked in the second test: it
//! has to name a host some site in this world actually answers on.
use cw_sdk::{Service, ServiceContext};
use cw_service_common::audit::Sweep;
use cw_service_common::testkit::{self, site};
use cw_service_media::MediaService;
use serde_json::Value;

const ACTORS: [&str; 2] = ["alice", "bob"];
const SITES: [&str; 8] = [
    "youtube",
    "netflix",
    "twitch",
    "vimeo",
    "tiktok",
    "spotify",
    "soundcloud",
    "youtube-music",
];
const SERVICE: MediaService = MediaService;
const INSTANCE: &str = "media";

fn ctx(actor: &str) -> ServiceContext {
    testkit::ctx(actor, INSTANCE)
}
fn caller<'a>(
    state: &'a mut Value,
    actor: &'a str,
    host: &'a str,
) -> impl FnMut(&str, &str) -> (u16, String) + 'a {
    testkit::caller(&SERVICE, INSTANCE, state, actor, host)
}

/// Where a sweep starts, per mode. Everything else is reached by following links.
fn seeds(mode: &str) -> &'static [&'static str] {
    match mode {
        "audio" => &["/", "/search", "/collection", "/queue", "/lyrics"],
        "music" => &["/", "/explore", "/library", "/search"],
        _ => &["/", "/results", "/playlists"],
    }
}
/// Links that may land on the page they sit on, because the real product's do too.
const ALLOW_SELF: &[&str] = &["chrome-home", "topbar-logo", "topbar-home"];

fn load(name: &str) -> (String, String, Value) {
    let file = site(name);
    let host = file["domains"][0].as_str().unwrap().to_ascii_lowercase();
    let mode = file["initial_state"]["mode"]
        .as_str()
        .unwrap_or("video")
        .to_owned();
    let state = MediaService
        .initialize(file["initial_state"].clone(), &ctx("alice"))
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    (host, mode, state)
}
#[test]
fn no_page_of_any_seeded_site_draws_a_control_that_cannot_act() {
    for name in SITES {
        let (host, mode, seed) = load(name);
        for actor in ACTORS {
            let mut state = seed.clone();
            let mut call = caller(&mut state, actor, &host);
            let faults = Sweep::new(seeds(&mode), &mut call)
                .allow_self(ALLOW_SELF)
                .run();
            assert!(
                faults.is_empty(),
                "{name} as {actor}:\n  {}",
                faults.join("\n  ")
            );
        }
    }
}

/// The pages that carry a link off the site: a description or an about text with a URL in it.
fn off_site_pages(mode: &str, seed: &Value) -> Vec<String> {
    let mut out: Vec<String> = seeds(mode).iter().map(|s| (*s).to_owned()).collect();
    for id in seed["items"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, _)| k)
    {
        if mode == "video" {
            out.push(format!("/watch?v={id}"));
        }
        // `/track/<id>` is a page on every mode: the item with its own controls.
        if mode != "music" {
            out.push(format!("/track/{id}"));
        }
    }
    for id in seed["channels"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, _)| k)
    {
        out.push(match mode {
            "music" => format!("/channel/{id}"),
            _ => format!("/artist/{id}"),
        });
    }
    out
}

#[test]
fn a_link_that_leaves_the_site_names_a_host_this_world_answers_on() {
    testkit::assert_off_site_links_answer(&SERVICE, INSTANCE, &SITES, |seed: &Value| {
        off_site_pages(seed["mode"].as_str().unwrap_or("video"), seed)
    });
}

/// A control with nothing to fill in — like, follow, vote, join, save, remove, checkout —
/// must not merely avoid a 404: pressing it has to work. Every form whose fields are all
/// hidden or already filled is submitted with exactly what the page put in it, on a scratch
/// copy of the state, and the answer has to be a page rather than a refusal.
#[test]
fn every_control_that_needs_no_typing_works_when_it_is_pressed() {
    testkit::assert_ready_controls_work(
        &SERVICE,
        INSTANCE,
        &SITES,
        &ACTORS,
        |seed: &Value| off_site_pages(seed["mode"].as_str().unwrap_or("video"), seed),
        20,
    );
}
