//! The studio over HTTP: the delivery folder a pipeline writes to, the Studio pages and
//! forms, a JSON read of each upload, and the timers and replies the clock brings back.
use super::*;
use cw_protocol::HttpResponse;
use cw_service_common as web;

/// Whether a request is the studio's rather than the catalogue's.
pub fn owns(r: &HttpRequest) -> bool {
    let path = web::path(r);
    let host = desk::host(r);
    path == "/studio"
        || path.starts_with("/studio/")
        || path.starts_with("/dropbox/")
        || host.starts_with("studio.")
        || host.starts_with("upload.")
}

fn json(value: &Value) -> Result<ServiceTransition> {
    Ok(ServiceTransition {
        response: HttpResponse::json(200, value)?,
        effects: vec![],
    })
}
fn reply(response: Result<HttpResponse>) -> Result<ServiceTransition> {
    Ok(ServiceTransition {
        response: response?,
        effects: vec![],
    })
}

pub fn route(
    state: &mut Value,
    ctx: &ServiceContext,
    r: &HttpRequest,
) -> Result<ServiceTransition> {
    let mut path = web::path(r);
    let host = desk::host(r);
    if (host.starts_with("studio.") || host.starts_with("upload."))
        && !path.starts_with("/studio")
        && !path.starts_with("/dropbox/")
    {
        path = format!("/studio{}", path.trim_end_matches('/'));
    }
    let parts: Vec<String> = path
        .trim_matches('/')
        .split('/')
        .map(|p| {
            url::form_urlencoded::parse(format!("x={p}").as_bytes())
                .next()
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default()
        })
        .collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let method = r.method.to_ascii_uppercase();
    let mut studio = Studio::load(state);
    if let ["dropbox", key, rest @ ..] = parts.as_slice() {
        return dropbox(state, &mut studio, ctx, r, &method, key, rest);
    }
    let Some(channel) = channel_of(state, &ctx.actor) else {
        return reply(pages::no_channel(state, &ctx.actor));
    };
    let form = web::body(r).unwrap_or_else(|_| json!({}));
    let back = |p: &str| -> Result<ServiceTransition> {
        if desk::submitted(r) {
            Ok(ServiceTransition {
                response: desk::see_other(p),
                effects: vec![],
            })
        } else {
            json(&json!({"ok": true, "next": p}))
        }
    };
    if method == "GET" {
        let page = match parts.as_slice() {
            ["studio"] => pages::dashboard(state, &studio, &channel, &ctx.actor),
            ["studio", "videos"] => pages::content(state, &studio, &channel, &ctx.actor),
            ["studio", "videos", id] => {
                pages::video(state, &studio, &channel, &ctx.actor, id, ctx.tick)
            }
            ["studio", "claims"] => pages::claims(state, &studio, &channel, &ctx.actor),
            ["studio", "claims", id] => pages::claim(state, &studio, &channel, &ctx.actor, id),
            ["studio", "analytics"] => pages::analytics(state, &studio, &channel, &ctx.actor),
            ["studio", "earn"] => pages::earn(state, &studio, &channel, &ctx.actor),
            ["studio", "settings"] => pages::settings(state, &studio, &channel, &ctx.actor),
            ["studio", "api", "videos"] => HttpResponse::json(
                200,
                &json!(studio
                    .uploads
                    .values()
                    .filter(|u| u.channel == channel)
                    .collect::<Vec<_>>()),
            ),
            ["studio", "api", "videos", id] => match studio.owned(&channel, id) {
                Ok(u) => HttpResponse::json(200, u),
                Err(e) => web::error(404, e),
            },
            _ => web::error(404, "route not found"),
        };
        return reply(page);
    }
    if method != "POST" {
        return reply(web::error(405, "method not allowed"));
    }
    let t = |k: &str| web::text(&form, k);
    let outcome: std::result::Result<(Vec<ServiceEffect>, String), String> = match parts.as_slice()
    {
        ["studio", "keys"] => {
            studio.create_key(&channel, &ctx.actor, ctx.tick, &ctx.instance);
            Ok((vec![], "/studio/settings".into()))
        }
        // Upload from the browser: the same delivery the folder takes, with the files'
        // bytes from a multipart form.
        ["studio", "upload"] => upload(&mut studio, &channel, r, ctx),
        ["studio", "videos", id, "details"] => studio
            .update_details(state, &channel, id, &form, ctx.tick)
            .map(|_| (vec![], format!("/studio/videos/{id}"))),
        ["studio", "videos", id, "captions"] => studio
            .add_captions(
                state,
                &channel,
                id,
                &t("lang"),
                &t("file"),
                &ctx.actor,
                ctx.tick,
            )
            .map(|_| (vec![], format!("/studio/videos/{id}"))),
        ["studio", "videos", id, "visibility"] => studio
            .set_visibility(state, &channel, id, &t("visibility"), &t("at"), ctx)
            .map(|e| (e, format!("/studio/videos/{id}"))),
        ["studio", "videos", id, "appeal"] => studio
            .appeal(&channel, id, &t("explanation"), ctx)
            .map(|e| (e, format!("/studio/videos/{id}"))),
        ["studio", "claims", id, "dispute"] => studio
            .dispute(
                &channel,
                id,
                &t("reason"),
                &t("certificate"),
                &t("explanation"),
                ctx,
            )
            .map(|e| (e, format!("/studio/claims/{id}"))),
        ["studio", "earn", "settings"] => studio
            .payment_settings(&channel, &form)
            .map(|_| (vec![], "/studio/earn".into())),
        _ => return reply(web::error(404, "route not found")),
    };
    match outcome {
        Ok((effects, next)) => {
            studio.save(state)?;
            let mut t = back(&next)?;
            t.effects = effects;
            Ok(t)
        }
        Err(e) => {
            let here = format!("/{}", parts.join("/"));
            let back_to = here
                .rsplit_once('/')
                .map(|(p, _)| p.to_owned())
                .unwrap_or_else(|| "/studio".into());
            let shell = pages::shell(state, &ctx.actor);
            reply(desk::refuse(&shell, r, &e, &back_to))
        }
    }
}

