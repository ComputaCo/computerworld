//! A phone is a supported viewport in this world, so every page of every skin has to be
//! readable on one. Each page is laid out at the two widths a phone actually has and the
//! laid-out content may not be wider than the screen: a page that overflows sideways is
//! clipped on both edges, and the text in the middle column loses its first words on every
//! line.
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext};
use cw_service_common::testkit::{self, widest_box, PHONE_WIDTHS};
use cw_service_media::MediaService;
use serde_json::Value;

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

fn ctx() -> ServiceContext {
    testkit::ctx("alice", "media")
}

#[test]
fn every_page_of_every_skin_fits_a_phone() {
    for site in SITES {
        let path = cw_service_common::reference::reference_site_path(site);
        let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let domain = file["domains"][0].as_str().unwrap().to_owned();
        let mode = file["initial_state"]["mode"]
            .as_str()
            .unwrap_or("video")
            .to_owned();
        let mut state = MediaService
            .initialize(file["initial_state"].clone(), &ctx())
            .unwrap();
        let seed = state.clone();
        let mut paths: Vec<String> = match mode.as_str() {
            "audio" => vec![
                "/".into(),
                "/search".into(),
                "/search?q=a".into(),
                "/collection".into(),
                "/queue".into(),
                "/lyrics".into(),
            ],
            "music" => vec![
                "/".into(),
                "/explore".into(),
                "/library".into(),
                "/search?q=a".into(),
            ],
            _ => vec![
                "/".into(),
                "/results?search_query=a".into(),
                "/playlists".into(),
                "/playlist?list=watch-later".into(),
            ],
        };
        for (id, _) in seed["items"].as_object().into_iter().flatten().take(4) {
            paths.push(match mode.as_str() {
                "audio" => format!("/track/{id}"),
                "music" => format!("/watch?v={id}"),
                _ => format!("/watch?v={id}"),
            });
        }
        for (id, _) in seed["channels"].as_object().into_iter().flatten().take(3) {
            paths.push(match mode.as_str() {
                "audio" => format!("/artist/{id}"),
                _ => format!("/channel/{id}"),
            });
        }
        for path in &paths {
            let url = format!("http://{domain}{path}");
            let reply = MediaService
                .handle(&mut state, &ctx(), &HttpRequest::get(&url))
                .unwrap();
            assert_eq!(reply.status, 200, "{url}");
            let body = String::from_utf8(reply.body).unwrap();
            for width in PHONE_WIDTHS {
                let (right, which) = widest_box(&body, width);
                assert!(
                    right <= f64::from(width) + 0.5,
                    "{site} {path} at {width}px wide: {which} reaches {right}px, past the edge of \
                     the screen — the page is clipped on a phone"
                );
            }
        }
    }
}
