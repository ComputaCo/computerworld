//! Renders every publication's front page (and one article each) through the engine to
//! `research/studies/site-stills/<site>.png`. Ignored by default: pictures for the record, not
//! a gate. `cargo test -p cw-service-press --test still -- --ignored`; `PRESS_STILL=bbc,cnn`
//! renders only those sites.
use cw_protocol::HttpRequest;
use cw_sdk::{Service, ServiceContext};
use cw_service_press::PressService;
use cw_web::Viewport;
use serde_json::Value;
use std::path::PathBuf;

static SITES: std::sync::LazyLock<Vec<(&'static str, &'static str)>> =
    std::sync::LazyLock::new(|| {
        vec![
            (
                "nytimes",
                cw_service_common::reference::reference_site_json("nytimes"),
            ),
            (
                "bbc",
                cw_service_common::reference::reference_site_json("bbc"),
            ),
            (
                "cnn",
                cw_service_common::reference::reference_site_json("cnn"),
            ),
            (
                "reuters",
                cw_service_common::reference::reference_site_json("reuters"),
            ),
            (
                "theverge",
                cw_service_common::reference::reference_site_json("theverge"),
            ),
            (
                "arstechnica",
                cw_service_common::reference::reference_site_json("arstechnica"),
            ),
            (
                "google-news",
                cw_service_common::reference::reference_site_json("google-news"),
            ),
            (
                "medium",
                cw_service_common::reference::reference_site_json("medium"),
            ),
            (
                "substack",
                cw_service_common::reference::reference_site_json("substack"),
            ),
            (
                "alice-blog",
                include_str!("../../../../worlds/company-2026/services/alice-blog/service.json"),
            ),
            (
                "bob-blog",
                include_str!("../../../../worlds/company-2026/services/bob-blog/service.json"),
            ),
            (
                "northstar-eng",
                include_str!("../../../../worlds/company-2026/services/northstar-eng/service.json"),
            ),
        ]
    });

fn render(html: &str, file: &str, viewport: Viewport) {
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../research/studies/site-stills")
        .join(file);
    cw_service_common::testkit::render_still(html, &target, viewport);
}

#[test]
#[ignore]
fn press_site_stills() {
    // `PRESS_STILL_HTML=/path/to/page.html` renders that file instead (to `scratch.png`): the
    // way to picture a minimal reproduction of something the engine draws wrong.
    if let Ok(path) = std::env::var("PRESS_STILL_HTML") {
        let html = std::fs::read_to_string(&path).unwrap();
        render(
            &html,
            "scratch.png",
            Viewport {
                width: 400,
                height: 200,
                scale: 1,
                zoom: 100,
            },
        );
        return;
    }
    let only = std::env::var("PRESS_STILL").ok();
    let ctx = ServiceContext {
        actor: "alice".into(),
        source: "alice-mac".into(),
        tick: 1,
        seed: 1,
        instance: "press".into(),
    };
    // `PRESS_STILL_HEIGHT` renders a taller frame, to look at the foot of a long page.
    let height = std::env::var("PRESS_STILL_HEIGHT")
        .ok()
        .and_then(|h| h.parse().ok())
        .unwrap_or(1100);
    let viewport = Viewport {
        width: 1280,
        height,
        scale: 1,
        zoom: 100,
    };
    for (site, source) in SITES.iter().copied() {
        if only
            .as_deref()
            .is_some_and(|o| !o.split(',').any(|s| s == site))
        {
            continue;
        }
        let file: Value = serde_json::from_str(source).unwrap();
        let origin = format!("http://{}", file["domains"][0].as_str().unwrap());
        let mut state = PressService
            .initialize(file["initial_state"].clone(), &ctx)
            .unwrap();
        let front = PressService
            .handle(&mut state, &ctx, &HttpRequest::get(format!("{origin}/")))
            .unwrap();
        assert_eq!(front.status, 200);
        let front = String::from_utf8(front.body).unwrap();
        render(&front, &format!("{site}.png"), viewport);
        // The newest story, by the href of the first card on the front page.
        let at = front.find("class=\"card").unwrap();
        let href = front[at..]
            .split("href=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let story = PressService
            .handle(
                &mut state,
                &ctx,
                &HttpRequest::get(format!("{origin}{href}")),
            )
            .unwrap();
        assert_eq!(story.status, 200);
        render(
            &String::from_utf8(story.body).unwrap(),
            &format!("{site}-article.png"),
            viewport,
        );
    }
}
