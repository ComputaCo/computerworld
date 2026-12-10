//! Renders the Slack workspace through the engine to `research/studies/site-stills/slack.png`
//! (and the thread view beside it). Ignored by default: a picture for the record, not a
//! gate. `cargo test -p cw-service-slack --test still -- --ignored`.
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext};
use cw_service_slack::SlackService;
use cw_web::Viewport;
use serde_json::Value;
use std::path::PathBuf;

fn render(html: &str, file: &str, viewport: Viewport) {
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../research/studies/site-stills")
        .join(file);
    cw_service_common::testkit::render_still(html, &target, viewport);
}

#[test]
#[ignore]
fn slack_stills() {
    let raw = std::fs::read_to_string(cw_service_common::reference::reference_site_path("slack"))
        .unwrap();
    let site: Value = serde_json::from_str(&raw).unwrap();
    let ctx = ServiceContext {
        actor: "alice".into(),
        source: "alice-mac".into(),
        tick: 60,
        seed: 1,
        instance: "slack".into(),
    };
    let mut state = SlackService
        .initialize(site["initial_state"].clone(), &ctx)
        .unwrap();
    let viewport = Viewport {
        width: 1280,
        height: 800,
        scale: 1,
        zoom: 100,
    };
    for (url, file) in [
        ("http://slack.com/channels/eng", "slack.png"),
        (
            "http://slack.com/channels/eng?thread=chat-1",
            "slack-thread.png",
        ),
        (
            "http://slack.com/channels/alice|bob?members=1",
            "slack-dm.png",
        ),
    ] {
        let response = SlackService
            .handle(&mut state, &ctx, &HttpRequest::get(url))
            .unwrap();
        assert_eq!(response.status, 200);
        render(&String::from_utf8(response.body).unwrap(), file, viewport);
    }
}

/// Renders the HTML file named by `STILL_HTML` to `STILL_PNG`: the tool behind the
/// minimal reproductions of what the engine draws differently.
#[test]
#[ignore]
fn repro_still() {
    let (Ok(html), Ok(png)) = (std::env::var("STILL_HTML"), std::env::var("STILL_PNG")) else {
        return;
    };
    let viewport = Viewport {
        width: 400,
        height: 200,
        scale: 1,
        zoom: 100,
    };
    render(&std::fs::read_to_string(html).unwrap(), &png, viewport);
}
