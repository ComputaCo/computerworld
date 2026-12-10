//! A phone is a supported viewport in this world, so every page of every skin has to be
//! readable on one. Each page is laid out at the two widths a phone actually has and the
//! laid-out content may not be wider than the screen: a page that overflows sideways is
//! clipped on both edges, and the text in the middle column loses its first words on every
//! line.
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext};
use cw_service_common::testkit::{self, widest_box, PHONE_WIDTHS};
use cw_service_social::{SocialService, SocialState};
use serde_json::Value;

const SITES: [&str; 7] = [
    "x-social",
    "bsky",
    "mastodon",
    "facebook",
    "instagram",
    "linkedin",
    "pinterest",
];

fn ctx() -> ServiceContext {
    testkit::ctx("alice", "social")
}

#[test]
fn every_page_of_every_skin_fits_a_phone() {
    for site in SITES {
        let path = cw_service_common::reference::reference_site_path(site);
        let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let domain = file["domains"][0].as_str().unwrap().to_owned();
        let mut state = SocialService
            .initialize(file["initial_state"].clone(), &ctx())
            .unwrap();
        let s: SocialState = serde_json::from_value(state.clone()).unwrap();
        let other = s
            .accounts
            .values()
            .find(|a| a.actor.is_none())
            .map(|a| a.handle.clone())
            .unwrap();
        let post = s
            .posts
            .values()
            .next()
            .map(|p| (p.author.clone(), p.id.clone()))
            .unwrap();
        let mut paths = vec![
            "/".to_owned(),
            "/explore".to_owned(),
            "/search?q=a".to_owned(),
            format!("/{other}"),
            format!("/{}/status/{}", post.0, post.1),
        ];
        let root = if s.professional() {
            "/messaging"
        } else {
            "/messages"
        };
        paths.push(root.to_owned());
        if let Some(c) = s.inbox("alice").first() {
            paths.push(format!("{root}/{}", c.id));
        }
        for path in &paths {
            let url = format!("http://{domain}{path}");
            let reply = SocialService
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
