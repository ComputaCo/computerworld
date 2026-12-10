//! The `agency` service: one government office's website, back office and clock.
use crate::engine::{AgencyState, Form, Tender};
use crate::pages::{self, Shell};
use cw_protocol::{HttpRequest, HttpResponse, Result, ServiceDefinition, SimError};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_common as web;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub struct AgencyService;

fn submitted(r: &HttpRequest) -> bool {
    r.header("content-type")
        .is_some_and(|h| h.starts_with("application/x-www-form-urlencoded"))
}
fn see_other(location: &str) -> HttpResponse {
    HttpResponse {
        status: 303,
        headers: BTreeMap::from([("location".into(), location.to_owned())]),
        body: vec![],
    }
}
/// Where the error page's Go back leads: the page the failed form was on.
fn back(path: &str) -> &str {
    for suffix in ["/start", "/resubmit", "/verify", "/team", "/inspections"] {
        if let Some(p) = path.strip_suffix(suffix) {
            return if p.starts_with("/staff") { "/staff" } else { p };
        }
    }
    if path.starts_with("/staff") {
        return "/staff";
    }
    path
}
fn form_of(b: &Value) -> Form {
    b.as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        v.as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| v.to_string()),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Seed checks that catch an authoring slip at world load rather than in front of a user.
fn check(s: &AgencyState) -> std::result::Result<(), String> {
    const KINDS: &[&str] = &[
        "", "text", "name", "date", "money", "integer", "choice", "ssn", "ein", "email", "zip",
        "phone", "state", "yesno", "record",
    ];
    for (id, p) in &s.programs {
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || id.is_empty() {
            return Err(format!(
                "program id {id:?} must be letters, digits and dashes"
            ));
        }
        let mut names = vec![];
        for f in p.pages.iter().flat_map(|pg| &pg.fields) {
            if !KINDS.contains(&f.kind.as_str()) {
                return Err(format!(
                    "{id}: field {} has unknown kind {}",
                    f.name, f.kind
                ));
            }
            if f.kind == "choice" && f.choices.is_empty() {
                return Err(format!("{id}: choice field {} has no choices", f.name));
            }
            if f.kind == "record" && p.against.is_empty() {
                return Err(format!(
                    "{id}: record field {} but the program is not filed against a record",
                    f.name
                ));
            }
            if f.name.is_empty() || names.contains(&f.name) {
                return Err(format!(
                    "{id}: field names must be unique and non-empty ({:?})",
                    f.name
                ));
            }
            names.push(f.name.clone());
        }
        if !matches!(p.review.mode.as_str(), "" | "instant" | "queue" | "staff") {
            return Err(format!("{id}: unknown review mode {}", p.review.mode));
        }
        for m in &p.fee.methods {
            if !matches!(m.as_str(), "card" | "bank") {
                return Err(format!("{id}: unknown payment method {m}"));
            }
        }
        if let Some(i) = &p.issue {
            for o in &i.obligations {
                if !s.programs.contains_key(&o.program) {
                    return Err(format!(
                        "{id}: obligation names unknown program {}",
                        o.program
                    ));
                }
                if !matches!(o.every.as_str(), "month" | "quarter" | "year") {
                    return Err(format!(
                        "{id}: obligations recur every month, quarter or year, not {:?}",
                        o.every
                    ));
                }
            }
            if i.kind.is_empty() {
                return Err(format!("{id}: an issued record needs a kind"));
            }
        }
    }
    Ok(())
}

