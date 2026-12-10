//! The ACH and wire operator: the simulated internet's Federal Reserve. Banks send it ACH
//! files at their cut-offs; it settles every entry at a window on the world clock (08:30
//! the next business day, or a same-day window for entries flagged and received before its
//! deadline) and delivers each to the receiving bank, returning entries for routing numbers
//! nobody answers to (R13). Wires go through one at a time while Fedwire is open, and are
//! final. It keeps every participant's net settlement position.
//!
//! Participants are the world's banks with a routing number, and any payments processor
//! that names one (its sponsor bank's): a file or a wire is accepted only from the node of
//! the participant it claims to be.
//!
//! The SEPA operator (`SepaService`, kind `sepa`) is its sibling for euro credit transfers:
//! its participants are the world's banks with a BIC, it finds the creditor's bank from the
//! IBAN's country and bank code, ordinary transfers settle at 07:00 on the next business
//! day (the same banking calendar stands in for TARGET's), and instant transfers and
//! returns are passed on at once, at any hour. A transfer for a bank nobody answers for is
//! rejected `RC01`.
use cw_business::kit::{self, Shell};
use cw_finance_rails::{iban, money, money_in, sepa_return_reason, time};
use cw_finance_rails::{
    AchDelivery, AchEntry, AchFile, SepaDelivery, SepaFile, SepaTransfer, Wire,
};
use cw_protocol::{HttpRequest, HttpResponse, PageTheme, Result, ServiceDefinition};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_business as cw_business;
use cw_service_common as web;
use cw_service_common::html::{div, el, span, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub struct ClearingService;

/// Next-day entries settle at 08:30; same-day entries received by 10:30 settle at 13:00,
/// by 14:45 at 17:00.
pub const NEXT_DAY: u32 = 8 * 60 + 30;
pub const SAME_DAY: [(u32, u32); 2] = [(10 * 60 + 30, 13 * 60), (14 * 60 + 45, 17 * 60)];
/// Fedwire's hours for delivery.
pub const FEDWIRE: (u32, u32) = (9 * 60, 18 * 60 + 30);

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Participant {
    pub routing: String,
    pub name: String,
    pub host: String,
    pub node: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FileRecord {
    pub id: String,
    pub routing: String,
    pub received: u64,
    pub entries: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EntryRecord {
    pub entry: AchEntry,
    pub file: String,
    /// `accepted`, `settled`, or `rejected` (returned R13 by the operator itself).
    pub status: String,
    pub window: String,
    pub received: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Window {
    pub id: String,
    pub at: u64,
    /// `next-day` or `same-day`.
    pub kind: String,
    pub settlement_date: String,
    pub entries: Vec<String>,
    /// `open` until it settles.
    pub status: String,
    pub total_cents: i64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WireRecord {
    pub wire: Wire,
    /// `queued` (outside Fedwire's hours), `delivered`.
    pub status: String,
    pub received: u64,
    pub delivered: u64,
    pub answer: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ClearingState {
    pub brand: String,
    pub theme: PageTheme,
    pub participants: BTreeMap<String, Participant>,
    pub files: BTreeMap<String, FileRecord>,
    pub entries: BTreeMap<String, EntryRecord>,
    pub windows: BTreeMap<String, Window>,
    pub wires: BTreeMap<String, WireRecord>,
    /// Each participant's net settlement since the world began: positive is owed to it.
    pub positions: BTreeMap<String, i64>,
    pub armed: BTreeSet<String>,
    pub next: BTreeMap<String, u64>,
}

fn post_json(url: String, body: &impl Serialize) -> HttpRequest {
    let mut r = HttpRequest::get(url);
    r.method = "POST".into();
    r.headers
        .insert("content-type".into(), "application/json".into());
    r.body = serde_json::to_vec(body).unwrap_or_default();
    r
}

impl ClearingState {
    fn take(&mut self, counter: &str) -> u64 {
        let n = self.next.entry(counter.to_owned()).or_insert(1);
        let v = *n;
        *n += 1;
        v
    }
    fn arm(&mut self, at: u64, now: u64, token: &str, effects: &mut Vec<ServiceEffect>) {
        if self.armed.insert(format!("{token}@{at}")) {
            effects.push(ServiceEffect::Schedule {
                delay_us: at.saturating_sub(now),
                token: format!("{token}:{at}"),
                data: Value::Null,
            });
        }
    }
    fn participant_at(&self, node: &str, routing: &str) -> bool {
        self.participants
            .get(routing)
            .is_some_and(|p| !p.node.is_empty() && p.node == node)
    }
    /// Which window an entry received now settles in.
    fn window_for(&mut self, same_day: bool, now: u64) -> String {
        let day = time::day_of(now);
        let minute = time::minute_of_day(now);
        let (at_day, at_minute, kind) = match SAME_DAY
            .iter()
            .find(|(deadline, _)| same_day && time::is_business_day(day) && minute < *deadline)
        {
            Some((_, settle)) => (day, *settle, "same-day"),
            None => (time::next_business_day(day), NEXT_DAY, "next-day"),
        };
        let id = format!(
            "{}-{:02}{:02}",
            time::date(at_day),
            at_minute / 60,
            at_minute % 60
        );
        self.windows.entry(id.clone()).or_insert_with(|| Window {
            id: id.clone(),
            at: time::tick_at(at_day, at_minute),
            kind: kind.into(),
            settlement_date: time::date(at_day),
            status: "open".into(),
            ..Default::default()
        });
        id
    }
    pub fn accept_file(
        &mut self,
        file: &AchFile,
        now: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> Value {
        let id = format!("F{:06}", self.take("file"));
        let mut traces = vec![];
        let mut rejected = 0;
        for e in &file.entries {
            if e.trace.is_empty() || self.entries.contains_key(&e.trace) {
                continue;
            }
            let window = self.window_for(e.same_day && !e.is_return(), now);
            let mut rec = EntryRecord {
                entry: e.clone(),
                file: id.clone(),
                status: "accepted".into(),
                window: window.clone(),
                received: now,
            };
            if !self.participants.contains_key(&e.receiver_routing) {
                // Nobody answers to this routing number: the operator returns it itself.
                rec.status = "rejected".into();
                rejected += 1;
                let trace = format!("{:015}", 900_000_000_000_000 + self.take("return"));
                let back = AchEntry {
                    trace: trace.clone(),
                    direction: e.direction.clone(),
                    sec: e.sec.clone(),
                    amount_cents: e.amount_cents,
                    company_name: e.receiver_name.clone(),
                    description: e.description.clone(),
                    origin_routing: e.receiver_routing.clone(),
                    origin_account: e.receiver_account.clone(),
                    receiver_routing: e.origin_routing.clone(),
                    receiver_account: e.origin_account.clone(),
                    receiver_name: e.company_name.clone(),
                    addenda: e.addenda.clone(),
                    effective_date: self.windows[&window].settlement_date.clone(),
                    same_day: false,
                    return_of: e.trace.clone(),
                    return_code: "R13".into(),
                };
                self.entries.insert(
                    trace.clone(),
                    EntryRecord {
                        entry: back,
                        file: id.clone(),
                        status: "accepted".into(),
                        window: window.clone(),
                        received: now,
                    },
                );
                self.windows.get_mut(&window).unwrap().entries.push(trace);
            } else {
                let w = self.windows.get_mut(&window).unwrap();
                w.entries.push(e.trace.clone());
                w.total_cents += e.amount_cents;
            }
            traces.push(e.trace.clone());
            self.entries.insert(e.trace.clone(), rec);
            let at = self.windows[&window].at;
            self.arm(at, now, &format!("window-{window}"), effects);
        }
        self.files.insert(
            id.clone(),
            FileRecord {
                id: id.clone(),
                routing: file.routing.clone(),
                received: now,
                entries: traces.clone(),
            },
        );
        json!({"file": id, "accepted": traces.len() - rejected, "rejected": rejected})
    }
    /// A window settles: positions move and every bank hears what is its.
    pub fn settle(&mut self, window: &str, _now: u64, effects: &mut Vec<ServiceEffect>) {
        let Some(w) = self.windows.get(window).cloned() else {
            return;
        };
        if w.status != "open" {
            return;
        }
        let mut deliveries: BTreeMap<String, AchDelivery> = BTreeMap::new();
        let slot = |routing: &str, deliveries: &mut BTreeMap<String, AchDelivery>| {
            deliveries
                .entry(routing.to_owned())
                .or_insert_with(|| AchDelivery {
                    window: w.id.clone(),
                    settlement_date: w.settlement_date.clone(),
                    ..Default::default()
                });
        };
        for trace in &w.entries {
            let Some(rec) = self.entries.get_mut(trace) else {
                continue;
            };
            let e = rec.entry.clone();
            if rec.status == "accepted" {
                rec.status = "settled".into();
                // An entry the operator itself returned (R13) never moved money.
                if self.participants.contains_key(&e.origin_routing) {
                    let signed = if e.direction == "credit" {
                        e.amount_cents
                    } else {
                        -e.amount_cents
                    };
                    *self
                        .positions
                        .entry(e.receiver_routing.clone())
                        .or_default() += signed;
                    *self.positions.entry(e.origin_routing.clone()).or_default() -= signed;
                }
                slot(&e.receiver_routing, &mut deliveries);
                deliveries
                    .get_mut(&e.receiver_routing)
                    .unwrap()
                    .receive
                    .push(e.clone());
                if self.participants.contains_key(&e.origin_routing) {
                    slot(&e.origin_routing, &mut deliveries);
                    deliveries
                        .get_mut(&e.origin_routing)
                        .unwrap()
                        .settled
                        .push(e.trace.clone());
                }
            }
        }
        for (routing, d) in deliveries {
            if let Some(p) = self.participants.get(&routing) {
                effects.push(ServiceEffect::Http {
                    request: post_json(format!("http://{}/network/ach", p.host), &d),
                    reply_token: format!("delivery:{}:{routing}", w.id),
                });
            }
        }
        self.windows.get_mut(window).unwrap().status = "settled".into();
    }
    pub fn accept_wire(
        &mut self,
        wire: &Wire,
        now: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Value, String> {
        if wire.amount_cents <= 0 {
            return Err("a wire must be for a positive amount".into());
        }
        if !self.participants.contains_key(&wire.receiver_routing) {
            return Err(format!(
                "{} is not a Fedwire participant",
                wire.receiver_routing
            ));
        }
        let (y, m, d) = time::ymd(time::day_of(now));
        let imad = format!("{y:04}{m:02}{d:02}CWFED001{:06}", self.take("imad"));
        let mut w = wire.clone();
        w.imad = imad.clone();
        let day = time::day_of(now);
        let minute = time::minute_of_day(now);
        let open = time::is_business_day(day) && (FEDWIRE.0..FEDWIRE.1).contains(&minute);
        let mut rec = WireRecord {
            wire: w.clone(),
            status: "queued".into(),
            received: now,
            ..Default::default()
        };
        if open {
            self.deliver_wire(&mut rec, now, effects);
        } else {
            let at = if time::is_business_day(day) && minute < FEDWIRE.0 {
                time::tick_at(day, FEDWIRE.0)
            } else {
                time::tick_at(time::next_business_day(day), FEDWIRE.0)
            };
            self.arm(at, now, "fedwire", effects);
        }
        let status = rec.status.clone();
        self.wires.insert(imad.clone(), rec);
        Ok(json!({"imad": imad, "status": status}))
    }
    fn deliver_wire(&mut self, rec: &mut WireRecord, now: u64, effects: &mut Vec<ServiceEffect>) {
        let w = &rec.wire;
        *self
            .positions
            .entry(w.receiver_routing.clone())
            .or_default() += w.amount_cents;
        *self.positions.entry(w.sender_routing.clone()).or_default() -= w.amount_cents;
        if let Some(p) = self.participants.get(&w.receiver_routing) {
            effects.push(ServiceEffect::Http {
                request: post_json(format!("http://{}/network/wire", p.host), w),
                reply_token: format!("wire:{}", w.imad),
            });
        }
        rec.status = "delivered".into();
        rec.delivered = now;
    }
    pub fn open_fedwire(&mut self, now: u64, effects: &mut Vec<ServiceEffect>) {
        let queued: Vec<String> = self
            .wires
            .iter()
            .filter(|(_, w)| w.status == "queued")
            .map(|(k, _)| k.clone())
            .collect();
        for imad in queued {
            let mut rec = self.wires[&imad].clone();
            self.deliver_wire(&mut rec, now, effects);
            self.wires.insert(imad, rec);
        }
    }
}

impl ClearingService {
    fn shell<'a>(s: &'a ClearingState, actor: &'a str) -> Shell<'a> {
        Shell(cw_service_common::desk::Shell {
            brand: &s.brand,
            mark: "F",
            skin: "clearing",
            theme: &s.theme,
            actor,
            nav: vec![("nav-home", "/".into(), "Operations")],
        })
    }
    fn home(s: &ClearingState, actor: &str, now: u64) -> Result<HttpResponse> {
        let day = time::day_of(now);
        let today = format!(
            "{} · {}",
            time::pretty(day),
            if time::is_business_day(day) {
                "a business day"
            } else {
                "no settlement today"
            }
        );
        let row = |cells: Vec<String>| el("tr").each(cells, |c| el("td").text(c));
        let participants = el("table")
            .id("participants")
            .child(
                el("tr")
                    .child(el("th").text("Routing"))
                    .child(el("th").text("Institution"))
                    .child(el("th").text("Host"))
                    .child(el("th").class("num").text("Net position")),
            )
            .each(s.participants.values(), |p| {
                row(vec![
                    p.routing.clone(),
                    p.name.clone(),
                    p.host.clone(),
                    money(s.positions.get(&p.routing).copied().unwrap_or(0)),
                ])
                .id(format!("p-{}", p.routing))
            });
        let mut windows: Vec<&Window> = s.windows.values().collect();
        windows.sort_by_key(|w| std::cmp::Reverse(w.at));
        let windows_table = el("table")
            .id("windows")
            .child(
                el("tr")
                    .child(el("th").text("Window"))
                    .child(el("th").text("Kind"))
                    .child(el("th").text("Entries"))
                    .child(el("th").class("num").text("Total"))
                    .child(el("th").text("Status")),
            )
            .each(windows.into_iter().take(20), |w| {
                row(vec![
                    time::stamp(w.at),
                    w.kind.clone(),
                    w.entries.len().to_string(),
                    money(w.total_cents),
                    w.status.clone(),
                ])
                .id(format!("win-{}", w.id))
            });
        let schedule: Html = el("ul")
            .id("schedule")
            .class("list")
            .child(el("li").text("Next-day ACH settles at 08:30 on the next business day."))
            .child(
                el("li")
                    .text("Same-day ACH: received by 10:30, settles at 13:00; by 14:45, at 17:00."),
            )
            .child(
                el("li").text(
                    "Fedwire delivers from 09:00 to 18:30 on business days; a wire is final.",
                ),
            );
        Self::shell(s, actor).page(
            "Operations",
            "nav-home",
            vec![
                div("head").child(
                    div("")
                        .child(el("h1").id("title").text(s.brand.as_str()))
                        .child(el("p").class("sub").id("today").text(today)),
                ),
                div("card").child(el("h2").text("Schedule")).child(schedule),
                div("card")
                    .child(el("h2").text("Participants"))
                    .child(participants),
                div("card")
                    .child(el("h2").text("Settlement windows"))
                    .child(windows_table),
                div("card").child(el("h2").text("Wires")).child(
                    span("muted")
                        .id("wire-count")
                        .text(format!("{} wires carried", s.wires.len())),
                ),
            ],
        )
    }
}

impl Service for ClearingService {
    fn kind(&self) -> &str {
        "clearing"
    }
    fn initialize(&self, initial: Value, _: &ServiceContext) -> Result<Value> {
        let gated = web::shape(initial, &["theme", "participants"], &[])?;
        web::theme(&gated)?;
        let mut s: ClearingState = web::load(&gated)?;
        if s.brand.is_empty() {
            s.brand = "ACH & Wire Operator".into();
        }
        Ok(serde_json::to_value(s)?)
    }
    /// Every bank (and payments processor) in the world with a routing number takes part.
    fn initialize_in(
        &self,
        initial: Value,
        context: &ServiceContext,
        world: &[ServiceDefinition],
    ) -> Result<Value> {
        let state = self.initialize(initial, context)?;
        let mut s: ClearingState = web::load(&state)?;
        for d in world {
            let routing = d
                .initial_state
                .get("routing_number")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if routing.is_empty() || s.participants.contains_key(routing) {
                continue;
            }
            let name = d
                .initial_state
                .get("brand")
                .and_then(Value::as_str)
                .unwrap_or(&d.id)
                .to_owned();
            s.participants.insert(
                routing.to_owned(),
                Participant {
                    routing: routing.to_owned(),
                    name,
                    host: d.domains.first().cloned().unwrap_or_default(),
                    node: d.node.clone(),
                },
            );
        }
        Ok(serde_json::to_value(s)?)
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
        let mut s: ClearingState = web::load(state)?;
        let path = web::path(r);
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let done = |response| {
            Ok(ServiceTransition {
                response,
                effects: vec![],
            })
        };
        if r.method == "GET" {
            return done(match parts.as_slice() {
                [""] => Self::home(&s, &c.actor, c.tick)?,
                ["api", "participants"] => HttpResponse::json(200, &s.participants)?,
                ["api", "entries", trace] => match s.entries.get(*trace) {
                    Some(e) => HttpResponse::json(200, e)?,
                    None => web::error(404, "no such entry")?,
                },
                ["api", "windows"] => HttpResponse::json(200, &s.windows)?,
                _ => web::error(404, "route not found")?,
            });
        }
        if r.method != "POST" {
            return done(web::error(405, "method not allowed")?);
        }
        let mut effects = vec![];
        let answer = match parts.as_slice() {
            ["ach", "files"] => {
                let file: AchFile = serde_json::from_slice(&r.body).unwrap_or_default();
                if !s.participant_at(&c.source, &file.routing) {
                    return done(web::error(403, "not a participant at this routing number")?);
                }
                s.accept_file(&file, c.tick, &mut effects)
            }
            ["wires"] => {
                let wire: Wire = serde_json::from_slice(&r.body).unwrap_or_default();
                if !s.participant_at(&c.source, &wire.sender_routing) {
                    return done(web::error(403, "not a participant at this routing number")?);
                }
                match s.accept_wire(&wire, c.tick, &mut effects) {
                    Ok(v) => v,
                    Err(e) => return done(web::error(400, e)?),
                }
            }
            _ => return done(web::error(404, "route not found")?),
        };
        web::save(state, &s)?;
        Ok(ServiceTransition {
            response: HttpResponse::json(200, &answer)?,
            effects,
        })
    }
    fn on_effect(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        token: &str,
        result: &ServiceEffectResult,
    ) -> Result<Vec<ServiceEffect>> {
        let mut s: ClearingState = web::load(state)?;
        let mut effects = vec![];
        let (name, arg) = token.rsplit_once(':').unwrap_or((token, ""));
        match result {
            ServiceEffectResult::Timer { .. } => {
                s.armed.remove(&format!("{name}@{arg}"));
                if let Some(window) = name.strip_prefix("window-") {
                    s.settle(window, c.tick, &mut effects);
                } else if name == "fedwire" {
                    s.open_fedwire(c.tick, &mut effects);
                }
            }
            ServiceEffectResult::Http { result } => {
                if let Some(imad) = token.strip_prefix("wire:") {
                    if let Some(w) = s.wires.get_mut(imad) {
                        w.answer = match result {
                            Ok(r) => String::from_utf8_lossy(&r.body).chars().take(200).collect(),
                            Err(e) => e.to_string(),
                        };
                    }
                }
            }
        }
        web::save(state, &s)?;
        Ok(effects)
    }
}

/// The page a refused request from a browser lands on.
pub fn refuse(s: &ClearingState, r: &HttpRequest, message: &str) -> Result<HttpResponse> {
    kit::refuse(&ClearingService::shell(s, ""), r, message, "/")
}

// ----- The SEPA operator -----

pub struct SepaService;

/// Ordinary transfers settle at 07:00 on the business day after the operator has them.
pub const SEPA_WINDOW: u32 = 7 * 60;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SepaParticipant {
    pub bic: String,
    pub name: String,
    pub host: String,
    pub node: String,
    /// The two letters and the bank code this bank's IBANs carry.
    pub country: String,
    pub bank_code: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SepaFileRecord {
    pub id: String,
    pub bic: String,
    pub received: u64,
    /// The operator's references of the transfers it accepted from the file.
    pub transfers: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SepaEntry {
    pub transfer: SepaTransfer,
    /// Empty for an instant transfer or a return.
    pub file: String,
    /// `accepted` then `settled` for an ordinary transfer; `delivered` for an instant one
    /// or a return.
    pub status: String,
    pub window: String,
    pub received: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SepaState {
    pub brand: String,
    pub theme: PageTheme,
    /// By BIC.
    pub participants: BTreeMap<String, SepaParticipant>,
    pub files: BTreeMap<String, SepaFileRecord>,
    /// By the operator's own reference.
    pub transfers: BTreeMap<String, SepaEntry>,
    pub windows: BTreeMap<String, Window>,
    /// Each participant's net settlement in euro cents: positive is owed to it.
    pub positions: BTreeMap<String, i64>,
    pub armed: BTreeSet<String>,
    pub next: BTreeMap<String, u64>,
}

impl SepaState {
    fn take(&mut self, counter: &str) -> u64 {
        let n = self.next.entry(counter.to_owned()).or_insert(1);
        let v = *n;
        *n += 1;
        v
    }
    fn participant_at(&self, node: &str, bic: &str) -> bool {
        self.participants
            .get(bic)
            .is_some_and(|p| !p.node.is_empty() && p.node == node)
    }
    /// The creditor's bank: the one the message names, or the one whose country and bank
    /// code the IBAN carries.
    pub fn bic_for(&self, t: &SepaTransfer) -> Option<String> {
        if !t.creditor_bic.is_empty() {
            return self
                .participants
                .contains_key(&t.creditor_bic)
                .then(|| t.creditor_bic.clone());
        }
        let code = iban::bank_code(&t.creditor_iban)?;
        self.participants
            .values()
            .find(|p| p.country == iban::country(&t.creditor_iban) && p.bank_code == code)
            .map(|p| p.bic.clone())
    }
    fn seen(&self, t: &SepaTransfer) -> bool {
        self.transfers
            .values()
            .any(|e| e.transfer.end_to_end == t.end_to_end && e.transfer.debtor_bic == t.debtor_bic)
    }
    fn book(&mut self, t: &SepaTransfer) {
        *self.positions.entry(t.creditor_bic.clone()).or_default() += t.amount_cents;
        *self.positions.entry(t.debtor_bic.clone()).or_default() -= t.amount_cents;
    }
    /// A bank's file of ordinary transfers: each waits for the next business day's window,
    /// or is rejected in the answer.
    pub fn accept_file(
        &mut self,
        file: &SepaFile,
        now: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> Value {
        let id = format!("S{:06}", self.take("file"));
        let day = time::next_business_day(time::day_of(now));
        let window = format!(
            "{}-{:02}{:02}",
            time::date(day),
            SEPA_WINDOW / 60,
            SEPA_WINDOW % 60
        );
        let at = time::tick_at(day, SEPA_WINDOW);
        let (mut accepted, mut rejected) = (vec![], vec![]);
        for t in &file.transfers {
            if t.end_to_end.is_empty() || self.seen(t) {
                continue;
            }
            let mut t = t.clone();
            t.debtor_bic = file.bic.clone();
            t.instant = false;
            let Some(bic) = self.bic_for(&t).filter(|_| t.amount_cents > 0) else {
                rejected.push(json!({"end_to_end": t.end_to_end, "code": "RC01",
                    "reason": sepa_return_reason("RC01")}));
                continue;
            };
            t.creditor_bic = bic;
            t.tx_id = format!("SCT{:09}", self.take("tx"));
            let w = self
                .windows
                .entry(window.clone())
                .or_insert_with(|| Window {
                    id: window.clone(),
                    at,
                    kind: "next-day".into(),
                    settlement_date: time::date(day),
                    status: "open".into(),
                    ..Default::default()
                });
            w.entries.push(t.tx_id.clone());
            w.total_cents += t.amount_cents;
            accepted.push(t.tx_id.clone());
            self.transfers.insert(
                t.tx_id.clone(),
                SepaEntry {
                    transfer: t,
                    file: id.clone(),
                    status: "accepted".into(),
                    window: window.clone(),
                    received: now,
                },
            );
        }
        if !accepted.is_empty() && self.armed.insert(format!("window-{window}@{at}")) {
            effects.push(ServiceEffect::Schedule {
                delay_us: at.saturating_sub(now),
                token: format!("window-{window}:{at}"),
                data: Value::Null,
            });
        }
        let count = accepted.len();
        self.files.insert(
            id.clone(),
            SepaFileRecord {
                id: id.clone(),
                bic: file.bic.clone(),
                received: now,
                transfers: accepted,
            },
        );
        json!({"file": id, "accepted": count, "rejected": rejected, "window": window})
    }
    /// A window settles: positions move, the creditor's bank is told what to credit and
    /// the debtor's bank which of its transfers are final.
    pub fn settle(&mut self, window: &str, effects: &mut Vec<ServiceEffect>) {
        let Some(w) = self.windows.get(window).cloned() else {
            return;
        };
        if w.status != "open" {
            return;
        }
        let mut deliveries: BTreeMap<String, SepaDelivery> = BTreeMap::new();
        for tx in &w.entries {
            let Some(rec) = self
                .transfers
                .get_mut(tx)
                .filter(|r| r.status == "accepted")
            else {
                continue;
            };
            rec.status = "settled".into();
            let t = rec.transfer.clone();
            self.book(&t);
            let blank = || SepaDelivery {
                window: w.id.clone(),
                settlement_date: w.settlement_date.clone(),
                ..Default::default()
            };
            deliveries
                .entry(t.debtor_bic.clone())
                .or_insert_with(blank)
                .settled
                .push(t.end_to_end.clone());
            deliveries
                .entry(t.creditor_bic.clone())
                .or_insert_with(blank)
                .receive
                .push(t);
        }
        for (bic, d) in deliveries {
            if let Some(p) = self.participants.get(&bic) {
                effects.push(ServiceEffect::Http {
                    request: post_json(format!("http://{}/network/sepa", p.host), &d),
                    reply_token: format!("delivery:{}:{bic}", w.id),
                });
            }
        }
        self.windows.get_mut(window).unwrap().status = "settled".into();
    }
    /// An instant transfer, or a return: passed on at once, whatever the hour. The error
    /// is the reason code and what it means here.
    pub fn accept_instant(
        &mut self,
        transfer: &SepaTransfer,
        now: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Value, (String, String)> {
        let mut t = transfer.clone();
        if t.amount_cents <= 0 || t.end_to_end.is_empty() {
            return Err((
                "AM01".into(),
                "a transfer needs a reference and a positive amount".into(),
            ));
        }
        if let Some(e) = self.transfers.values().find(|e| {
            e.transfer.end_to_end == t.end_to_end && e.transfer.debtor_bic == t.debtor_bic
        }) {
            return Ok(json!({"tx_id": e.transfer.tx_id, "status": e.status}));
        }
        let Some(bic) = self.bic_for(&t) else {
            return Err((
                "RC01".into(),
                format!(
                    "no SEPA participant answers for {}",
                    iban::pretty(&t.creditor_iban)
                ),
            ));
        };
        t.creditor_bic = bic.clone();
        t.tx_id = format!("SCT{:09}", self.take("tx"));
        self.book(&t);
        let d = SepaDelivery {
            receive: vec![t.clone()],
            ..Default::default()
        };
        effects.push(ServiceEffect::Http {
            request: post_json(
                format!("http://{}/network/sepa", self.participants[&bic].host),
                &d,
            ),
            reply_token: format!("instant:{}", t.tx_id),
        });
        let answer = json!({"tx_id": t.tx_id, "status": "delivered"});
        self.transfers.insert(
            t.tx_id.clone(),
            SepaEntry {
                transfer: t,
                status: "delivered".into(),
                received: now,
                ..Default::default()
            },
        );
        Ok(answer)
    }
}

impl SepaService {
    fn home(s: &SepaState, actor: &str, now: u64) -> Result<HttpResponse> {
        let day = time::day_of(now);
        let today = format!(
            "{} · {}",
            time::pretty(day),
            if time::is_business_day(day) {
                "a business day"
            } else {
                "no settlement today"
            }
        );
        let row = |cells: Vec<String>| el("tr").each(cells, |c| el("td").text(c));
        let euro = |cents: i64| money_in("EUR", cents);
        let participants = el("table")
            .id("participants")
            .child(
                el("tr")
                    .child(el("th").text("BIC"))
                    .child(el("th").text("Institution"))
                    .child(el("th").text("Country"))
                    .child(el("th").text("Host"))
                    .child(el("th").class("num").text("Net position")),
            )
            .each(s.participants.values(), |p| {
                row(vec![
                    p.bic.clone(),
                    p.name.clone(),
                    p.country.clone(),
                    p.host.clone(),
                    euro(s.positions.get(&p.bic).copied().unwrap_or(0)),
                ])
                .id(format!("p-{}", p.bic))
            });
        let mut windows: Vec<&Window> = s.windows.values().collect();
        windows.sort_by_key(|w| std::cmp::Reverse(w.at));
        let windows_table = el("table")
            .id("windows")
            .child(
                el("tr")
                    .child(el("th").text("Window"))
                    .child(el("th").text("Transfers"))
                    .child(el("th").class("num").text("Total"))
                    .child(el("th").text("Status")),
            )
            .each(windows.into_iter().take(20), |w| {
                row(vec![
                    time::stamp(w.at),
                    w.entries.len().to_string(),
                    euro(w.total_cents),
                    w.status.clone(),
                ])
                .id(format!("win-{}", w.id))
            });
        let schedule: Html = el("ul")
            .id("schedule")
            .class("list")
            .child(el("li").text(
                "SEPA credit transfers settle at 07:00 on the business day after a bank \
                 files them.",
            ))
            .child(el("li").text(
                "Instant transfers (SCT Inst) and returns are passed on at once, every \
                 day, at any hour.",
            ))
            .child(el("li").text(
                "A transfer is addressed by IBAN alone; one for a bank that is not a \
                 participant is rejected RC01.",
            ));
        let instant = s
            .transfers
            .values()
            .filter(|e| e.status == "delivered")
            .count();
        Shell(cw_service_common::desk::Shell {
            brand: &s.brand,
            mark: "S",
            skin: "clearing",
            theme: &s.theme,
            actor,
            nav: vec![("nav-home", "/".into(), "Operations")],
        })
        .page(
            "Operations",
            "nav-home",
            vec![
                div("head").child(
                    div("")
                        .child(el("h1").id("title").text(s.brand.as_str()))
                        .child(el("p").class("sub").id("today").text(today))
                        .child(el("p").class("sub").id("simulated").text(
                            "Simulated clearing in a training world: no real bank, IBAN or \
                             payment scheme is involved.",
                        )),
                ),
                div("card").child(el("h2").text("Schedule")).child(schedule),
                div("card")
                    .child(el("h2").text("Participants"))
                    .child(participants),
                div("card")
                    .child(el("h2").text("Settlement windows"))
                    .child(windows_table),
                div("card").child(el("h2").text("Instant transfers")).child(
                    span("muted")
                        .id("instant-count")
                        .text(format!("{instant} instant transfers and returns carried")),
                ),
            ],
        )
    }
}

impl Service for SepaService {
    fn kind(&self) -> &str {
        "sepa"
    }
    fn initialize(&self, initial: Value, _: &ServiceContext) -> Result<Value> {
        let gated = web::shape(initial, &["theme", "participants"], &[])?;
        web::theme(&gated)?;
        let mut s: SepaState = web::load(&gated)?;
        if s.brand.is_empty() {
            s.brand = "SEPA Operator".into();
        }
        Ok(serde_json::to_value(s)?)
    }
    /// Every bank in the world with a BIC takes part.
    fn initialize_in(
        &self,
        initial: Value,
        context: &ServiceContext,
        world: &[ServiceDefinition],
    ) -> Result<Value> {
        let state = self.initialize(initial, context)?;
        let mut s: SepaState = web::load(&state)?;
        for d in world.iter().filter(|d| d.kind == "bank") {
            let text = |k: &str| {
                d.initial_state
                    .get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            };
            let bic = text("bic").to_ascii_uppercase();
            if !bic.is_ascii() || bic.len() < 8 || s.participants.contains_key(&bic) {
                continue;
            }
            let or = |v: String, fallback: &str| if v.is_empty() { fallback.to_owned() } else { v };
            s.participants.insert(
                bic.clone(),
                SepaParticipant {
                    name: or(text("brand"), &d.id),
                    host: d.domains.first().cloned().unwrap_or_default(),
                    node: d.node.clone(),
                    country: or(text("country").to_ascii_uppercase(), &bic[4..6]),
                    bank_code: or(text("bank_code"), &bic[..4]),
                    bic,
                },
            );
        }
        Ok(serde_json::to_value(s)?)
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
        let mut s: SepaState = web::load(state)?;
        let path = web::path(r);
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let done = |response| {
            Ok(ServiceTransition {
                response,
                effects: vec![],
            })
        };
        if r.method == "GET" {
            return done(match parts.as_slice() {
                [""] => Self::home(&s, &c.actor, c.tick)?,
                ["api", "participants"] => HttpResponse::json(200, &s.participants)?,
                ["api", "transfers", tx] => match s.transfers.get(*tx) {
                    Some(e) => HttpResponse::json(200, e)?,
                    None => web::error(404, "no such transfer")?,
                },
                ["api", "windows"] => HttpResponse::json(200, &s.windows)?,
                _ => web::error(404, "route not found")?,
            });
        }
        if r.method != "POST" {
            return done(web::error(405, "method not allowed")?);
        }
        let mut effects = vec![];
        let stranger = "not a participant at this BIC";
        let answer = match parts.as_slice() {
            ["sepa", "files"] => {
                let file: SepaFile = serde_json::from_slice(&r.body).unwrap_or_default();
                if !s.participant_at(&c.source, &file.bic) {
                    return done(web::error(403, stranger)?);
                }
                s.accept_file(&file, c.tick, &mut effects)
            }
            ["sepa", "instant"] => {
                let t: SepaTransfer = serde_json::from_slice(&r.body).unwrap_or_default();
                if !s.participant_at(&c.source, &t.debtor_bic) {
                    return done(web::error(403, stranger)?);
                }
                match s.accept_instant(&t, c.tick, &mut effects) {
                    Ok(v) => v,
                    Err((code, error)) => {
                        return done(HttpResponse::json(
                            400,
                            &json!({"error": error, "code": code}),
                        )?)
                    }
                }
            }
            _ => return done(web::error(404, "route not found")?),
        };
        web::save(state, &s)?;
        Ok(ServiceTransition {
            response: HttpResponse::json(200, &answer)?,
            effects,
        })
    }
    fn on_effect(
        &self,
        state: &mut Value,
        _: &ServiceContext,
        token: &str,
        result: &ServiceEffectResult,
    ) -> Result<Vec<ServiceEffect>> {
        let mut s: SepaState = web::load(state)?;
        let mut effects = vec![];
        let (name, arg) = token.rsplit_once(':').unwrap_or((token, ""));
        if let ServiceEffectResult::Timer { .. } = result {
            s.armed.remove(&format!("{name}@{arg}"));
            if let Some(window) = name.strip_prefix("window-") {
                s.settle(window, &mut effects);
            }
        }
        web::save(state, &s)?;
        Ok(effects)
    }
}
