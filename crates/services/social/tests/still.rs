//! Renders each social site's main page through the engine to `research/studies/site-stills/<site>.png`
//! (and, with `STILL_PAGES=all`, the profile, thread and inbox beside it). Ignored by default:
//! pictures for the record, not a gate.
//! `cargo test -p cw-service-social --test still -- --ignored`.
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext};
use cw_service_social::{SocialService, SocialState};
use cw_web::Viewport;
use serde_json::Value;
use std::path::PathBuf;

fn render(html: &str, file: &str, viewport: Viewport) {
    let out = cw_service_common::testkit::still_png(html, viewport);
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../research/studies/site-stills")
        .join(file);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, out).unwrap_or_else(|e| panic!("write {}: {e}", target.display()));
    println!("wrote {}", target.display());
}

#[test]
#[ignore]
fn social_site_stills() {
    let all = std::env::var("STILL_PAGES").is_ok_and(|v| v == "all");
    let ctx = ServiceContext {
        actor: "alice".into(),
        source: "alice-mac".into(),
        tick: 12,
        seed: 1,
        instance: "social".into(),
    };
    let viewport = Viewport {
        width: 1280,
        height: 800,
        scale: 1,
        zoom: 100,
    };
    for site in [
        "x-social",
        "bsky",
        "mastodon",
        "facebook",
        "instagram",
        "linkedin",
        "pinterest",
    ] {
        let path = cw_service_common::reference::reference_site_path(site);
        let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let domain = file["domains"][0].as_str().unwrap().to_owned();
        let mut state = SocialService
            .initialize(file["initial_state"].clone(), &ctx)
            .unwrap();
        let s: SocialState = serde_json::from_value(state.clone()).unwrap();
        let mut pages = vec![(format!("http://{domain}/"), format!("{site}.png"))];
        if all {
            let me = s.account_of("alice").map(|a| a.handle.clone());
            let other = s
                .accounts
                .values()
                .find(|a| a.actor.is_none())
                .map(|a| a.handle.clone())
                .unwrap();
            let post = s
                .posts
                .values()
                .find(|p| p.reply_to.is_some())
                .and_then(|p| p.reply_to.clone())
                .unwrap_or_else(|| s.posts.keys().next().unwrap().clone());
            pages.push((
                format!("http://{domain}/{other}"),
                format!("{site}-profile.png"),
            ));
            pages.push((
                format!("http://{domain}/{}/status/{post}", s.posts[&post].author),
                format!("{site}-thread.png"),
            ));
            pages.push((
                format!("http://{domain}/explore"),
                format!("{site}-explore.png"),
            ));
            if let (Some(_), Some(c)) = (me, s.inbox("alice").first()) {
                let root = if s.professional() {
                    "messaging"
                } else {
                    "messages"
                };
                pages.push((
                    format!("http://{domain}/{root}/{}", c.id),
                    format!("{site}-inbox.png"),
                ));
            }
        }
        for (url, png) in pages {
            let response = SocialService
                .handle(&mut state, &ctx, &HttpRequest::get(&url))
                .unwrap();
            assert_eq!(response.status, 200, "{url}");
            render(&String::from_utf8(response.body).unwrap(), &png, viewport);
        }
    }
}