impl Service for AgencyService {
    fn kind(&self) -> &str {
        "agency"
    }
    fn initialize(&self, initial: Value, _c: &ServiceContext) -> Result<Value> {
        let gated = web::shape(
            initial,
            &["programs", "residents", "identity", "theme"],
            &["staff"],
        )?;
        web::theme(&gated)?;
        let mut s: AgencyState = web::load(&gated)?;
        check(&s).map_err(SimError::invalid)?;
        if s.mail_days == 0 {
            s.mail_days = 3;
        }
        if s.short.is_empty() {
            s.short = s.seal.clone();
        }
        Ok(serde_json::to_value(s)?)
    }
    fn initialize_in(
        &self,
        initial: Value,
        c: &ServiceContext,
        world: &[ServiceDefinition],
    ) -> Result<Value> {
        let mut v = self.initialize(initial, c)?;
        let from = v["identity"]["from"].as_str().unwrap_or("").to_owned();
        if !from.is_empty() && v["residents"].as_object().is_none_or(|m| m.is_empty()) {
            if let Some(d) = world.iter().find(|d| d.id == from) {
                v["residents"] = d
                    .initial_state
                    .get("residents")
                    .cloned()
                    .unwrap_or(json!({}));
                let s: AgencyState = web::load(&v)?;
                return Ok(serde_json::to_value(s)?);
            }
        }
        Ok(v)
    }
    fn handle(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        r: &HttpRequest,
    ) -> Result<HttpResponse> {
        Ok(self.handle_with_effects(state, c, r)?.response)
    }
    fn handle_with_effects(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        r: &HttpRequest,
    ) -> Result<ServiceTransition> {
        let mut s: AgencyState = web::load(state)?;
        let mut fx = vec![];
        let swept = s.sweep(c.tick, &mut fx);
        let response = route(&mut s, c, r, &mut fx)?;
        if r.method != "GET" || swept {
            web::save(state, &s)?;
        }
        Ok(ServiceTransition {
            response,
            effects: fx,
        })
    }
    fn on_effect(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        token: &str,
        result: &ServiceEffectResult,
    ) -> Result<Vec<ServiceEffect>> {
        let mut s: AgencyState = web::load(state)?;
        let mut fx = vec![];
        s.sweep(c.tick, &mut fx);
        match result {
            ServiceEffectResult::Http { result } if token.starts_with("verify:") => {
                let answer = result
                    .as_ref()
                    .ok()
                    .filter(|r| r.status == 200)
                    .and_then(|r| serde_json::from_slice::<Value>(&r.body).ok());
                s.on_verify(token, answer, c.tick, &mut fx);
            }
            ServiceEffectResult::Http { result } => {
                if let Some(id) = token.strip_prefix("post:") {
                    if let Some(l) = s.letters.get_mut(id) {
                        l.post = match result {
                            Ok(r) if (200..300).contains(&r.status) => "accepted".into(),
                            _ => "returned".into(),
                        };
                    }
                }
            }
            ServiceEffectResult::Timer { .. } => s.on_timer(token, c.tick, &mut fx),
        }
        web::save(state, &s)?;
        Ok(fx)
    }
}

