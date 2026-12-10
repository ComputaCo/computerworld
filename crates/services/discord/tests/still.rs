//! Renders the Discord server through the engine to `research/studies/site-stills/discord.png`.
//! Ignored by default: it is a picture for the record, not a gate.
//! `cargo test -p cw-service-discord --test still -- --ignored`.
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext};
use cw_service_discord::DiscordService;
use cw_web::Viewport;
use serde_json::Value;
use std::path::PathBuf;

fn render(html: &str, file: &str, viewport: Viewport) {
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../research/studies/site-stills")
        .join(file);
    cw_service_common::testkit::render_still(html, &target, viewport);
}

/// `CW_STILL_HTML=in.html CW_STILL_OUT=out.png`: renders a scratch page, for reproductions.
#[test]
#[ignore]
fn scratch_still() {
    let (Ok(input), Ok(out)) = (
        std::env::var("CW_STILL_HTML"),
        std::env::var("CW_STILL_OUT"),
    ) else {
        return;
    };
    let viewport = Viewport {
        width: 640,
        height: 240,
        scale: 1,
        zoom: 100,
    };
    render(&std::fs::read_to_string(input).unwrap(), &out, viewport);
}

#[test]
#[ignore]
fn discord_still() {
    let raw = std::fs::read_to_string(cw_service_common::reference::reference_site_path("discord"))
        .unwrap();
    let site: Value = serde_json::from_str(&raw).unwrap();
    let ctx = ServiceContext {
        actor: "alice".into(),
        source: "alice-mac".into(),
        tick: 60,
        seed: 1,
        instance: "discord".into(),
    };
    let mut state = DiscordService
        .initialize(site["initial_state"].clone(), &ctx)
        .unwrap();
    let viewport = Viewport {
        width: 1280,
        height: 800,
        scale: 1,
        zoom: 100,
    };
    for (url, file) in [
        (
            "http://discord.com/channels/atlas/atlas-help",
            "discord.png",
        ),
        (
            "http://discord.com/channels/atlas/general?members=0",
            "discord-general.png",
        ),
    ] {
        let response = DiscordService
            .handle(&mut state, &ctx, &HttpRequest::get(url))
            .unwrap();
        assert_eq!(response.status, 200);
        render(&String::from_utf8(response.body).unwrap(), file, viewport);
    }
}