fn dropbox(
    state: &mut Value,
    studio: &mut Studio,
    ctx: &ServiceContext,
    r: &HttpRequest,
    method: &str,
    key: &str,
    rest: &[&str],
) -> Result<ServiceTransition> {
    let channel = match studio.key_channel(key) {
        Ok(c) => c,
        Err(e) => return reply(web::error(403, e)),
    };
    match (method, rest) {
        ("GET", [] | ["status"]) => {
            let list: Vec<Value> = studio
                .uploads
                .values()
                .filter(|u| u.channel == channel)
                .map(|u| {
                    json!({"id": u.id, "file": u.filename, "status": u.status,
                           "failure": u.failure, "visibility": u.visibility,
                           "stages": u.stages.iter().map(|s| format!("{}: {}", s.name, s.state)).collect::<Vec<_>>(),
                           "claims": u.claims})
                })
                .collect();
            json(&json!({"channel": channel, "uploads": list}))
        }
        ("PUT" | "POST", [name]) => {
            let lower = name.to_ascii_lowercase();
            if r.body.is_empty() {
                return reply(web::error(400, format!("{name} arrived empty")));
            }
            if lower.ends_with(".wav") {
                let out = match studio.deliver_sound(&channel, name, &r.body) {
                    Ok(v) => v,
                    Err(e) => return reply(web::error(422, e)),
                };
                studio.save(state)?;
                json(&out)
            } else if lower.ends_with(".apng") || lower.ends_with(".png") {
                let (id, effects) = studio.deliver_picture(&channel, name, &r.body, ctx);
                let up = &studio.uploads[&id];
                let out = json!({"id": id, "status": up.status, "failure": up.failure,
                                 "studio": format!("/studio/videos/{id}"),
                                 "sound": up.sound.as_ref().map(|s| s.name.clone())});
                studio.save(state)?;
                Ok(ServiceTransition {
                    response: HttpResponse::json(if up_ok(&out) { 201 } else { 422 }, &out)?,
                    effects,
                })
            } else {
                reply(web::error(
                    415,
                    format!("{name}: deliver the picture as .apng and the sound as .wav"),
                ))
            }
        }
        _ => reply(web::error(405, "method not allowed")),
    }
}

/// The files of an upload form, the sound before the picture it belongs to, as the
/// folder takes them; lands on the video the last picture made.
fn upload(
    studio: &mut Studio,
    channel: &str,
    r: &HttpRequest,
    ctx: &ServiceContext,
) -> std::result::Result<(Vec<ServiceEffect>, String), String> {
    let mut files = web::uploads(r);
    if files.is_empty() {
        return Err("choose the video's files to upload".into());
    }
    files.sort_by_key(|f| !f.filename.to_ascii_lowercase().ends_with(".wav"));
    let mut effects = vec![];
    let mut last = None;
    for f in &files {
        let lower = f.filename.to_ascii_lowercase();
        if lower.ends_with(".wav") {
            studio.deliver_sound(channel, &f.filename, &f.bytes)?;
        } else if lower.ends_with(".apng") || lower.ends_with(".png") {
            let (id, more) = studio.deliver_picture(channel, &f.filename, &f.bytes, ctx);
            effects.extend(more);
            last = Some(id);
        } else {
            return Err(format!(
                "{}: upload the picture as .apng and the sound as .wav",
                f.filename
            ));
        }
    }
    let next = last
        .map(|id| format!("/studio/videos/{id}"))
        .unwrap_or_else(|| "/studio/videos".into());
    Ok((effects, next))
}

fn up_ok(v: &Value) -> bool {
    v["status"] != "failed"
}

/// The clock and the network answering the studio.
pub fn on_effect(
    state: &mut Value,
    ctx: &ServiceContext,
    token: &str,
    result: &ServiceEffectResult,
) -> Result<Vec<ServiceEffect>> {
    let Some(rest) = token.strip_prefix(TOKEN) else {
        return Ok(vec![]);
    };
    let mut studio = Studio::load(state);
    let parts: Vec<&str> = rest.split(':').collect();
    let effects = match parts.as_slice() {
        ["stage", id, n] => {
            let n: usize = n.parse().unwrap_or(usize::MAX);
            studio.stage_done(state, id, n, ctx)
        }
        ["ref", id, work] => {
            if let ServiceEffectResult::Http { result: Ok(r) } = result {
                if r.status < 300 {
                    studio.reference_arrived(id, work, &r.body);
                }
            }
            vec![]
        }
        ["publish", id] => studio.publish_due(state, id, ctx),
        ["cert", claim] => {
            studio.certificate_arrived(claim, result);
            vec![]
        }
        ["decide", claim] => studio.decide(state, claim, ctx),
        ["appeal", id] => studio.appeal_reviewed(state, id, ctx),
        ["day"] => studio.rollup(state, ctx),
        ["payout", id] => {
            studio.payout_answered(id, result);
            vec![]
        }
        _ => vec![],
    };
    studio.save(state)?;
    Ok(effects)
}