fn route(
    s: &mut AgencyState,
    c: &ServiceContext,
    r: &HttpRequest,
    fx: &mut Vec<ServiceEffect>,
) -> Result<HttpResponse> {
    let actor = c.actor.clone();
    let actor = actor.as_str();
    let path = web::path(r);
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let q = |k: &str| web::query(r, k).unwrap_or_default();
    if r.method == "GET" {
        let sh = Shell { s, actor };
        let need_account = s.account(actor).is_none();
        return match parts.as_slice() {
            [""] => pages::home(s, actor),
            ["services", id] => match s.programs.get(*id) {
                Some(p) => pages::program(s, actor, id, p, &q("record")),
                None => sh.refused(&format!("{} offers no service called {id}.", s.name), "/"),
            },
            ["account"] => pages::account(s, actor, ""),
            ["cases", ..] | ["records", ..] | ["letters", ..] if need_account => {
                Ok(see_other("/account"))
            }
            ["cases", id, rest @ ..] => {
                let case = match s.case_of(actor, id) {
                    Ok(c) => c,
                    Err(e) => return sh.refused(&e, "/account"),
                };
                let Some(p) = s.programs.get(&case.program) else {
                    return sh.refused("unknown service", "/");
                };
                match rest {
                    [] => pages::case(s, actor, case, p, c.tick),
                    ["page", n] => match n
                        .parse::<usize>()
                        .ok()
                        .filter(|n| (1..=p.pages.len()).contains(n))
                    {
                        Some(n) => pages::form_page(s, actor, case, p, n - 1, &[]),
                        None => sh.refused("There is no such page.", &format!("/cases/{id}")),
                    },
                    ["attachments"] => pages::attachments(s, actor, case, p, &[]),
                    ["review"] => pages::review(s, actor, case, p, c.tick),
                    ["pay"] => pages::pay(s, actor, case, p),
                    ["confirmation"] => pages::confirmation(s, actor, case, p),
                    _ => web::error(404, "route not found"),
                }
            }
            ["records", n] => match s.records.get(*n) {
                Some(rec) if rec.owner == actor || rec.team.iter().any(|m| m == actor) => {
                    pages::record(s, actor, rec, c.tick)
                }
                Some(_) => sh.refused(
                    &format!("Your account is not authorised for {n}."),
                    "/account",
                ),
                None => sh.refused(&format!("There is no record {n}."), "/account"),
            },
            ["register", n] => match s.records.get(*n) {
                Some(rec)
                    if s.programs
                        .get(&rec.program)
                        .and_then(|p| p.issue.as_ref())
                        .is_some_and(|i| i.public) =>
                {
                    pages::public_record(s, actor, rec)
                }
                _ => sh.refused(&format!("There is no public record {n}."), "/search"),
            },
            ["letters"] => pages::letters(s, actor),
            ["letters", id] => pages::letter(s, actor, id),
            ["status"] => pages::status(s, actor, &q("case")),
            ["search"] if !s.register.is_empty() => pages::search(s, actor, &q("q")),
            ["name-check"] if !s.register.is_empty() => pages::name_check(s, actor, &q("name")),
            ["staff", ..] if !s.staff.iter().any(|m| m == actor) => {
                sh.refused("This page is for staff of the office.", "/")
            }
            ["staff"] => pages::staff(s, actor),
            ["staff", "cases", id] => match s.cases.get(*id) {
                Some(case) => match s.programs.get(&case.program) {
                    Some(p) => pages::staff_case(s, actor, case, p),
                    None => sh.refused("unknown service", "/staff"),
                },
                None => sh.refused(&format!("There is no case {id}."), "/staff"),
            },
            // What another office (or a script) reads: only what the public register shows.
            ["api", "records", n] => match s.records.get(*n) {
                Some(rec) => HttpResponse::json(
                    200,
                    &json!({"number": rec.number, "name": rec.name, "kind": rec.kind, "status": rec.status, "issued": rec.issued, "since": rec.date().iso()}),
                ),
                None => web::error(404, "no such record"),
            },
            ["api", "cases", id] => match s.case_of(actor, id) {
                Ok(case) => HttpResponse::json(200, case),
                Err(e) => web::error(403, e),
            },
            ["api", "me"] => HttpResponse::json(
                200,
                &json!({
                    "account": s.account(actor),
                    "records": s.records.values().filter(|x| x.owner == actor || x.team.iter().any(|m| m == actor)).collect::<Vec<_>>(),
                    "cases": s.cases.values().filter(|x| x.actor == actor).map(|x| &x.id).collect::<Vec<_>>(),
                }),
            ),
            _ => web::error(404, "route not found"),
        };
    }
    if r.method != "POST" {
        return web::error(405, "method not allowed");
    }
    let body = web::body(r)?;
    let f = form_of(&body);
    let text = |k: &str| f.get(k).cloned().unwrap_or_default();
    let tick = c.tick;
    // Each arm answers Ok(location) for Post/Redirect/Get, or Err(message) for the error page.
    let outcome: std::result::Result<String, String> = match parts.as_slice() {
        ["account"] => s
            .open_account(actor, &f, tick, fx)
            .map(|_| "/account".into()),
        ["account", "verify"] => s
            .confirm_code(actor, &text("code"))
            .map(|_| "/account".into()),
        ["services", id, "start"] => s.start(actor, id, tick).map(|case| {
            let record = text("record");
            if !record.is_empty() {
                if let (Some(p), Some(c)) = (s.programs.get(*id).cloned(), s.cases.get_mut(&case)) {
                    if let Some(rf) = p
                        .pages
                        .first()
                        .and_then(|pg| pg.fields.iter().find(|f| f.kind == "record"))
                    {
                        c.answers.insert(rf.name.clone(), record);
                    }
                }
            }
            format!("/cases/{case}/page/1")
        }),
        ["cases", id, "page", n] => {
            let n = n.parse::<usize>().unwrap_or(0);
            match s.save_page(actor, id, n.wrapping_sub(1), &f) {
                Ok(errors) if !errors.is_empty() => {
                    let case = s.cases[*id].clone();
                    let p = s.programs[&case.program].clone();
                    return pages::form_page(s, actor, &case, &p, n - 1, &errors);
                }
                Ok(_) => {
                    let case = &s.cases[*id];
                    let p = &s.programs[&case.program];
                    Ok(if n < p.pages.len() {
                        format!("/cases/{id}/page/{}", n + 1)
                    } else if !p.attachments.is_empty() {
                        format!("/cases/{id}/attachments")
                    } else if case.status == "draft" {
                        format!("/cases/{id}/review")
                    } else {
                        format!("/cases/{id}")
                    })
                }
                Err(e) => Err(e),
            }
        }
        ["cases", id, "attachments"] => match s.save_attachments(actor, id, &f) {
            Ok(errors) if !errors.is_empty() => {
                let case = s.cases[*id].clone();
                let p = s.programs[&case.program].clone();
                return pages::attachments(s, actor, &case, &p, &errors);
            }
            Ok(_) => Ok(if s.cases[*id].status == "draft" {
                format!("/cases/{id}/review")
            } else {
                format!("/cases/{id}")
            }),
            Err(e) => Err(e),
        },
        ["cases", id, "review"] => s.sign(actor, id, &text("signature"), tick, fx),
        ["cases", id, "pay"] => {
            let t = Tender {
                method: &text("method"),
                name: &text("name"),
                card: &text("card"),
                expiry: &text("expiry"),
                cvc: &text("cvc"),
                routing: &text("routing"),
                account: &text("account"),
            };
            s.pay(actor, id, &t, tick, fx)
        }
        ["cases", id, "resubmit"] => s
            .resubmit(actor, id, tick, fx)
            .map(|_| format!("/cases/{id}/confirmation")),
        ["records", n, "team"] => s
            .add_team(actor, n, &text("member"), tick)
            .map(|_| format!("/records/{n}")),
        ["records", n, "inspections"] => s
            .schedule_inspection(actor, n, &text("kind"), &text("date"), tick, fx)
            .map(|_| format!("/records/{n}")),
        ["staff", ..] if !s.staff.iter().any(|m| m == actor) => {
            Err("only staff of the office can do that".into())
        }
        ["staff", "cases", id] => {
            let comment: Vec<String> = text("comment")
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect();
            match (
                s.cases.get(*id).map(|c| c.status.clone()),
                text("decision").as_str(),
            ) {
                (None, _) => Err(format!("there is no case {id}")),
                (Some(st), _) if st != "in_review" => {
                    Err(format!("case {id} is not waiting for review"))
                }
                (_, "approve") => {
                    s.approve(id, actor, tick, fx);
                    Ok("/staff".into())
                }
                (_, "corrections") if !comment.is_empty() => {
                    s.corrections(id, comment, actor, tick, fx);
                    Ok("/staff".into())
                }
                (_, "reject") if !comment.is_empty() => {
                    s.reject(id, comment, actor, tick, fx);
                    Ok("/staff".into())
                }
                (_, "corrections" | "reject") => {
                    Err("say what is wrong: the applicant gets it in a letter".into())
                }
                (_, d) => Err(format!("unknown decision {d:?}")),
            }
        }
        ["staff", "inspections", id] => s
            .record_inspection(id, &text("result"), actor, &text("note"), tick, fx)
            .map(|_| "/staff".into()),
        _ => return web::error(404, "route not found"),
    };
    match outcome {
        Ok(next) if submitted(r) => Ok(see_other(&next)),
        Ok(next) => HttpResponse::json(200, &json!({"ok": true, "next": next})),
        Err(e) if submitted(r) => Shell { s, actor }.refused(&e, back(&path)),
        Err(e) => web::error(400, e),
    }
}
