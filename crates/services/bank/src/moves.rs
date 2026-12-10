//! Routes for the rails: the "Move money" page (ACH and wires to other banks and their
//! status), statement downloads, the bank-feed API, card disputes, and the endpoints the
//! operator and the card network call. Every network endpoint checks the calling node.
//!
//! Element ids: `ext` (`ext-account`, `ext-rail`, `ext-direction`, `ext-routing`,
//! `ext-number`, `ext-name`, `ext-amount`, `ext-memo`, `ext-go`), `moves-routing`,
//! `moves-numbers`, `moves`, `m-<id>` rows with `m-<id>-s` status and `m-<id>-r` return
//! reason, `wires`, `w-<id>`, `holds`, `h-<id>`, `disputes`, `d-<id>`; on a card purchase
//! `dispute` (`dispute-reason`, `dispute-go`); on a posted ACH debit `unauthorized`
//! (`unauthorized-go`, which returns it R10); on a statement `stmt-csv`, `stmt-txt`.
//!
//! "Send money" (`/send`) pays another customer of this bank, which is also how a shop's
//! checkout hands a buyer over to the wallet: `send-card`, `send-head`, `send-merchant`
//! (the shop being paid), `send` (`send-account`, `send-to`, `send-amount`, `send-memo`,
//! a hidden `return`, `send-go`), `send-numbers`, `crumb-pay`, and after a payment `send-done` and,
//! when the shop gave an address to go back to, `send-return`.
//!
//! "Cards" (`/cards`) and a card's device wallets are in `wallets.rs`; SEPA transfers
//! (`/sepa`) and the approval of a payment a provider asks for (`/sepa/approve`) in
//! `sepa.rs`.
use crate::rails::Body;
use crate::view::{field, tx_page, Chrome};
use crate::{sepa, wallets, BankState};
use cw_finance_rails::{AchDelivery, AuthRequest, Clearing, Dispute, SepaDelivery, Wire};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::{ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_common as web;
use cw_service_common::html::{button, div, el, form, hidden, link, span, Html};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn done(response: HttpResponse, effects: Vec<ServiceEffect>) -> Result<Option<ServiceTransition>> {
    Ok(Some(ServiceTransition { response, effects }))
}
fn attachment(content_type: &str, name: &str, body: String) -> HttpResponse {
    HttpResponse {
        status: 200,
        headers: BTreeMap::from([
            ("content-type".into(), content_type.into()),
            (
                "content-disposition".into(),
                format!("attachment; filename=\"{name}\""),
            ),
        ]),
        body: body.into_bytes(),
    }
}
fn submitted(r: &HttpRequest) -> bool {
    r.header("content-type")
        .is_some_and(|h| h.starts_with("application/x-www-form-urlencoded"))
}

/// The new routes; `None` hands the request to the original handler.
pub(crate) fn handle(
    state: &mut Value,
    c: &ServiceContext,
    r: &HttpRequest,
) -> Result<Option<ServiceTransition>> {
    let path = web::path(r);
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let method = r.method.to_ascii_uppercase();
    if c.acting_service().is_some() && parts.first() != Some(&"network") {
        return originator(state, c, r, &method, &parts);
    }
    if let Some(t) = sepa::handle(state, c, r, &method, &parts)? {
        return Ok(Some(t));
    }
    let actor = c.actor.as_str();
    if method == "GET" {
        let s: BankState = web::load(state)?;
        return match parts.as_slice() {
            ["statements", id, file] if file.ends_with(".csv") || file.ends_with(".txt") => {
                if s.account(actor, id).is_err() {
                    return done(web::error(403, "account unavailable")?, vec![]);
                }
                let (period, ext) = file.rsplit_once('.').unwrap_or((file, ""));
                let name = format!(
                    "{}-{}-{period}.{ext}",
                    crate::slug(&s.brand),
                    cw_finance_rails::last4(&s.accounts[*id].number).trim()
                )
                .replace("--", "-");
                let response = if ext == "csv" {
                    attachment(
                        "text/csv; charset=utf-8",
                        &name,
                        s.statement_csv(id, period),
                    )
                } else {
                    attachment(
                        "text/plain; charset=utf-8",
                        &name,
                        s.statement_text(id, period),
                    )
                };
                done(response, vec![])
            }
            ["moves"] => done(page(&s, actor)?, vec![]),
            ["cards"] => done(wallets::page(&s, actor, None)?, vec![]),
            ["send"] => {
                let q = |k: &str| web::query(r, k).unwrap_or_default();
                let fill = SendForm {
                    to: q("to"),
                    amount: q("amount"),
                    memo: q("memo"),
                    back: q("return"),
                    merchant: q("merchant"),
                };
                done(send_page(&s, actor, &fill, None)?, vec![])
            }
            ["api", "feed", id] => done(web::domain(s.feed(actor, id))?, vec![]),
            ["api", "ach"] => {
                let mine: Vec<_> = s
                    .ach
                    .values()
                    .filter(|a| s.account(actor, &a.account).is_ok())
                    .collect();
                done(HttpResponse::json(200, &mine)?, vec![])
            }
            ["api", "wires"] => {
                let mine: Vec<_> = s
                    .wires
                    .values()
                    .filter(|a| s.account(actor, &a.account).is_ok())
                    .collect();
                done(HttpResponse::json(200, &mine)?, vec![])
            }
            _ => Ok(None),
        };
    }
    if method != "POST" {
        return Ok(None);
    }
    let mut s: BankState = web::load(state)?;
    let mut effects = vec![];
    if parts.first() == Some(&"network") {
        let from = |peer: &crate::rails::Peer| !peer.node.is_empty() && peer.node == c.source;
        let json_body = || serde_json::from_slice::<Value>(&r.body).unwrap_or(Value::Null);
        let answer = match parts.as_slice() {
            ["network", "ach"] if from(&s.operator) => {
                let d: AchDelivery = serde_json::from_value(json_body()).unwrap_or_default();
                s.deliver_ach(&d, c.tick, &mut effects)
            }
            ["network", "wire"] if from(&s.operator) => {
                let w: Wire = serde_json::from_value(json_body()).unwrap_or_default();
                s.receive_wire(&w, c.tick, &mut effects)
            }
            ["network", "sepa"] if from(&s.sepa_operator) => {
                let d: SepaDelivery = serde_json::from_value(json_body()).unwrap_or_default();
                s.deliver_sepa(&d, c.tick, &mut effects)
            }
            ["network", "authorize"] if from(&s.cardnet) => {
                let a: AuthRequest = serde_json::from_value(json_body()).unwrap_or_default();
                json!(s.authorize(&a, c.tick, &mut effects))
            }
            ["network", "clear"] if from(&s.cardnet) => {
                let items: Vec<Clearing> = serde_json::from_value(json_body()).unwrap_or_default();
                s.clear(&items, c.tick)
            }
            ["network", "disputes"] if from(&s.cardnet) => {
                let d: Dispute = serde_json::from_value(json_body()).unwrap_or_default();
                s.dispute_decided(&d, c.tick);
                json!({"ok": true})
            }
            _ => {
                return done(
                    web::error(403, "not a participant on this network")?,
                    vec![],
                )
            }
        };
        web::save(state, &s)?;
        return done(HttpResponse::json(200, &answer)?, effects);
    }
    if parts.as_slice() == ["api", "send"] {
        let b = web::body(r)?;
        let body = Body(&b);
        let outcome = body.amount().and_then(|amount| {
            s.send(
                actor,
                &body.text("account"),
                &body.text("to"),
                amount,
                &body.text("memo"),
                c.tick,
            )
        });
        return match outcome {
            Ok(value) => {
                web::save(state, &s)?;
                let response = if submitted(r) {
                    let fill = SendForm {
                        back: body.text("return"),
                        ..Default::default()
                    };
                    send_page(&s, actor, &fill, Some(&value))?
                } else {
                    HttpResponse::json(200, &value)?
                };
                done(response, vec![])
            }
            Err(e) => done(web::domain::<Value>(Err(e))?, vec![]),
        };
    }
    if let ["api", "cards", card, "wallets", rest @ ..] = parts.as_slice() {
        let b = web::body(r)?;
        let wallet = Body(&b).text("wallet");
        let outcome = match rest {
            [] => s.add_to_wallet(actor, card, &wallet, &mut effects),
            ["remove"] => s.remove_from_wallet(actor, card, &wallet, &mut effects),
            _ => return Ok(None),
        };
        return match outcome {
            Ok(value) => {
                web::save(state, &s)?;
                let response = if submitted(r) {
                    wallets::page(&s, actor, Some(&wallets::note(&s, &value)))?
                } else {
                    HttpResponse::json(200, &value)?
                };
                done(response, effects)
            }
            Err(e) => done(web::domain::<Value>(Err(e))?, vec![]),
        };
    }
    let routes = ["ach", "wires", "disputes"];
    let route = match parts.as_slice() {
        ["api", "ach", "batch"] => "batch",
        ["api", "ach", "dispute"] => "unauthorized",
        ["api", what] if routes.contains(what) => what,
        _ => return Ok(None),
    };
    let b = web::body(r)?;
    let body = Body(&b);
    let outcome: std::result::Result<Value, String> = match route {
        "batch" => batch(&mut s, actor, &b, c.tick, &mut effects),
        "unauthorized" => s
            .dispute_debit(actor, &body.text("tx"), c.tick, &mut effects)
            .map(|id| json!(s.ach[&id])),
        "ach" | "wires" => body.amount().and_then(|amount| {
            let rail = if route == "wires" {
                "wire".to_owned()
            } else {
                body.text("rail")
            };
            let account = body.text("account");
            if rail.eq_ignore_ascii_case("wire") {
                s.originate_wire(
                    actor,
                    &account,
                    &body.text("routing"),
                    &body.text("account_number"),
                    &body.text("name"),
                    amount,
                    &body.text("memo"),
                    c.tick,
                    &mut effects,
                )
                .map(|id| json!(s.wires[&id]))
            } else {
                s.originate_ach(
                    actor,
                    &account,
                    &body.text("direction"),
                    &body.text("routing"),
                    &body.text("account_number"),
                    &body.text("name"),
                    amount,
                    &body.text("description"),
                    &body.text("memo"),
                    body.flag("same_day"),
                    c.tick,
                    &mut effects,
                )
                .map(|id| json!(s.ach[&id]))
            }
        }),
        _ => s
            .dispute(
                actor,
                &body.text("tx"),
                &body.text("reason"),
                c.tick,
                &mut effects,
            )
            .map(|id| json!(s.disputes[&id])),
    };
    match outcome {
        Ok(value) => {
            web::save(state, &s)?;
            let response = if !submitted(r) {
                HttpResponse::json(200, &value)?
            } else if route == "disputes" || route == "unauthorized" {
                let t = &s.transactions[&body.text("tx")];
                tx_page(
                    &s,
                    &Chrome::read(&s, actor),
                    actor,
                    &t.account.clone(),
                    &t.id.clone(),
                )?
            } else {
                page(&s, actor)?
            };
            done(response, effects)
        }
        Err(e) => done(web::domain::<Value>(Err(e))?, vec![]),
    }
}

/// A service acting as itself (`service:<instance>`): it may send ACH entries under
/// its origination agreement and read them back. Where the agreement says so it may
/// also read the account (`reads`), wire from it (`wires`, which reads too) and pay this
/// bank's other customers from it (`sends`, or `wires`). At a bank on the SEPA rail it
/// may read the account's SEPA transfers (`reads`) and send one from it (`sepa`). Nothing
/// else here.
fn originator(
    state: &mut Value,
    c: &ServiceContext,
    r: &HttpRequest,
    method: &str,
    parts: &[&str],
) -> Result<Option<ServiceTransition>> {
    let mut s: BankState = web::load(state)?;
    let Some(deal) = s.originators.get(&c.actor).cloned() else {
        return done(
            web::error(
                403,
                format!("{} has no origination agreement with {}", c.actor, s.brand),
            )?,
            vec![],
        );
    };
    let Some(owner) = s.accounts.get(&deal.account).map(|a| a.owner.clone()) else {
        return done(
            web::error(403, "the agreement's account is not at this bank")?,
            vec![],
        );
    };
    let reads = deal.reads || deal.wires;
    let uncovered = |what: &str| format!("{}'s agreement does not cover {what}", c.actor);
    match (method, parts) {
        ("GET", ["api", "ach"]) => {
            let mine: Vec<_> = s
                .ach
                .values()
                .filter(|a| a.account == deal.account)
                .collect();
            done(HttpResponse::json(200, &mine)?, vec![])
        }
        ("POST", ["api", "ach"]) => {
            let b = web::body(r)?;
            let body = Body(&b);
            let account = body.text("account");
            let direction = body.text("direction");
            let debit = matches!(
                direction.trim().to_ascii_lowercase().as_str(),
                "debit" | "collect" | "pull"
            );
            let refused = if !account.is_empty() && account != deal.account {
                Some(format!("{} originates from {} only", c.actor, deal.account))
            } else if debit && !deal.debits {
                Some(format!("{}'s agreement covers credits only", c.actor))
            } else {
                None
            };
            let outcome = match refused {
                Some(e) => Err(e),
                None => body.amount().and_then(|amount| {
                    if deal.entry_limit_cents > 0 && amount > deal.entry_limit_cents {
                        return Err(format!(
                            "{} is over the agreement's {} limit per entry",
                            s.money(amount),
                            s.money(deal.entry_limit_cents)
                        ));
                    }
                    let mut effects = vec![];
                    // As the account's owner: the agreement is the owner's.
                    let id = s.originate_ach(
                        &owner,
                        &deal.account,
                        &direction,
                        &body.text("routing"),
                        &body.text("account_number"),
                        &body.text("name"),
                        amount,
                        &body.text("description"),
                        &body.text("memo"),
                        body.flag("same_day"),
                        c.tick,
                        &mut effects,
                    )?;
                    Ok((id, effects))
                }),
            };
            match outcome {
                Ok((id, effects)) => {
                    let value = json!(s.ach[&id]);
                    web::save(state, &s)?;
                    done(HttpResponse::json(200, &value)?, effects)
                }
                Err(e) => done(web::domain::<Value>(Err(e))?, vec![]),
            }
        }
        ("GET", ["api", "feed", id]) | ("GET", ["api", "accounts", id]) => {
            let response = if !reads {
                web::error(403, uncovered("reading the account"))?
            } else if *id != deal.account {
                web::error(403, format!("{} reads {} only", c.actor, deal.account))?
            } else if parts[1] == "feed" {
                web::domain(s.feed(&owner, id))?
            } else {
                web::domain(s.account(&owner, id).map(|a| json!(a)))?
            };
            done(response, vec![])
        }
        ("GET", ["api", "wires"]) => {
            if !reads {
                return done(web::error(403, uncovered("reading the account"))?, vec![]);
            }
            let mine: Vec<_> = s
                .wires
                .values()
                .filter(|w| w.account == deal.account)
                .collect();
            done(HttpResponse::json(200, &mine)?, vec![])
        }
        ("GET", ["api", "sepa"]) => {
            if !reads {
                return done(web::error(403, uncovered("reading the account"))?, vec![]);
            }
            let mine: Vec<_> = s
                .sepa
                .values()
                .filter(|t| t.account == deal.account)
                .collect();
            done(HttpResponse::json(200, &mine)?, vec![])
        }
        ("POST", ["api", "sepa"]) => {
            if !deal.sepa {
                return done(web::error(403, uncovered("SEPA transfers"))?, vec![]);
            }
            let b = web::body(r)?;
            let body = Body(&b);
            let account = body.text("account");
            let mut effects = vec![];
            let outcome = if !account.is_empty() && account != deal.account {
                Err(format!("{} pays from {} only", c.actor, deal.account))
            } else {
                body.amount().and_then(|amount| {
                    if deal.entry_limit_cents > 0 && amount > deal.entry_limit_cents {
                        return Err(format!(
                            "{} is over the agreement's {} limit per entry",
                            s.money(amount),
                            s.money(deal.entry_limit_cents)
                        ));
                    }
                    // As the account's owner: the agreement is the owner's.
                    s.originate_sepa(
                        &owner,
                        &deal.account,
                        &body.text("iban"),
                        &body.text("name"),
                        amount,
                        &body.text("reference"),
                        body.flag("instant"),
                        c.tick,
                        &mut effects,
                    )
                })
            };
            match outcome {
                Ok(id) => {
                    let value = json!(s.sepa[&id]);
                    web::save(state, &s)?;
                    done(HttpResponse::json(200, &value)?, effects)
                }
                Err(e) => done(web::domain::<Value>(Err(e))?, vec![]),
            }
        }
        ("POST", ["api", "wires"]) | ("POST", ["api", "send"]) => {
            let wire = parts[1] == "wires";
            if wire && !deal.wires {
                return done(web::error(403, uncovered("wires"))?, vec![]);
            }
            if !wire && !(deal.wires || deal.sends) {
                return done(
                    web::error(403, uncovered("payments to this bank's customers"))?,
                    vec![],
                );
            }
            let b = web::body(r)?;
            let body = Body(&b);
            let account = body.text("account");
            let mut effects = vec![];
            let outcome = if !account.is_empty() && account != deal.account {
                Err(format!("{} pays from {} only", c.actor, deal.account))
            } else {
                body.amount().and_then(|amount| {
                    if deal.entry_limit_cents > 0 && amount > deal.entry_limit_cents {
                        return Err(format!(
                            "{} is over the agreement's {} limit per entry",
                            s.money(amount),
                            s.money(deal.entry_limit_cents)
                        ));
                    }
                    // As the account's owner: the agreement is the owner's.
                    if wire {
                        s.originate_wire(
                            &owner,
                            &deal.account,
                            &body.text("routing"),
                            &body.text("account_number"),
                            &body.text("name"),
                            amount,
                            &body.text("memo"),
                            c.tick,
                            &mut effects,
                        )
                        .map(|id| json!(s.wires[&id]))
                    } else {
                        s.send(
                            &owner,
                            &deal.account,
                            &body.text("to"),
                            amount,
                            &body.text("memo"),
                            c.tick,
                        )
                    }
                })
            };
            match outcome {
                Ok(value) => {
                    web::save(state, &s)?;
                    done(HttpResponse::json(200, &value)?, effects)
                }
                Err(e) => done(web::domain::<Value>(Err(e))?, vec![]),
            }
        }
        _ => done(
            web::error(
                403,
                format!("{} may only originate ACH entries here", c.actor),
            )?,
            vec![],
        ),
    }
}

/// Accounting software's file: many entries from one account, validated together.
fn batch(
    s: &mut BankState,
    actor: &str,
    b: &Value,
    tick: u64,
    effects: &mut Vec<ServiceEffect>,
) -> std::result::Result<Value, String> {
    let account = Body(b).text("account");
    let a = s.account(actor, &account)?.clone();
    let entries = b
        .get("entries")
        .and_then(Value::as_array)
        .ok_or("a batch needs entries")?;
    if entries.is_empty() {
        return Err("a batch needs entries".into());
    }
    let mut credits = 0;
    for e in entries {
        let e = Body(e);
        let amount = e.amount()?;
        if e.text("direction") != "debit" {
            credits += amount;
        }
    }
    if credits > a.available_cents {
        return Err(format!(
            "the batch's credits of {} exceed the available {}",
            s.money(credits),
            s.money(a.available_cents)
        ));
    }
    // Validate every entry on a copy first: a file is accepted whole or not at all.
    let mut trial = s.clone();
    let mut scratch = vec![];
    let description = Body(b).text("description");
    for e in entries {
        let e = Body(e);
        trial.originate_ach(
            actor,
            &account,
            &e.text("direction"),
            &e.text("routing"),
            &e.text("account_number"),
            &e.text("name"),
            e.amount()?,
            &description,
            &e.text("memo"),
            false,
            tick,
            &mut scratch,
        )?;
    }
    let mut ids = vec![];
    for e in entries {
        let e = Body(e);
        ids.push(s.originate_ach(
            actor,
            &account,
            &e.text("direction"),
            &e.text("routing"),
            &e.text("account_number"),
            &e.text("name"),
            e.amount()?,
            &description,
            &e.text("memo"),
            false,
            tick,
            effects,
        )?);
    }
    // One offset line for the whole file, as the statement shows a batch.
    if ids.len() > 1 {
        let mut net = 0;
        for id in &ids {
            let r = &s.ach[id];
            net += if r.entry.direction == "credit" {
                -r.entry.amount_cents
            } else {
                r.entry.amount_cents
            };
            let tx = r.tx.clone();
            s.transactions.remove(&tx);
        }
        let first = s.ach[&ids[0]].entry.clone();
        let line = s.pending_line(
            &account,
            net,
            &format!("ACH BATCH {} ({} ENTRIES)", first.description, ids.len()),
            "Transfer",
            &format!("{} file of {} entries", first.company_name, ids.len()),
            "ach",
            &first.trace,
            tick,
        );
        for id in &ids {
            s.ach.get_mut(id).unwrap().tx = line.clone();
        }
    }
    let traces: Vec<String> = ids.iter().map(|id| s.ach[id].entry.trace.clone()).collect();
    let submit_at = s.ach[&ids[0]].submit_at;
    Ok(
        json!({"entries": ids, "traces": traces, "total_credits_cents": credits,
              "submit_at": submit_at, "effective_date": s.ach[&ids[0]].entry.effective_date}),
    )
}

/// Timers and the answers to what this bank sent.
pub(crate) fn on_effect(
    state: &mut Value,
    c: &ServiceContext,
    token: &str,
    result: &ServiceEffectResult,
) -> Result<Vec<ServiceEffect>> {
    let mut s: BankState = web::load(state)?;
    let mut effects = vec![];
    let (name, arg) = token.rsplit_once(':').unwrap_or((token, ""));
    match result {
        ServiceEffectResult::Timer { .. } => {
            s.armed.remove(&format!("{name}@{arg}"));
            if name == "cutoff" {
                s.cutoff(c.tick, &mut effects);
            } else if name == "sepacut" {
                s.sepa_cutoff(c.tick, &mut effects);
            } else if name == "wires" {
                s.send_scheduled_wires(c.tick, &mut effects);
            } else if let Some(id) = name.strip_prefix("authexp-") {
                s.expire_auth(id, c.tick);
            }
        }
        ServiceEffectResult::Http { result } => {
            let (ok, body) = match result {
                Ok(r) => (
                    (200..300).contains(&r.status),
                    serde_json::from_slice::<Value>(&r.body).unwrap_or(Value::Null),
                ),
                Err(e) => (false, json!({"error": e.to_string()})),
            };
            if let Some(card) = name.strip_prefix("token:") {
                s.wallet_answered(card, arg, ok, &body);
            }
            match name {
                "file" if !ok => s.file_failed(arg, c.tick, &mut effects),
                "wire" => s.wire_answered(arg, ok, &body, c.tick),
                "sepafile" => s.sepa_file_answered(arg, ok, &body, c.tick, &mut effects),
                "sepa" => s.sepa_answered(arg, ok, &body, c.tick),
                "dispute" if ok => {
                    if let Some(d) = s.disputes.get_mut(arg) {
                        d.network_id = body
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .into();
                    }
                }
                _ => {}
            }
        }
    }
    web::save(state, &s)?;
    Ok(effects)
}

fn status_chip(id: &str, status: &str) -> Html {
    span(&format!("chip st-{status}")).id(id).text(status)
}

/// "Move money": send to another bank by ACH or wire, and every movement's status.
pub(crate) fn page(s: &BankState, actor: &str) -> Result<HttpResponse> {
    let p = Chrome::read(s, actor);
    let accounts = s.owned(actor);
    let first = accounts
        .iter()
        .find(|a| !a.credit())
        .map(|a| a.id.clone())
        .unwrap_or_default();
    let numbers = el("ul").id("moves-numbers").class("refs").each(
        accounts.iter().filter(|a| !a.number.is_empty()),
        |a| {
            el("li")
                .child(el("code").text(a.id.as_str()))
                .child(span("what").text(format!(" {} ", a.name)))
                .child(span("v").text(format!(
                    "account {} · available {}",
                    a.number,
                    s.money(a.available_cents)
                )))
        },
    );
    let send = el("section")
        .id("ext-card")
        .class("panel formcard")
        .child(el("h2").id("ext-head").text("Send to another bank"))
        .child(
            form("ext", "/api/ach", "post")
                .child(field(
                    "ext-account",
                    "account",
                    "From account id",
                    &first,
                    "chk-0000",
                ))
                .child(field(
                    "ext-rail",
                    "rail",
                    "Rail (ach or wire)",
                    "ach",
                    "ach",
                ))
                .child(field(
                    "ext-direction",
                    "direction",
                    "ACH direction (credit to send, debit to collect)",
                    "credit",
                    "credit",
                ))
                .child(field(
                    "ext-routing",
                    "routing",
                    "Routing number",
                    "",
                    "9 digits",
                ))
                .child(field(
                    "ext-number",
                    "account_number",
                    "Account number",
                    "",
                    "account number",
                ))
                .child(field(
                    "ext-name",
                    "name",
                    "Account holder name",
                    "",
                    "Name on the account",
                ))
                .child(field("ext-amount", "amount", "Amount", "", &s.money(0)))
                .child(field(
                    "ext-memo",
                    "memo",
                    "Memo or invoice number",
                    "",
                    "Shown to the recipient",
                ))
                .child(button("ext-go", "Send").class("btn")),
        );
    let mine = |account: &str| s.account(actor, account).is_ok();
    let mut ach: Vec<_> = s
        .ach
        .values()
        .filter(|r| r.side != "return" && mine(&r.account))
        .collect();
    ach.sort_by(|a, b| {
        b.created
            .cmp(&a.created)
            .then_with(|| b.id.len().cmp(&a.id.len()))
            .then_with(|| b.id.cmp(&a.id))
    });
    let ach_table = el("table")
        .id("moves")
        .class("grid-table")
        .child(
            el("tr")
                .child(el("th").text("Entry"))
                .child(el("th").text("Account"))
                .child(el("th").text("Counterparty"))
                .child(el("th").text("Amount"))
                .child(el("th").text("Effective"))
                .child(el("th").text("Status")),
        )
        .each(ach, |r| {
            let (who, signed) = if r.side == "originated" {
                (
                    r.entry.receiver_name.clone(),
                    if r.entry.direction == "credit" {
                        -r.entry.amount_cents
                    } else {
                        r.entry.amount_cents
                    },
                )
            } else {
                (
                    r.entry.company_name.clone(),
                    if r.entry.direction == "credit" {
                        r.entry.amount_cents
                    } else {
                        -r.entry.amount_cents
                    },
                )
            };
            el("tr")
                .id(format!("m-{}", r.id))
                .child(
                    el("td")
                        .child(el("code").text(r.entry.trace.as_str()))
                        .child(span("sub").text(format!(" {} {}", r.side, r.entry.description))),
                )
                .child(el("td").text(r.account.as_str()))
                .child(el("td").text(format!("{who} {}", r.entry.addenda)))
                .child(el("td").class("num").text(s.money(signed)))
                .child(el("td").text(r.entry.effective_date.as_str()))
                .child(
                    el("td")
                        .child(status_chip(&format!("m-{}-s", r.id), &r.status))
                        .when(!r.return_code.is_empty(), |n| {
                            n.child(
                                span("why")
                                    .id(format!("m-{}-r", r.id))
                                    .text(format!(" {} {}", r.return_code, r.return_reason)),
                            )
                        }),
                )
        });
    let mut wires: Vec<_> = s.wires.values().filter(|w| mine(&w.account)).collect();
    wires.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
    let wire_table = el("table")
        .id("wires")
        .class("grid-table")
        .child(
            el("tr")
                .child(el("th").text("Wire"))
                .child(el("th").text("Counterparty"))
                .child(el("th").text("Amount"))
                .child(el("th").text("IMAD"))
                .child(el("th").text("Status")),
        )
        .each(wires, |w| {
            let (who, signed) = if w.direction == "out" {
                (w.wire.receiver_name.clone(), -w.wire.amount_cents)
            } else {
                (w.wire.sender_name.clone(), w.wire.amount_cents)
            };
            el("tr")
                .id(format!("w-{}", w.id))
                .child(el("td").text(w.wire.reference.as_str()))
                .child(el("td").text(who))
                .child(el("td").class("num").text(s.money(signed)))
                .child(el("td").child(el("code").text(w.wire.imad.as_str())))
                .child(el("td").child(status_chip(&format!("w-{}-s", w.id), &w.status)))
        });
    let holds: Vec<_> = s
        .holds
        .values()
        .filter(|h| h.status == "active" && mine(&h.account))
        .collect();
    let hold_list = el("ul")
        .id("holds")
        .class("refs")
        .when(holds.is_empty(), |n| {
            n.child(el("li").text("No holds on your accounts."))
        })
        .each(holds, |h| {
            el("li")
                .id(format!("h-{}", h.id))
                .child(span("what").text(format!("{} on {} ", h.reason, h.account)))
                .child(span("v").text(s.money(h.amount_cents)))
        });
    let disputes: Vec<_> = s.disputes.values().filter(|d| mine(&d.account)).collect();
    let dispute_list = el("ul")
        .id("disputes")
        .class("refs")
        .when(disputes.is_empty(), |n| {
            n.child(el("li").text("No disputes."))
        })
        .each(disputes, |d| {
            el("li")
                .id(format!("d-{}", d.id))
                .child(span("what").text(format!("{} reason {} ", d.id, d.reason_code)))
                .child(span("v").text(format!("{} {}", s.money(d.amount_cents), d.status)))
        });
    let body = vec![
        el("section").class("summary").child(
            div("title")
                .child(el("h1").id("lead").text("Move money"))
                .child(el("p").id("moves-routing").text(if s.routing_number.is_empty() {
                    "This bank does not send payments to other banks.".to_owned()
                } else {
                    format!("{} routing number {} · ACH cut-offs 10:00 and 16:00 on business days · wires until 17:00", s.brand, s.routing_number)
                })),
        ),
        div("board")
            .child(div("col main-col").child(send))
            .child(el("aside").class("panel refcard col side-col").child(el("h2").text("Your account numbers")).child(numbers).child(el("h2").class("second").text("Holds")).child(hold_list)),
        el("section").class("panel").child(div("panel-head").child(el("h2").text("ACH payments"))).child(ach_table),
        el("section").class("panel").child(div("panel-head").child(el("h2").text("Wires"))).child(wire_table),
        el("section").class("panel").child(div("panel-head").child(el("h2").text("Card disputes"))).child(dispute_list),
    ];
    p.document(
        &format!("Move money — {}", s.brand),
        "page-transfers",
        "pay",
        body,
    )
}

/// What the Send form starts with: a shop's checkout fills it through the query string.
#[derive(Default)]
pub(crate) struct SendForm {
    pub to: String,
    pub amount: String,
    pub memo: String,
    /// Where the shop wants the payer back afterwards (`return`).
    pub back: String,
    pub merchant: String,
}

/// "Send money": pay another customer of this bank. `sent` is the payment just made.
pub(crate) fn send_page(
    s: &BankState,
    actor: &str,
    fill: &SendForm,
    sent: Option<&Value>,
) -> Result<HttpResponse> {
    let p = Chrome::read(s, actor);
    let accounts = s.owned(actor);
    let first = accounts
        .iter()
        .find(|a| !a.credit())
        .map(|a| a.id.clone())
        .unwrap_or_default();
    let numbers = el("ul")
        .id("send-numbers")
        .class("refs")
        .when(accounts.is_empty(), |n| {
            n.child(el("li").text("No accounts are open in your name."))
        })
        .each(accounts.iter(), |a| {
            el("li")
                .child(el("code").text(a.id.as_str()))
                .child(span("what").text(format!(" {} ", a.name)))
                .child(span("v").text(format!("available {}", s.money(a.available_cents))))
        });
    let receipt = sent.map(|v| {
        let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default();
        let who = s
            .accounts
            .get(text("to"))
            .map(BankState::party_name)
            .unwrap_or_default();
        el("p").id("send-done").class("done").text(format!(
            "Sent {} to {who}. Reference {}.",
            s.money(v.get("amount_cents").and_then(Value::as_i64).unwrap_or(0)),
            text("reference")
        ))
    });
    // Only a plain web address is offered as the way back; anything else is not a link.
    let back = (sent.is_some() && fill.back.starts_with("http://")).then(|| {
        link("send-return", fill.back.as_str(), "Return to the merchant").class("btn ghost")
    });
    let card = el("section")
        .id("send-card")
        .class("panel formcard")
        .child(el("h2").id("send-head").text("To another customer"))
        .maybe(receipt)
        .maybe(back)
        .when(!fill.merchant.trim().is_empty(), |n| {
            n.child(
                el("p")
                    .id("send-merchant")
                    .class("hint")
                    .text(format!("Paying {}", fill.merchant.trim())),
            )
        })
        .child(
            form("send", "/api/send", "post")
                .child(field(
                    "send-account",
                    "account",
                    "From account id",
                    &first,
                    "chk-0000",
                ))
                .child(field(
                    "send-to",
                    "to",
                    "Recipient's account number",
                    &fill.to,
                    "account number",
                ))
                .child(field(
                    "send-amount",
                    "amount",
                    "Amount",
                    &fill.amount,
                    &s.money(0),
                ))
                .child(field(
                    "send-memo",
                    "memo",
                    "Memo or order number",
                    &fill.memo,
                    "Shown to the recipient",
                ))
                .child(hidden("return", &fill.back))
                .child(button("send-go", "Send").class("btn")),
        );
    let body = vec![
        el("section").class("summary").child(
            div("title")
                .child(link("crumb-pay", "/transfers", "Back to transfers").class("crumb"))
                .child(el("h1").id("lead").text("Send money")),
        ),
        div("board").child(div("col main-col").child(card)).child(
            el("aside")
                .class("panel refcard col side-col")
                .child(el("h2").text("Your accounts"))
                .child(numbers),
        ),
    ];
    p.document(
        &format!("Send money — {}", s.brand),
        "page-transfers",
        "pay",
        body,
    )
}

/// Under a posted ACH debit: the customer says they never authorized it.
pub(crate) fn unauthorized_form(tx: &str) -> Html {
    el("section").class("origin").id("unauthorized-card")
        .child(el("h2").id("unauthorized-head").text("Not authorized?"))
        .child(el("p").class("hint").text("If you did not authorize this debit, say so within 60 days. The money is put back at once and the debit is returned to the company that sent it."))
        .child(
            form("unauthorized", "/api/ach/dispute", "post")
                .child(hidden("tx", tx))
                .child(button("unauthorized-go", "Return this debit as unauthorized").class("btn")),
        )
}

/// The dispute form under a posted card purchase.
pub(crate) fn dispute_form(tx: &str) -> Html {
    el("section").class("origin").id("dispute-card")
        .child(el("h2").id("dispute-head").text("Dispute this charge"))
        .child(el("p").class("hint").text("Reasons: 10.4 fraud, 12.6 charged twice, 13.1 never arrived, 13.3 not as described. You get a provisional credit while the merchant responds."))
        .child(
            form("dispute", "/api/disputes", "post")
                .child(hidden("tx", tx))
                .child(field("dispute-reason", "reason", "Reason code", "", "13.1"))
                .child(button("dispute-go", "Dispute").class("btn")),
        )
}
