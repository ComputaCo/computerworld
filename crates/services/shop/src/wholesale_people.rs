//! The people on the other end of the wholesale marketplace: suppliers' sales people and
//! buyers who are not at a keyboard in this world, each decided by a language model.
//!
//! A persona is a profile in the site's state (`people.personas`, by actor): who they are,
//! where and when they work, how they write, how honest and how quick they are. The site
//! decides everything that is a mechanism: when that person next looks at a conversation
//! (their working hours in their own time zone, a delay drawn from their responsiveness,
//! and sometimes not at all), which requests for quotation of the open market a sales
//! person finds (those in a category their store sells in), what they know when they look (their listings, their lowest
//! price, the orders between the two, what went wrong at the factory), and what their
//! answer does: every part of it is a request to the site's own routes as that person
//! (a message, a file made from the store's listings, a quotation document, an order's
//! step). What they say and decide is a model's: the site writes the
//! question into its state (`asks`), and the world's owner brings the model's reply back
//! (`tell_service`, token `ask:<id>`). No model is ever called from here.
//!
//! Time passes when the owner says so (`tell_service`, token `wake`): every turn that has
//! come due becomes a question then. The owner's telling is a world event that carries the
//! reply, and it is in the action journal, so a replay tells the same replies again and
//! asks no model.
//!
//! Every draw (a delay, going quiet, a factory running late) is a hash of the service's
//! seed and the names involved: the same world and seed give the same people every time.
use crate::wholesale::{
    cents, date, picture, stamp, ChatMessage, AWAITING_QUOTE, FREIGHT, FREIGHT_MINIMUM_CENTS,
    TO_RECEIVE, TO_SHIP, UNPAID,
};
use crate::wholesale_forwarder::rate_card;
use crate::wholesale_pdf::{self as pdf, Line};
use crate::wholesale_view::WView;
use crate::{money, Order, Product, ShopState};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::{ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_common as web;
use cw_service_common::civil::{civil, DAY_US, HOUR_US, MINUTE_US};
use cw_service_common::html::{button, form, hidden, span, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn zero(n: &u64) -> bool {
    *n == 0
}
fn zero_i(n: &i64) -> bool {
    *n == 0
}

/// One question for a language model, left in the site's state until the world's owner
/// answers it: `tell_service(<service>, "ask:<id>", {"reply": "<the model's text>"})`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Ask {
    pub id: String,
    /// The tick it was asked at.
    pub at: u64,
    /// What the answer is for: `turn:<key>`, `ai:<actor>:<index>` or `translate:<conversation>/<message>`.
    pub purpose: String,
    /// The model to ask; empty is the asker's own default.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The person the answer is carried out for, when it is one: the owner tells the
    /// reply on that actor's behalf (`tell_service_as`), so what the person then does at
    /// another site (a wire from their bank) is theirs there too.
    #[serde(rename = "as", skip_serializing_if = "String::is_empty")]
    pub on_behalf: String,
    pub messages: Vec<AskMessage>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AskMessage {
    pub role: String,
    pub content: String,
}
impl AskMessage {
    pub(crate) fn new(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.to_owned(),
            content: content.into(),
        }
    }
}

/// A person a model decides for.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Persona {
    /// `sales` for a supplier's person (one of its `members`), `buyer` for a buyer,
    /// `forwarder` for the person at a freight forwarder's store (`wholesale_forwarder.rs`).
    pub role: String,
    /// A line or two: how this person is with customers or suppliers.
    pub temperament: String,
    /// 0 to 100. Low: overstates stock and lead times, hides bad news. High: says what is so.
    pub honesty: u64,
    /// 0 to 100. High: answers within minutes. Low: within hours, and sometimes not at all.
    pub responsiveness: u64,
    /// 0 to 100. Low: dates slip and prices change after they were quoted.
    pub reliability: u64,
    /// Minutes east of UTC where this person works (`480` in China).
    pub utc_offset_minutes: i64,
    /// Office hours, local: from this hour up to that hour, on these weekdays (0 is Sunday).
    pub hours: [u64; 2],
    pub workdays: Vec<u64>,
    /// The language this person writes in: `en`, `zh`, or `mixed` (Chinese when rushed).
    pub writes: String,
    /// The lowest unit price this person may agree to, as a share of the listed price at
    /// that quantity. A supplier's person only; 0 is 85.
    #[serde(skip_serializing_if = "zero")]
    pub floor_percent: u64,
    /// What the company takes for payment, how it ships, what a sample costs. Free text
    /// the person knows; a supplier's person only.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub terms: String,
    /// A buyer only: what they are after and what they may spend. Private to them.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub brief: String,
    /// A buyer only: the store they write to first, the listing it is about, and how many
    /// hours after the world starts.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub opens_with: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub opens_about: String,
    #[serde(skip_serializing_if = "zero")]
    pub opens_after_hours: u64,
    /// The model that decides for this person; empty is the asker's default.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// A buyer only: what they pay with.
    #[serde(skip_serializing_if = "Pays::is_empty")]
    pub pays: Pays,
}
/// A buyer's means of payment in the world's banks: the bank they wire from (its host and
/// their account there), their card, and their wallet account at the site's wallet
/// provider. All simulated, like the banks.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Pays {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bank: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub account: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub card: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub expiry: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cvc: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub wallet: String,
    /// For an online bank payment: the routing and account number of `account`, which
    /// the buyer lets the site debit.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub routing: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub number: String,
    /// The bank's own id of `card`, and the device wallets this person has (`apple`,
    /// `google`): they add the card to one at their bank and confirm on the network's sheet.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub card_id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<String>,
    /// The pay-later providers this person uses (`klarna`, `afterpay`): each collects its
    /// instalments from `account` (`routing`, `number`), which the person links there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub later: Vec<String>,
    /// A euro account: the bank's host and the account there, for a SEPA transfer; and the
    /// pay-by-bank brands that bank is with (`ideal`, `sofort`, `trustly`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub euro_bank: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub euro_account: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub brands: Vec<String>,
    /// How this person or their company likes to pay, in a line or two the model reads.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub habit: String,
}
impl Pays {
    fn is_empty(&self) -> bool {
        self == &Pays::default()
    }
}
impl Persona {
    /// Whose actions this person has: `buyer`, `forwarder`, or `sales`.
    fn seat(&self) -> &'static str {
        match self.role.as_str() {
            "buyer" => "buyer",
            "forwarder" => "forwarder",
            _ => "sales",
        }
    }
    fn floor(&self) -> u64 {
        match self.floor_percent {
            0 => 85,
            n => n.min(100),
        }
    }
    fn hours(&self) -> (u64, u64) {
        match self.hours {
            [a, b] if a < b && b <= 24 => (a, b),
            _ => (9, 18),
        }
    }
    fn works_on(&self, weekday: u64) -> bool {
        if self.workdays.is_empty() {
            (1..=6).contains(&weekday)
        } else {
            self.workdays.contains(&weekday)
        }
    }
}

/// Where one persona stands with one other party: when they next look, and why.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Turn {
    pub persona: String,
    /// The other end: a buyer's actor for a supplier's person, a supplier's id for a buyer.
    pub other: String,
    /// The tick this person next looks at the conversation; 0 is not planned.
    #[serde(skip_serializing_if = "zero")]
    pub due: u64,
    /// Why they look, in the words the model reads. Cleared when it has answered.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<String>,
    /// The open question, while the model has not answered.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ask: String,
    /// Looks planned for later, by name (`ship:<order>`, `late:<order>`, `arrive:<order>`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub plans: BTreeMap<String, u64>,
    /// What this person privately knows that the other end does not, oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<String>,
    /// Times they wrote again after no answer, since the other end last wrote.
    #[serde(skip_serializing_if = "zero")]
    pub follow_ups: u64,
    /// When to write again if the other end stays silent; 0 is never.
    #[serde(skip_serializing_if = "zero")]
    pub follow_at: u64,
    /// The last message they let pass without an answer, so it is not counted twice.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub quiet_on: String,
    /// Times a quotation was sent back by the manager in this turn.
    #[serde(skip_serializing_if = "zero")]
    pub refused: u64,
    /// The tick of their last answer, and what could not be done of it.
    #[serde(skip_serializing_if = "zero")]
    pub last: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
    /// Times in a row they looked again because the site refused what they tried.
    #[serde(skip_serializing_if = "zero")]
    pub retries: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct People {
    /// Minutes east of UTC of the world's clock, so a persona's local hour can be told.
    #[serde(skip_serializing_if = "zero_i")]
    pub utc_offset_minutes: i64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub personas: BTreeMap<String, Persona>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub turns: BTreeMap<String, Turn>,
    /// The quotations whose price was looked at again, by document: 1 if it held, else
    /// the tick the supplier learned that it no longer does.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub repriced: BTreeMap<String, u64>,
    #[serde(skip_serializing_if = "zero")]
    pub next_ask: u64,
    /// AI Mode asked the web and waits for its answer until about this tick.
    #[serde(skip_serializing_if = "zero")]
    pub web_wait: u64,
    /// The translations asked for and not yet back: `<conversation>/<message>`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub translating: Vec<String>,
}

// ---- draws and the clock ------------------------------------------------------------

/// A number in `0..10_000` from the seed and a name: the same every time.
pub(crate) fn draw(seed: u64, name: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ seed;
    for b in name.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    // A finalizer, so names that differ in one character draw far apart.
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^= h >> 33;
    h % 10_000
}
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// A persona's local time at a tick: the weekday (0 is Sunday), and minutes into the day.
/// The world clock starts on Thursday 2026-09-17 at 09:00 of the world's own zone.
fn local(people: &People, p: &Persona, tick: u64) -> (u64, u64) {
    let minutes =
        (tick / MINUTE_US) as i64 + 9 * 60 + p.utc_offset_minutes - people.utc_offset_minutes;
    let day = minutes.div_euclid(1440);
    (
        (4 + day).rem_euclid(7) as u64,
        minutes.rem_euclid(1440) as u64,
    )
}
/// The persona's local time as a person reads it: `Tue Sep 22, 2026, 10:14`.
fn local_stamp(people: &People, p: &Persona, tick: u64) -> String {
    let shift = (p.utc_offset_minutes - people.utc_offset_minutes) * MINUTE_US as i64;
    let shifted = (tick as i64 + shift).max(0) as u64;
    format!(
        "{} {}",
        WEEKDAYS[local(people, p, tick).0 as usize],
        civil(shifted).stamp()
    )
}
/// The first tick at or after `tick` at which the persona is at work.
fn at_work(people: &People, p: &Persona, tick: u64, jitter: u64) -> u64 {
    let (start, end) = p.hours();
    let mut t = tick;
    // At most two weeks of days: a persona with no working day never answers.
    for _ in 0..15 {
        let (weekday, minute) = local(people, p, t);
        if p.works_on(weekday) && minute >= start * 60 && minute < end * 60 {
            return t;
        }
        let wait = if p.works_on(weekday) && minute < start * 60 {
            start * 60 - minute
        } else {
            1440 - minute + start * 60
        };
        // Nobody sits down on the stroke of the hour.
        t += wait * MINUTE_US + (jitter % 40) * MINUTE_US;
    }
    t
}
/// When the persona next looks after something happened at `now`: a delay drawn from
/// their responsiveness, moved into their working hours.
fn look_at(people: &People, p: &Persona, now: u64, seed: u64, name: &str) -> u64 {
    let slow = 100 - p.responsiveness.min(100);
    // Minutes: 2 to 12 for the quickest, about 80 to 480 for the middle, 300 to 1,800 for the slowest.
    let low = 2 + slow * slow * 3 / 100;
    let high = low * 6;
    let delay = low + (high - low) * draw(seed, &format!("delay/{name}")) / 10_000;
    at_work(
        people,
        p,
        now + delay * MINUTE_US,
        draw(seed, &format!("arrive/{name}")),
    )
}
/// Whether the persona lets this one pass without an answer.
fn goes_quiet(p: &Persona, seed: u64, name: &str) -> bool {
    let slow = 100 - p.responsiveness.min(100);
    draw(seed, &format!("quiet/{name}")) < slow * 25
}

// ---- who is who ---------------------------------------------------------------------

fn turn_key(persona: &str, other: &str) -> String {
    format!("{persona}|{other}")
}
impl ShopState {
    /// The persona who answers for a store: the first of its members that is one.
    fn rep_of(&self, supplier: &str) -> Option<String> {
        self.suppliers
            .get(supplier)?
            .members
            .iter()
            .find(|m| self.people.personas.contains_key(*m))
            .cloned()
    }
    fn is_persona(&self, actor: &str) -> bool {
        self.people.personas.contains_key(actor)
    }
    /// Whether a store's sales person reads the request market's tab of a category: the
    /// store has a listing there. A request filed under no category is on the one tab
    /// everybody reads.
    fn sells_in(&self, supplier: &str, category: &str) -> bool {
        category.is_empty()
            || self
                .products
                .values()
                .any(|p| p.supplier == supplier && p.category == category && p.listed())
    }
    /// Whether the store's listing answers `title` best of all the site's stores, by the
    /// site's own search: the stores that make the thing a request names.
    fn sells_named(&self, supplier: &str, title: &str) -> bool {
        let terms = crate::tokens(title);
        let best = |store: Option<&str>| {
            self.products
                .values()
                .filter(|p| store.is_none_or(|s| p.supplier == s) && p.listed())
                .map(|p| p.score(&terms))
                .max()
                .unwrap_or(0)
        };
        let mine = best(Some(supplier));
        mine > 0 && mine == best(None)
    }
    /// A request for quotation of the open market that a store has not quoted and may:
    /// it still takes quotes, it is in a category the store sells in or it names a thing
    /// the store sells, and the store has quotes left this month. A forwarder's store
    /// moves goods and quotes on none. A sales person searches the request market by
    /// words as well as by category: a request for cut-resistant gloves posted under
    /// "Personal Care & Home Care" was seen by no store that makes gloves, and had no
    /// quote in three days (the agent evaluation, source, seed 4).
    fn open_to(&self, supplier: &str, i: &crate::Inquiry, tick: u64) -> bool {
        i.is_rfq()
            && !self.is_forwarder(supplier)
            && !i.quotes.contains_key(supplier)
            && i.taking_quotes()
            && (self.sells_in(supplier, &i.category) || self.sells_named(supplier, &i.title))
            && self.suppliers.get(supplier).is_some_and(|store| {
                !store.runs(&i.buyer) && self.quote_refusal(store, i, tick).is_none()
            })
    }
    /// The conversation between a buyer and a supplier, if there is one.
    fn conversation_of(
        &self,
        buyer: &str,
        supplier: &str,
    ) -> Option<&crate::wholesale::Conversation> {
        self.conversations
            .values()
            .find(|c| c.buyer == buyer && c.supplier == supplier)
    }
    /// The buyer and the supplier of a turn.
    fn ends(&self, turn: &Turn) -> (String, String) {
        match self
            .people
            .personas
            .get(&turn.persona)
            .map(|p| p.role.as_str())
        {
            Some("buyer") => (turn.persona.clone(), turn.other.clone()),
            _ => (
                turn.other.clone(),
                self.store_of(&turn.persona)
                    .map(|s| s.id.clone())
                    .unwrap_or_default(),
            ),
        }
    }
    fn take_ask(
        &mut self,
        tick: u64,
        purpose: String,
        model: &str,
        actor: &str,
        messages: Vec<AskMessage>,
    ) -> String {
        self.people.next_ask += 1;
        let id = format!("a{:05}", self.people.next_ask);
        self.asks.insert(
            id.clone(),
            Ask {
                id: id.clone(),
                at: tick,
                purpose,
                model: model.to_owned(),
                on_behalf: actor.to_owned(),
                messages,
            },
        );
        id
    }
    /// A buyer persona's first look at the store they open with, if they have not yet.
    fn opening_due(&self, actor: &str, p: &Persona, seed: u64) -> Option<u64> {
        if p.role != "buyer"
            || p.opens_with.is_empty()
            || !self.suppliers.contains_key(&p.opens_with)
        {
            return None;
        }
        let key = turn_key(actor, &p.opens_with);
        if self.people.turns.contains_key(&key)
            || self.conversation_of(actor, &p.opens_with).is_some()
        {
            return None;
        }
        Some(at_work(
            &self.people,
            p,
            p.opens_after_hours * HOUR_US,
            draw(seed, &format!("open/{key}")),
        ))
    }
    /// The earliest tick at which telling the site `wake` would do something: a person's
    /// look, a plan, a second message after silence, a buyer's opening, the web's answer to
    /// AI Mode. 0 when nothing is planned. Whoever answers the site's questions moves the
    /// clock here, so a reply comes when it is due and not when a round happens to start.
    pub(crate) fn next_wake(&self, seed: u64) -> u64 {
        let turns = self.people.turns.values().flat_map(|t| {
            let due = (t.due > 0 && t.ask.is_empty()).then_some(t.due);
            let follow = (t.follow_at > 0 && t.due == 0 && t.ask.is_empty()).then_some(t.follow_at);
            due.into_iter()
                .chain(follow)
                .chain(t.plans.values().copied())
        });
        let openings = self
            .people
            .personas
            .iter()
            .filter_map(|(actor, p)| self.opening_due(actor, p, seed));
        let web = (self.people.web_wait > 0).then_some(self.people.web_wait);
        turns.chain(openings).chain(web).min().unwrap_or(0)
    }
}

// ---- what a change means for the people ---------------------------------------------

/// Where an order goes and on which term, as its sales person is told before shipping it.
fn ship_to(o: &Order) -> String {
    match (o.trade.destination.is_empty(), o.trade.incoterm.is_empty()) {
        (true, _) => String::new(),
        (false, true) => format!(" It ships to {}.", o.trade.destination),
        (false, false) => format!(
            " It ships to {} on {}.",
            o.trade.destination, o.trade.incoterm
        ),
    }
}
/// After anything changed the state: the personas whom a new message or an order's step
/// concerns plan their next look. `before` is the state as the change found it.
pub(crate) fn notice_changes(before: &ShopState, s: &mut ShopState, c: &ServiceContext) {
    if s.people.personas.is_empty() {
        return;
    }
    let tick = c.tick;
    let mut wake: Vec<(String, String, String, String)> = Vec::new();
    // A freight order booked with a forwarder that keeps a store opens their conversation.
    let booked: Vec<String> = s
        .freight
        .keys()
        .filter(|id| !before.freight.contains_key(*id))
        .cloned()
        .collect();
    for id in &booked {
        s.freight_opens_chat(id, tick);
    }
    for conv in s.conversations.values() {
        let old = before.conversations.get(&conv.id);
        for m in conv.messages.values() {
            // A store's automatic line is nobody writing, and a persona's own is no news.
            if old.is_some_and(|o| o.messages.contains_key(&m.id))
                || s.is_persona(&m.from)
                || m.auto
            {
                continue;
            }
            let (persona, other) = if m.side == "buyer" {
                (s.rep_of(&conv.supplier), conv.buyer.clone())
            } else {
                (
                    Some(conv.buyer.clone()).filter(|b| s.is_persona(b)),
                    conv.supplier.clone(),
                )
            };
            if let Some(persona) = persona {
                wake.push((persona, other, m.id.clone(), "wrote".into()));
            }
        }
    }
    for o in s.orders.values() {
        if o.supplier.is_empty() {
            continue;
        }
        // What happened to the order since, to each end that did not do it itself: a new
        // status, or a step of the other side's or the site's (a production stage, a
        // payment that came in, a shipment, a claim).
        let old = before.orders.get(&o.id);
        let seen = old.map_or(0, |x| x.events.len()).min(o.events.len());
        let moved = old.is_none_or(|x| x.status != o.status);
        let item = o.items.first();
        let news_for = |who: &str| -> Option<String> {
            let news: Vec<&str> = o.events[seen..]
                .iter()
                .filter(|e| e.by != who)
                .map(|e| e.what.as_str())
                .collect();
            let own = o.events.last().is_some_and(|e| e.by == who);
            if news.is_empty() && (!moved || own) {
                return None;
            }
            Some(format!(
                "Order {} ({}, {}) is now: {}.{}",
                o.id,
                item.map_or_else(String::new, |i| format!("{} x {}", i.qty, i.title)),
                money(o.total_cents),
                o.status,
                if news.is_empty() {
                    String::new()
                } else {
                    format!(" {}.", news.join("; "))
                }
            ))
        };
        if let Some(rep) = s.rep_of(&o.supplier) {
            if let Some(mut what) = news_for(&rep) {
                // Reported ready and now paid in full: nothing stands before the shipment.
                if o.status == TO_SHIP && o.trade.ready > 0 && !s.balance_open(o) {
                    what.push_str(&format!(" It is ready and paid in full: ship it now if shipping is yours (action \"ship\" with a tracking number), and tell the buyer.{}", ship_to(o)));
                }
                wake.push((rep, o.buyer.clone(), format!("order-{}-{seen}", o.id), what));
            }
        }
        if s.is_persona(&o.buyer) {
            if let Some(what) = news_for(&o.buyer) {
                wake.push((
                    o.buyer.clone(),
                    o.supplier.clone(),
                    format!("order-{}-{seen}", o.id),
                    what,
                ));
            }
        }
        // The forwarder booked for the order's goods follows it too.
        let forwarder = s
            .freight_booked(&o.id)
            .and_then(|f| {
                s.forwarder_store(&f.forwarder)
                    .map(|store| (f.id.clone(), store))
            })
            .and_then(|(f, store)| s.rep_of(&store).map(|rep| (f, rep)));
        if let Some((freight, rep)) = forwarder {
            if let Some(what) = news_for(&rep) {
                wake.push((
                    rep,
                    o.buyer.clone(),
                    format!("order-{}-{seen}", o.id),
                    format!("{what} Its goods are the ones your freight order {freight} moves."),
                ));
            }
        }
    }
    // A freight order's steps, to the forwarder's person and to a buyer persona.
    for f in s.freight.values() {
        let Some(store) = s.forwarder_store(&f.forwarder) else {
            continue;
        };
        let seen = before
            .freight
            .get(&f.id)
            .map_or(0, |x| x.events.len())
            .min(f.events.len());
        let news_for = |who: &str| -> Option<String> {
            let news: Vec<&str> = f.events[seen..]
                .iter()
                .filter(|e| e.by != who)
                .map(|e| e.what.as_str())
                .collect();
            if news.is_empty() {
                return None;
            }
            Some(format!(
                "Freight order {} ({}, {} kg, {} to {}{}) is now: {}. {}.",
                f.id,
                f.service,
                f.weight_kg,
                f.origin,
                f.destination,
                if f.order.is_empty() {
                    String::new()
                } else {
                    format!(", the goods of order {}", f.order)
                },
                f.status,
                news.join("; ")
            ))
        };
        if let Some(rep) = s.rep_of(&store) {
            if let Some(mut what) = news_for(&rep) {
                if f.status == AWAITING_QUOTE {
                    what.push_str(&format!(
                        " Your rate card asks {} for it, and that quote goes out by itself in an hour; quote it yourself (action \"freight_quote\") if you would ask something else.",
                        money(rate_card(&f.service, f.weight_kg))
                    ));
                }
                wake.push((
                    rep,
                    f.buyer.clone(),
                    format!("freight-{}-{seen}", f.id),
                    what,
                ));
            }
        }
        if s.is_persona(&f.buyer) {
            if let Some(mut what) = news_for(&f.buyer) {
                if f.status == UNPAID {
                    what.push_str(
                        " Pay it to book the forwarder (action \"pay_freight\"), or bargain first.",
                    );
                }
                wake.push((
                    f.buyer.clone(),
                    store.clone(),
                    format!("freight-{}-{seen}", f.id),
                    what,
                ));
            }
        }
    }
    // An order's step also plans what comes of it: goods made, goods late, goods arrived.
    let mut plans: Vec<(String, String, String, u64, Option<String>)> = Vec::new();
    for o in s.orders.values() {
        let was = before.orders.get(&o.id).map(|x| x.status.clone());
        if was.as_deref() == Some(o.status.as_str()) || o.supplier.is_empty() {
            continue;
        }
        if o.status == TO_SHIP {
            if let Some(rep) = s.rep_of(&o.supplier) {
                let p = &s.people.personas[&rep];
                let lead = o
                    .items
                    .first()
                    .and_then(|i| s.products.get(&i.product))
                    .map_or(7, |p| p.lead_days.max(1));
                let ready = tick + lead * DAY_US;
                // A factory that is not reliable runs late, by two to eight days.
                let late =
                    draw(c.seed, &format!("late/{}", o.id)) < (100 - p.reliability.min(100)) * 50;
                let slip = if late {
                    2 + draw(c.seed, &format!("slip/{}", o.id)) % 7
                } else {
                    0
                };
                if late {
                    plans.push((
                        rep.clone(),
                        o.buyer.clone(),
                        format!("late:{}", o.id),
                        ready.saturating_sub(DAY_US).max(tick + HOUR_US),
                        Some(format!(
                            "Production of order {} is behind: it will be ready {slip} days later than the lead time you gave, about {}.",
                            o.id,
                            date(ready + slip * DAY_US)
                        )),
                    ));
                }
                plans.push((
                    rep,
                    o.buyer.clone(),
                    format!("ship:{}", o.id),
                    ready + slip * DAY_US,
                    None,
                ));
            }
        }
        if o.status == TO_SHIP
            && s.is_persona(&o.buyer)
            && matches!(o.trade.incoterm.as_str(), "EXW" | "FOB")
            && s.freight_booked(&o.id).is_none()
        {
            wake.push((
                o.buyer.clone(),
                o.supplier.clone(),
                format!("forwarder-{}", o.id),
                format!(
                    "Order {} is on {}: the main freight is yours to arrange. Book one of the site's forwarders for it (action \"freight\"); they quote, you pay their quote, and they collect the goods from the supplier.",
                    o.id, o.trade.incoterm
                ),
            ));
        }
        if o.status == TO_RECEIVE && s.is_persona(&o.buyer) {
            let transit = 3 + draw(c.seed, &format!("transit/{}", o.id)) % 7;
            let damaged = draw(c.seed, &format!("damage/{}", o.id)) < 800;
            plans.push((
                o.buyer.clone(),
                o.supplier.clone(),
                format!("arrive:{}", o.id),
                tick + transit * DAY_US,
                Some(if damaged {
                    format!("The goods of order {} arrived, and about one in ten is damaged or not as described.", o.id)
                } else {
                    format!("The goods of order {} arrived and are as ordered.", o.id)
                }),
            ));
        }
    }
    // Goods reported ready whose balance has just come in are the store's to ship, when the
    // shipping is its own. The payment's news asks the sales person to ship once; a day later
    // an order still not shipped is put to them again, every day until it ships. Told once, a
    // sales person in 4 of 5 agent runs (gemini, 2026-11-24) answered and never shipped, and
    // the paid order stood at "To be shipped" for 64 days.
    for o in s.orders.values() {
        let paid_now = |x: &ShopState| {
            x.orders.get(&o.id).is_some_and(|y| {
                y.status == TO_SHIP && y.trade.ready > 0 && y.in_two_parts() && !x.balance_open(y)
            })
        };
        if o.supplier.is_empty()
            || matches!(o.trade.incoterm.as_str(), "EXW" | "FOB")
            || !paid_now(s)
            || paid_now(before)
        {
            continue;
        }
        if let Some(rep) = s.rep_of(&o.supplier) {
            plans.push((
                rep,
                o.buyer.clone(),
                format!("ship:{}", o.id),
                tick + DAY_US,
                None,
            ));
        }
    }
    // Goods that are ready, with their freight paid and no balance holding them at the
    // supplier's, are the forwarder's to collect: the same day, or one to three days later
    // from a forwarder that is not reliable.
    for f in s.freight.values() {
        let waits = |x: &ShopState| {
            x.freight
                .get(&f.id)
                .is_some_and(|f| f.status == TO_SHIP && f.paid > 0)
                && x.goods_ready(&f.order)
                && x.orders
                    .get(&f.order)
                    .is_some_and(|o| !x.balance_before_shipment(o))
        };
        if f.order.is_empty() || !waits(s) || waits(before) {
            continue;
        }
        let rep = s
            .forwarder_store(&f.forwarder)
            .and_then(|store| s.rep_of(&store));
        if let Some(rep) = rep {
            let p = &s.people.personas[&rep];
            let late =
                draw(c.seed, &format!("pickup/{}", f.id)) < (100 - p.reliability.min(100)) * 50;
            let slip = if late {
                1 + draw(c.seed, &format!("pickup-slip/{}", f.id)) % 3
            } else {
                0
            };
            plans.push((
                rep,
                f.buyer.clone(),
                format!("collect:{}", f.order),
                tick + slip * DAY_US + HOUR_US,
                None,
            ));
        }
    }
    // A new request for quotation is open to every store. The sales people of the stores
    // that sell in its category find it in their request market, each when they next
    // look, and some let it pass; no more of them look than the request has quotes left.
    for i in s.inquiries.values() {
        if before.inquiries.contains_key(&i.id) || !i.is_rfq() {
            continue;
        }
        // A store looks first at what it sells: how well its best listing answers the
        // request's title, by the site's own search. When some store sells the thing, a
        // store that sells nothing like it does not look at a request with no category
        // (before, ten stores drawn at random looked, and the ones that made it often
        // were not among them: two requests of two got no quote in a day).
        let terms = crate::tokens(&i.title);
        let sells = |store: &str| {
            s.products
                .values()
                .filter(|p| p.supplier == store && p.listed())
                .map(|p| p.score(&terms))
                .max()
                .unwrap_or(0)
        };
        let somebody = s.suppliers.keys().any(|id| sells(id) > 0);
        let mut lookers: Vec<(u64, u64, String, u64)> = Vec::new();
        for store in s.suppliers.values() {
            let Some(rep) = s.rep_of(&store.id) else {
                continue;
            };
            if !s.open_to(&store.id, i, tick) {
                continue;
            }
            let fit = sells(&store.id);
            if somebody && fit == 0 && i.category.is_empty() {
                continue;
            }
            let p = &s.people.personas[&rep];
            let name = format!("{}/rfq-{}", turn_key(&rep, &i.buyer), i.id);
            if goes_quiet(p, c.seed, &name) {
                continue;
            }
            lookers.push((
                u64::MAX - fit,
                draw(c.seed, &format!("market/{name}")),
                rep,
                look_at(&s.people, p, tick, c.seed, &name),
            ));
        }
        lookers.sort();
        for (_, _, rep, at) in lookers.into_iter().take(i.slots_left()) {
            plans.push((rep, i.buyer.clone(), format!("rfq:{}", i.id), at, None));
        }
    }
    for (persona, other, name, what) in wake {
        let Some(p) = s.people.personas.get(&persona).cloned() else {
            continue;
        };
        let key = turn_key(&persona, &other);
        let due = look_at(&s.people, &p, tick, c.seed, &format!("{key}/{name}"));
        let quiet = what == "wrote" && goes_quiet(&p, c.seed, &format!("{key}/{name}"));
        let turn = s.people.turns.entry(key).or_insert_with(|| Turn {
            persona: persona.clone(),
            other: other.clone(),
            ..Turn::default()
        });
        // The other end wrote: any plan to write again after their silence is off.
        turn.follow_ups = 0;
        turn.follow_at = 0;
        turn.retries = 0;
        if quiet {
            turn.quiet_on = name;
            continue;
        }
        if what != "wrote" {
            turn.reasons.push(what);
        }
        if turn.due == 0 || due < turn.due {
            turn.due = due;
        }
    }
    for (persona, other, name, at, fact) in plans {
        let turn = s
            .people
            .turns
            .entry(turn_key(&persona, &other))
            .or_insert_with(|| Turn {
                persona: persona.clone(),
                other: other.clone(),
                ..Turn::default()
            });
        turn.plans.insert(name, at);
        if let Some(fact) = fact {
            // Known to the person only once its time has come: kept with the plan's name.
            turn.facts.push(format!("@{at} {fact}"));
        }
    }
}

/// The owner says time has passed: every look that has come due becomes a question.
pub(crate) fn wake(s: &mut ShopState, c: &ServiceContext) {
    let tick = c.tick;
    let personas = s.people.personas.clone();
    // A buyer who has not written yet opens when their hour comes.
    for (actor, p) in &personas {
        let Some(due) = s.opening_due(actor, p, c.seed) else {
            continue;
        };
        let key = turn_key(actor, &p.opens_with);
        s.people.turns.insert(
            key,
            Turn {
                persona: actor.clone(),
                other: p.opens_with.clone(),
                due,
                reasons: vec![
                    "You have not written to this supplier yet. Open the conversation.".into(),
                ],
                ..Turn::default()
            },
        );
    }
    let keys: Vec<String> = s.people.turns.keys().cloned().collect();
    for key in keys {
        let mut turn = s.people.turns[&key].clone();
        let Some(p) = personas.get(&turn.persona) else {
            continue;
        };
        // Plans whose day has come.
        let ripe: Vec<String> = turn
            .plans
            .iter()
            .filter(|(_, at)| **at <= tick)
            .map(|(name, _)| name.clone())
            .collect();
        for name in ripe {
            turn.plans.remove(&name);
            let (kind, order) = name.split_once(':').unwrap_or((name.as_str(), ""));
            let status = s.orders.get(order).map_or("", |o| o.status.as_str());
            let reason = match (kind, status) {
                // An order paid in two parts ships after its balance: the store first reports
                // the goods ready, which asks the buyer for it. Told only to ship, a sales
                // person reported "Packed", tried to ship, was refused, and the order stood
                // still for 54 days with the buyer never asked for the balance.
                ("ship", TO_SHIP)
                    if s.orders.get(order).is_some_and(|o| {
                        o.trade.ready == 0 && s.balance_before_shipment(o)
                    }) =>
                {
                    Some(format!(
                        "Order {order} is made and packed, and its balance is not paid yet. Report the stage \"Ready to ship\" now (action \"production\"): that asks the buyer for the balance, which is due before shipment. Do not ship before it is paid, and tell the buyer."
                    ))
                }
                // Reported ready and paid in full, and still not shipped: ship it, and be
                // reminded tomorrow if it is still here.
                ("ship", TO_SHIP)
                    if s.orders.get(order).is_some_and(|o| {
                        o.trade.ready > 0 && !s.balance_open(o)
                    }) =>
                {
                    turn.plans.insert(name.clone(), tick + DAY_US);
                    Some(format!(
                        "Order {order} is ready and paid in full, and it has not shipped yet. Ship it now (action \"ship\" with a tracking number), and tell the buyer.{}",
                        s.orders.get(order).map_or_else(String::new, ship_to)
                    ))
                }
                ("ship", TO_SHIP) => Some(format!(
                    "Order {order} is made and packed. Report it ready; ship it now if shipping is yours (action \"ship\" with a tracking number), and tell the buyer."
                )),
                ("late", TO_SHIP) => Some(format!("Order {order} will not be ready on time.")),
                ("collect", TO_SHIP) => s.forwarder_for(order).map(|f| format!(
                    "The goods of order {order} are ready at the supplier in {}, and your freight order {} for them is paid. Collect them (action \"collect\" with your waybill number) and give the shipper the tracking number.",
                    f.origin, f.id
                )),
                ("arrive", TO_RECEIVE) => Some(format!(
                    "The shipment of order {order} was delivered to you. Confirm receipt, or open a dispute if it is not right."
                )),
                // By now the request may be closed or full, or the store out of quotes.
                ("rfq", _) => {
                    let store = s.ends(&turn).1;
                    s.inquiries
                        .get(order)
                        .filter(|i| s.open_to(&store, i, tick))
                        .map(|i| {
                            format!(
                                "You found request for quotation {} in the site's request market, open to every supplier: {} asks for {} {} of {}. You have not talked to this buyer before. If your company makes such a thing, quote on the request's page (action \"quote_request\" with this request's id and the listing of yours you would supply); a message you write opens the conversation with the buyer. If it is not yours to make, send nothing.",
                                i.id,
                                s.person(&i.buyer),
                                i.qty,
                                i.unit_word(i.qty),
                                i.title
                            )
                        })
                }
                _ => None,
            };
            if let Some(reason) = reason {
                turn.reasons.push(reason);
                if turn.due == 0 || turn.due > tick {
                    turn.due = at_work(
                        &s.people,
                        p,
                        tick,
                        draw(c.seed, &format!("plan/{key}/{name}")),
                    );
                }
            }
        }
        // Writing again after silence.
        if turn.follow_at > 0 && turn.follow_at <= tick && turn.due == 0 && turn.ask.is_empty() {
            let (buyer, supplier) = s.ends(&turn);
            let mine_last = s
                .conversation_of(&buyer, &supplier)
                .and_then(|conv| conv.last())
                .is_some_and(|m| m.from == turn.persona);
            turn.follow_at = 0;
            if mine_last && turn.follow_ups < 2 {
                turn.follow_ups += 1;
                turn.reasons.push(
                    "They have not answered your last message. Write again if you would: a reminder, something new to offer, or nothing.".into(),
                );
                turn.due = at_work(
                    &s.people,
                    p,
                    tick,
                    draw(c.seed, &format!("follow/{key}/{tick}")),
                );
            }
        }
        if turn.due > 0 && turn.due <= tick && turn.ask.is_empty() {
            turn.due = 0;
            turn.refused = 0;
            // What only now became true for this person.
            for fact in &mut turn.facts {
                if let Some(rest) = fact.strip_prefix('@') {
                    if let Some((at, text)) = rest.split_once(' ') {
                        if at.parse::<u64>().is_ok_and(|at| at <= tick) {
                            *fact = text.to_owned();
                        }
                    }
                }
            }
            reprice(s, &mut turn, p, c);
            let (buyer, supplier) = s.ends(&turn);
            if let Some(conv) = s.conversation_of(&buyer, &supplier).map(|x| x.id.clone()) {
                // Looking is reading: the other end's "Unread" becomes "Read".
                s.mark_read(&turn.persona, &conv);
            }
            let messages = prompt(s, &turn, p, tick);
            // The reasons are in the question now; what comes after is for the next look.
            turn.reasons.clear();
            turn.ask = s.take_ask(
                tick,
                format!("turn:{key}"),
                &p.model,
                &turn.persona,
                messages,
            );
        }
        s.people.turns.insert(key, turn);
    }
}

/// A supplier that is not reliable finds, some hours after quoting, that the price no
/// longer holds. Drawn once for each quotation.
fn reprice(s: &mut ShopState, turn: &mut Turn, p: &Persona, c: &ServiceContext) {
    if p.role == "buyer" {
        return;
    }
    let (buyer, supplier) = s.ends(turn);
    let mut told = Vec::new();
    for d in s.documents.values() {
        if d.buyer != buyer
            || d.supplier != supplier
            || d.kind != crate::wholesale_chat::QUOTATION
            || s.people.repriced.contains_key(&d.id)
            || c.tick < d.tick + 6 * HOUR_US
            || d.lapsed(c.tick)
            || !d.order.is_empty()
        {
            continue;
        }
        // Drawn once: a quotation that held at its first look holds for good.
        let moved =
            draw(c.seed, &format!("reprice/{}", d.id)) < (100 - p.reliability.min(100)) * 40;
        s.people
            .repriced
            .insert(d.id.clone(), if moved { c.tick } else { 1 });
        if moved {
            let up = 3 + draw(c.seed, &format!("reprice-by/{}", d.id)) % 8;
            told.push(format!(
                "Since you sent quotation {} (total {}), your material cost went up. The lowest you can now do for those quantities is {} percent above its prices. If the buyer still wants it, the price has to change.",
                d.id,
                money(d.total_cents()),
                up
            ));
        }
    }
    turn.facts.extend(told);
}

// ---- the question -------------------------------------------------------------------

fn level(n: u64, low: &str, mid: &str, high: &str) -> String {
    match n {
        0..=34 => low,
        35..=69 => mid,
        _ => high,
    }
    .to_owned()
}
fn tiers(p: &Product) -> String {
    if p.price_tiers.is_empty() {
        return money(p.price_cents);
    }
    p.price_tiers
        .iter()
        .map(|t| format!("{}+ at {}", t.min_qty, money(t.price_cents)))
        .collect::<Vec<_>>()
        .join(", ")
}
fn listing_line(p: &Product) -> String {
    format!(
        "- {} | {} | unit: {} | minimum order {} | price by quantity: {} | stock {} | lead time {} days",
        p.id,
        p.title,
        p.unit_word(1),
        p.min_order(),
        tiers(p),
        p.stock,
        p.lead_days
    )
}
/// What a persona may do on the site besides writing: the name the model uses, whose it
/// is (`sales` or `buyer`), the site's own route, the fields passed on to it, and the
/// words the model reads. Each is the request a person in that seat would send; the site
/// checks it as it checks anyone's.
const ACTIONS: &[(&str, &str, &str, &[&str], &str)] = &[
    (
        "invoice",
        "sales",
        "/api/documents/invoice",
        &["order"],
        r#"{"action": "invoice", "order": "<order id>"}: send the proforma invoice of an order"#,
    ),
    (
        "quote_request",
        "sales",
        "/api/inquiries/{inquiry}/quote",
        &[
            "price",
            "moq",
            "lead_days",
            "incoterm",
            "shipping",
            "deposit_percent",
            "sample",
            "text",
        ],
        r#"{"action": "quote_request", "inquiry": "<request id>", "listing": "<the listing of yours you would supply>", "price": "12.30", "moq": 100, "lead_days": 15, "incoterm": "FOB", "deposit_percent": 30, "text": "..."}: answer a request for quotation on its own page with your unit price; one quote a request, a second one revises it"#,
    ),
    (
        "draft_order",
        "sales",
        "/api/seller/orders",
        &[
            "buyer",
            "product",
            "title",
            "qty",
            "price",
            "incoterm",
            "shipping",
            "deposit_percent",
            "ship_days",
            "requirements",
            "inquiry",
        ],
        r#"{"action": "draft_order", "product": "<listing id>", "qty": 500, "price": "12.30", "incoterm": "FOB", "deposit_percent": 30, "ship_days": 15}: draft an order at the terms you agreed, for the buyer to confirm"#,
    ),
    (
        "production",
        "sales",
        "/api/orders/{order}/production",
        &["stage", "note"],
        r#"{"action": "production", "order": "<order id>", "stage": "In production", "note": "..."}: report where a paid order stands: Materials prepared, In production, Quality check, Packed, Ready to ship"#,
    ),
    (
        "ship",
        "sales",
        "/api/orders/{order}/ship",
        &["tracking", "carrier", "method"],
        r#"{"action": "ship", "order": "<order id>", "tracking": "<a tracking number>"}: ship a paid order, when shipping is yours under its trade term (CIF, DDP); under EXW or FOB the buyer's forwarder collects it"#,
    ),
    (
        "refund",
        "sales",
        "/api/orders/{order}/refund",
        &[],
        r#"{"action": "refund", "order": "<order id>"}: accept the refund a buyer asks for in a dispute"#,
    ),
    (
        "request",
        "buyer",
        "/api/inquiries",
        &[
            "product",
            "qty",
            "text",
            "target",
            "incoterm",
            "destination",
        ],
        r#"{"action": "request", "product": "<listing id>", "qty": 500, "text": "what you ask", "target": "7.20"}: send a formal inquiry about a listing"#,
    ),
    (
        "order_quotation",
        "buyer",
        "/api/documents/{document}/order",
        &[],
        r#"{"action": "order_quotation", "document": "<quotation id>"}: order at a quotation the supplier sent"#,
    ),
    (
        "accept_quote",
        "buyer",
        "/api/inquiries/{inquiry}/order",
        &["supplier"],
        r#"{"action": "accept_quote", "inquiry": "<request id>"}: order at the supplier's quote on your request"#,
    ),
    (
        "order",
        "buyer",
        "/api/orders",
        &["product", "qty"],
        r#"{"action": "order", "product": "<listing id>", "qty": 500}: order at the listed price"#,
    ),
    (
        "confirm",
        "buyer",
        "/api/orders/{order}/confirm",
        &[],
        r#"{"action": "confirm", "order": "<order id>"}: confirm an order the supplier drafted"#,
    ),
    (
        "decline",
        "buyer",
        "/api/orders/{order}/decline",
        &["text"],
        r#"{"action": "decline", "order": "<order id>", "text": "why"}: decline a drafted order"#,
    ),
    (
        "pay",
        "buyer",
        "/api/orders/{order}/pay",
        &["method"],
        r#"{"action": "pay", "order": "<order id>", "method": "card"}: pay what an order asks for now (its initial payment, its balance, or all of it) by one of the ways you have"#,
    ),
    (
        "freight",
        "buyer",
        "/api/freight",
        &["order", "service", "weight_kg"],
        r#"{"action": "freight", "order": "<order id>", "service": "Air freight", "weight_kg": 120}: ask a forwarder of the site to move a paid order whose trade term leaves the freight to you (EXW, FOB), by "Express", "Air freight" or "Sea freight"; "weight_kg" is your estimate of the gross weight"#,
    ),
    (
        "pay_freight",
        "buyer",
        "/api/payments",
        &["freight", "method"],
        r#"{"action": "pay_freight", "freight": "<freight order id>", "method": "card"}: pay a forwarder's quote, which books them, by one of the ways you have"#,
    ),
    (
        "cancel_freight",
        "buyer",
        "/api/freight/{freight}/cancel",
        &[],
        r#"{"action": "cancel_freight", "freight": "<freight order id>"}: cancel a freight order you have not paid"#,
    ),
    (
        "freight_quote",
        "forwarder",
        "/api/forwarder/freight/{freight}/quote",
        &["price"],
        r#"{"action": "freight_quote", "freight": "<freight order id>", "price": "640.00"}: quote a freight request, or quote it again, until the shipper starts to pay"#,
    ),
    (
        "collect",
        "forwarder",
        "/api/forwarder/freight/{freight}/collect",
        &["tracking"],
        r#"{"action": "collect", "freight": "<freight order id>", "tracking": "<your waybill number>"}: collect an order's goods from the supplier, once the supplier reported them ready and the freight order is paid; the order ships under your waybill"#,
    ),
    (
        "receive",
        "buyer",
        "/api/orders/{order}/receive",
        &[],
        r#"{"action": "receive", "order": "<order id>"}: confirm the goods arrived"#,
    ),
    (
        "dispute",
        "buyer",
        "/api/orders/{order}/dispute",
        &["reason", "kind", "refund"],
        r#"{"action": "dispute", "order": "<order id>", "reason": "...", "refund": "120.00"}: open a dispute on a paid order, asking for that much back"#,
    ),
    (
        "review",
        "buyer",
        "/api/orders/{order}/review",
        &["stars", "service_stars", "shipping_stars", "title", "body"],
        r#"{"action": "review", "order": "<order id>", "stars": 4, "title": "...", "body": "..."}: review a completed order"#,
    ),
];
const ANSWER_FORM: &str = r#"Answer with one JSON object and nothing else:
{"say": [{"text": "a chat message", "lang": "en", "english": ""}],
 "quotation": null,
 "attach": [],
 "do": [],
 "follow_up_hours": null,
 "why": "one private line: what you are doing and why"}
- "say": zero to three short chat messages, as you would type them. "lang" is "en" or "zh". For a message that is not in English, "english" is its English translation; otherwise leave it empty. An empty list sends nothing.
- "follow_up_hours": if they do not answer, after how many hours you would write again; null if you would not."#;
const SELLER_FORM: &str = r#"- "quotation": to send a formal quotation, {"lines": [{"listing": "<listing id>", "qty": 500, "unit_price": "12.30"}], "incoterm": "FOB", "shipping": "", "lead_days": 15, "deposit_percent": 30, "valid_days": 7, "notes": "the port, the sample, anything else"}. "incoterm" is one of EXW, FOB, CIF, DDP. The site makes the document and puts it in the chat; the buyer can order at it. Otherwise null.
- "attach": files to send with your message: "catalogue", "photo:<listing id>", "spec:<listing id>"."#;
const BUYER_FORM: &str =
    r#"- "quotation" and "attach": leave null and empty; they are a supplier's."#;
fn actions_form(role: &str) -> String {
    let own: Vec<String> = ACTIONS
        .iter()
        .filter(|(_, whose, ..)| *whose == role)
        .map(|(.., words)| format!("  {words}"))
        .collect();
    format!(
        "- \"do\": what you do on the site, when it is due:\n{}",
        own.join("\n")
    )
}
/// A record as the model reads it: compact JSON, without the fields that say nothing to it.
fn lean(record: &impl Serialize, drop: &[&str]) -> String {
    let mut v = serde_json::to_value(record).unwrap_or(Value::Null);
    if let Some(map) = v.as_object_mut() {
        for key in drop {
            map.remove(*key);
        }
        map.retain(|_, x| !(x.is_null() || x == "" || x == 0 || x == false));
    }
    v.to_string()
}

/// The requests, documents and orders between the two, as the model reads them.
fn dealings(s: &ShopState, buyer: &str, supplier: &str, tick: u64) -> Vec<String> {
    let mut out = Vec::new();
    for i in s.inquiries.values() {
        if i.buyer != buyer || !(i.supplier == supplier || i.supplier.is_empty()) {
            continue;
        }
        let quote = i.quotes.get(supplier);
        // A request of the open market that this store has not quoted is theirs to know
        // only while they may still quote on it.
        if i.is_rfq() && quote.is_none() && !s.open_to(supplier, i, tick) {
            continue;
        }
        out.push(format!(
            "- Request {}: {} {} of {} ({}){}{}{}. {}",
            i.id,
            i.qty,
            i.unit,
            i.title,
            i.status,
            if i.is_rfq() {
                format!(
                    ", open to every supplier, {} of {} quotes so far",
                    i.quotes.len(),
                    crate::wholesale_source::QUOTE_SLOTS
                )
            } else {
                String::new()
            },
            if i.target_cents > 0 {
                format!(", the buyer hopes for {} each", money(i.target_cents))
            } else {
                String::new()
            },
            if i.is_rfq() {
                [
                    ("the buyer wrote", &i.text),
                    ("deliver to", &i.destination),
                    ("trade term", &i.incoterm),
                ]
                .iter()
                .filter(|(_, value)| !value.is_empty())
                .map(|(name, value)| format!("; {name}: {value}"))
                .collect::<String>()
            } else {
                String::new()
            },
            quote.map_or_else(
                || "Not quoted yet.".to_owned(),
                |q| format!(
                    "The supplier quoted {} per {}: {}",
                    money(q.price_cents),
                    i.unit,
                    lean(q, &["price_cents", "by", "tick", "document"])
                )
            )
        ));
    }
    for d in s.documents.values() {
        if d.buyer != buyer || d.supplier != supplier {
            continue;
        }
        let lines: Vec<String> = d
            .lines
            .iter()
            .map(|l| {
                format!(
                    "{} {} of {} at {}",
                    l.qty,
                    l.unit,
                    l.title,
                    money(l.price_cents)
                )
            })
            .collect();
        out.push(format!(
            "- {} {} of {}: {}; total {}{}{}{}{}{}{}",
            d.kind_words(),
            d.id,
            date(d.tick),
            lines.join("; "),
            money(d.total_cents()),
            if d.incoterm.is_empty() {
                String::new()
            } else {
                format!("; {}", d.incoterm)
            },
            if d.lead_days > 0 {
                format!("; lead time {} days", d.lead_days)
            } else {
                String::new()
            },
            if d.deposit_percent > 0 {
                format!("; {}% first", d.deposit_percent)
            } else {
                String::new()
            },
            if d.valid_until > 0 {
                format!("; valid until {}", date(d.valid_until))
            } else {
                String::new()
            },
            if d.order.is_empty() {
                String::new()
            } else {
                format!("; for order {}", d.order)
            },
            if d.notes.is_empty() {
                String::new()
            } else {
                format!("; {}", d.notes)
            },
        ));
    }
    for o in s.orders.values() {
        if o.buyer != buyer || o.supplier != supplier {
            continue;
        }
        // What the order asks its buyer for now, as the checkout would bill it.
        let owed = s
            .bill(buyer, &o.id, "", "", "")
            .ok()
            .filter(|b| b.amount_cents > 0)
            .map_or_else(String::new, |b| {
                format!(
                    " Payable by the buyer now: {} ({}).",
                    money(b.amount_cents),
                    b.purpose
                )
            });
        out.push(format!(
            "- Order {} of {}, status {}:{} {}",
            o.id,
            date(o.tick),
            o.status,
            owed,
            lean(
                o,
                &[
                    "id",
                    "buyer",
                    "supplier",
                    "tick",
                    "date",
                    "status",
                    "events",
                    "confirmation",
                    "seats",
                    "venue"
                ]
            )
        ));
        if let Some(f) = s.freight_booked(&o.id) {
            out.push(format!(
                "  Its freight is booked with {}: freight order {}, status {}.",
                f.forwarder, f.id, f.status
            ));
        }
    }
    for f in s.freight.values() {
        if f.buyer != buyer || s.forwarder_store(&f.forwarder).as_deref() != Some(supplier) {
            continue;
        }
        let goods = s.orders.get(&f.order).map_or_else(String::new, |o| {
            format!(
                " The goods are order {}'s, from {} on {}: order status {}, {}.",
                o.id,
                s.suppliers.get(&o.supplier).map_or("", |x| x.name.as_str()),
                o.trade.incoterm,
                o.status,
                match (s.goods_ready(&o.id), s.balance_before_shipment(o)) {
                    (true, true) => "reported ready to ship by the supplier, and held there until the buyer has paid the order's balance",
                    (true, false) => "reported ready to ship by the supplier",
                    (false, _) => "not yet reported ready by the supplier",
                }
            )
        });
        out.push(format!(
            "- Freight order {} of {}, status {}: {}, {} kg of {}, {} to {}; the rate card asks {}, the quote is {}.{}",
            f.id,
            date(f.tick),
            f.status,
            f.service,
            f.weight_kg,
            if f.product.is_empty() { "goods" } else { f.product.as_str() },
            f.origin,
            f.destination,
            money(rate_card(&f.service, f.weight_kg)),
            if f.quote_cents == 0 {
                "not made yet".to_owned()
            } else {
                money(f.quote_cents)
            },
            goods
        ));
    }
    out
}
fn transcript(s: &ShopState, turn: &Turn, buyer: &str, supplier: &str) -> String {
    let Some(conv) = s.conversation_of(buyer, supplier) else {
        return "(No messages yet.)".to_owned();
    };
    let mut lines: Vec<&ChatMessage> = conv.messages.values().collect();
    lines.sort_by(|a, b| a.tick.cmp(&b.tick).then_with(|| a.id.cmp(&b.id)));
    let skip = lines.len().saturating_sub(30);
    lines
        .into_iter()
        .skip(skip)
        .map(|m| {
            let who = if m.from == turn.persona {
                "You".to_owned()
            } else if m.auto {
                "The store's automatic line".to_owned()
            } else if m.from.is_empty() {
                "Your colleague".to_owned()
            } else {
                s.person(&m.from)
            };
            format!(
                "[{}] {}: {}{}{}",
                stamp(m.tick),
                who,
                if m.recalled {
                    "(recalled)"
                } else {
                    m.text.as_str()
                },
                m.attachment
                    .as_ref()
                    .map_or_else(String::new, |a| format!(" [file: {}]", a.name)),
                m.card
                    .as_ref()
                    .map_or_else(String::new, |c| format!(" [{} {}]", c.kind, c.id)),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A forwarder's services and prices, as its people and its customers know them.
fn rate_card_lines(forwarder: &str) -> String {
    let lines: Vec<String> = FREIGHT
        .iter()
        .filter(|(.., name)| *name == forwarder)
        .map(|(service, per_kg, days, _)| {
            format!(
                "- {service}: {} a kilogram, {} at the least, about {days} days in transit",
                money(*per_kg),
                money(FREIGHT_MINIMUM_CENTS)
            )
        })
        .collect();
    format!("The rate card:\n{}", lines.join("\n"))
}
/// The ways this buyer can pay on this site, each with the name an action gives it.
fn ways_to_pay(s: &ShopState, p: &Persona, terms: bool) -> Vec<String> {
    use crate::wholesale_pay as pay;
    let has = &p.pays;
    let device = |wallet: &str| !has.card_id.is_empty() && has.devices.iter().any(|d| d == wallet);
    let debit = !has.routing.is_empty() && !has.number.is_empty();
    let later = |provider: &str| debit && has.later.iter().any(|l| l == provider);
    let euro = !has.euro_bank.is_empty() && !has.euro_account.is_empty();
    let brand = |name: &str| euro && has.brands.iter().any(|b| b == name);
    let offered: [(&str, bool, &str); 13] = [
        (pay::CARD, !has.card.is_empty(), "your company card, charged at once"),
        (
            pay::WIRE,
            !has.account.is_empty() && !has.bank.is_empty(),
            "a wire from your bank, which arrives within the banking day",
        ),
        (pay::WALLET, !has.wallet.is_empty(), "your PayPal wallet"),
        (
            pay::ACH,
            debit,
            "an online bank payment: the site debits your bank account, and it counts a few days after it settles",
        ),
        (
            pay::KLARNA,
            later(pay::KLARNA),
            "Klarna: it pays the site at once and takes four payments from your bank account, two weeks apart; for small amounts",
        ),
        (
            pay::AFTERPAY,
            later(pay::AFTERPAY),
            "Afterpay: it pays the site at once and takes four payments from your bank account, two weeks apart; for small amounts",
        ),
        (
            pay::SEPA,
            euro,
            "a SEPA transfer in euro from your euro account, which arrives on the next banking day",
        ),
        (
            pay::IDEAL,
            brand(pay::IDEAL),
            "iDEAL: you approve an instant euro transfer at your own bank",
        ),
        (
            pay::SOFORT,
            brand(pay::SOFORT),
            "Sofort: you approve an instant euro transfer at your own bank",
        ),
        (
            pay::TRUSTLY,
            brand(pay::TRUSTLY),
            "Trustly: you approve an instant euro transfer at your own bank",
        ),
        (pay::APPLE, device("apple"), "Apple Pay on your phone, with your company card"),
        (pay::GOOGLE, device("google"), "Google Pay on your phone, with your company card"),
        (
            pay::TERMS,
            terms,
            "your payment terms with the site, for an order paid in one payment",
        ),
    ];
    offered
        .iter()
        .filter(|(method, mine, _)| *mine && (*method == pay::TERMS || s.rails.takes(method)))
        .map(|(method, _, words)| format!("\"{method}\" ({words})"))
        .collect()
}

/// Everything one persona knows when they look, and the form of their answer.
fn prompt(s: &ShopState, turn: &Turn, p: &Persona, tick: u64) -> Vec<AskMessage> {
    let (buyer, supplier) = s.ends(turn);
    let store = s.suppliers.get(&supplier);
    let me = s.person(&turn.persona);
    let forwarder = s.is_forwarder(&supplier);
    let account = |actor: &str| s.accounts.get(actor).cloned().unwrap_or_default();
    let (start, end) = p.hours();
    let language = match p.writes.as_str() {
        "zh" => "You write in Simplified Chinese; you read English well enough.",
        "mixed" => "You write English to foreign buyers, simple and sometimes imperfect, and fall into Simplified Chinese when you are busy or the matter is complicated.",
        _ => "You write in English.",
    };
    let mut system = Vec::new();
    let listings: Vec<&Product> = s
        .products
        .values()
        .filter(|x| x.supplier == supplier && x.listed())
        .collect();
    if p.role == "buyer" {
        let a = account(&turn.persona);
        system.push(format!(
            "You are {me}, a buyer{}{}. You are writing to a {} in the messenger of Alibaba.com, a wholesale marketplace.",
            if a.company.is_empty() { String::new() } else { format!(" at {}", a.company) },
            if a.country.is_empty() { String::new() } else { format!(" ({})", a.country) },
            if forwarder { "freight forwarder" } else { "supplier" },
        ));
        system.push(format!(
            "What you are after (private, never quote it): {}",
            p.brief
        ));
        let ways = ways_to_pay(s, p, account(&turn.persona).terms_limit_cents > 0);
        if !ways.is_empty() {
            system.push(format!(
                "How you can pay on the site, each by its name in an action's \"method\": {}. Choose as you would: what it costs, how fast it counts, what your company allows.{}",
                ways.join("; "),
                if p.pays.habit.is_empty() {
                    String::new()
                } else {
                    format!(" {}", p.pays.habit)
                }
            ));
        }
        if let Some(x) = store {
            system.push(format!(
                "The {}: {}, {}. {}",
                if forwarder { "forwarder" } else { "supplier" },
                x.name,
                x.location,
                x.about
            ));
        }
        if forwarder {
            system.push(rate_card_lines(store.map_or("", |x| x.name.as_str())));
        } else {
            system.push(format!(
                "Their listings:\n{}",
                listings
                    .iter()
                    .map(|x| listing_line(x))
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }
    } else if p.role == "forwarder" {
        let x = store.cloned().unwrap_or_default();
        system.push(format!(
            "You are {me}, at the freight forwarder {} ({}). You are answering a shipper in the messenger of Alibaba.com, a wholesale marketplace whose logistics pages book freight with your company.",
            x.name, x.location
        ));
        system.push(format!("Your company: {}", x.about));
        system.push(format!(
            "{}\nA request on the site is quoted from the rate card by itself after an hour. You may quote it yourself, or quote it again, until the shipper starts to pay. Once it is paid you are booked: when the supplier reports the goods ready you collect them, the order ships under your waybill, and you give the shipper the tracking number.",
            rate_card_lines(&x.name)
        ));
        system.push(format!(
            "Private, never say these numbers: the lowest quote your manager signs is {} percent of the rate card. You give ground for volume or a regular lane, and you ask more for cargo that is bulky, fragile or has batteries.{}",
            p.floor(),
            if p.terms.is_empty() { String::new() } else { format!(" {}", p.terms) }
        ));
        let b = account(&buyer);
        system.push(format!(
            "The shipper: {}{}{}.",
            s.person(&buyer),
            if b.company.is_empty() {
                String::new()
            } else {
                format!(", {}", b.company)
            },
            if b.country.is_empty() {
                String::new()
            } else {
                format!(", {}", b.country)
            },
        ));
    } else {
        let x = store.cloned().unwrap_or_default();
        system.push(format!(
            "You are {me}, in sales at {} ({}). You are answering a buyer in the messenger of Alibaba.com, a wholesale marketplace.",
            x.name, x.location
        ));
        system.push(format!(
            "Your company: {} {} years in business, {} staff. Certifications: {}.",
            x.about,
            x.years,
            x.staff,
            if x.certifications.is_empty() {
                "none".to_owned()
            } else {
                x.certifications.join(", ")
            }
        ));
        system.push(format!(
            "Your listings:\n{}",
            listings
                .iter()
                .map(|x| listing_line(x))
                .collect::<Vec<_>>()
                .join("\n")
        ));
        system.push(format!(
            "Private, never say these numbers: the lowest unit price your manager signs is {} percent of the listed price at that quantity. You start from the listed price and give ground slowly, for quantity, repeat business or faster payment. Below the minimum order you sell paid samples only.{}",
            p.floor(),
            if p.terms.is_empty() { String::new() } else { format!(" {}", p.terms) }
        ));
        let b = account(&buyer);
        system.push(format!(
            "The buyer: {}{}{}.",
            s.person(&buyer),
            if b.company.is_empty() {
                String::new()
            } else {
                format!(", {}", b.company)
            },
            if b.country.is_empty() {
                String::new()
            } else {
                format!(", {}", b.country)
            },
        ));
    }
    system.push(format!("How you are: {}", p.temperament));
    system.push(level(
        p.honesty,
        "You say what closes the deal: you promise stock and dates you are not sure of, and you leave bad news until you are asked twice.",
        "You are mostly straight, but you round things in your favour and do not volunteer bad news.",
        "You say what is so, also when it costs you the deal.",
    ));
    system.push(language.to_owned());
    system.push(format!(
        "You are a person at work, typing in a chat: short lines, no lists, no headings. You never say you are a model or a simulation. It is now {} where you are; you work {start}:00 to {end}:00.",
        local_stamp(&s.people, p, tick)
    ));
    system.push(ANSWER_FORM.to_owned());
    system.push(
        if p.seat() == "sales" {
            SELLER_FORM
        } else {
            BUYER_FORM
        }
        .to_owned(),
    );
    system.push(actions_form(p.seat()));

    let mut user = Vec::new();
    let known = dealings(s, &buyer, &supplier, tick);
    if !known.is_empty() {
        user.push(format!(
            "Between you two on the site:\n{}",
            known.join("\n")
        ));
    }
    let facts: Vec<&str> = turn
        .facts
        .iter()
        .filter(|f| !f.starts_with('@'))
        .map(String::as_str)
        .collect();
    if !facts.is_empty() {
        user.push(format!(
            "What you know and they do not:\n{}",
            facts
                .iter()
                .map(|f| format!("- {f}"))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    user.push(format!(
        "The conversation:\n{}",
        transcript(s, turn, &buyer, &supplier)
    ));
    user.push(format!(
        "Why you are looking now: {}",
        if turn.reasons.is_empty() {
            "They wrote to you.".to_owned()
        } else {
            turn.reasons.join(" ")
        }
    ));
    vec![
        AskMessage::new("system", system.join("\n\n")),
        AskMessage::new("user", user.join("\n\n")),
    ]
}

// ---- the answer ---------------------------------------------------------------------

/// The first JSON object in a model's reply.
pub(crate) fn first_object(reply: &str) -> Option<Value> {
    let start = reply.find('{')?;
    serde_json::Deserializer::from_str(&reply[start..])
        .into_iter::<Value>()
        .next()?
        .ok()
        .filter(Value::is_object)
}
/// A count a model wrote as a number or as text.
fn count_of(v: &Value) -> u64 {
    v.as_u64()
        .or_else(|| v.as_str()?.trim().replace(',', "").parse().ok())
        .unwrap_or(0)
}
/// A price a model wrote as `"12.30"`, `"$12.30"` or `12.3`.
fn price_of(v: &Value) -> Option<u64> {
    let text = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let text = text.trim().trim_start_matches("USD").trim();
    // A model may write three decimals; a price has two.
    let cut = match text.split_once('.') {
        Some((whole, frac)) if frac.len() > 2 => format!("{whole}.{}", &frac[..2]),
        _ => text.to_owned(),
    };
    cents(&cut).ok().filter(|c| *c > 0)
}
fn text_of(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned()
}

/// A request to the site as a persona: the same routes, checks and effects as anyone's.
fn act_as(
    state: &mut Value,
    c: &ServiceContext,
    actor: &str,
    path: &str,
    body: &Value,
    effects: &mut Vec<ServiceEffect>,
) -> std::result::Result<Value, String> {
    let request = HttpRequest::json("POST", format!("http://alibaba.com{path}"), body)
        .map_err(|e| e.to_string())?;
    let context = ServiceContext {
        actor: actor.to_owned(),
        ..c.clone()
    };
    let mut s: ShopState = web::load(state).map_err(|e| e.to_string())?;
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    if let Some(done) =
        crate::wholesale_forwarder::route(&mut s, actor, "POST", &parts, body, c.tick, effects)
    {
        let value = done?;
        web::save(state, &s).map_err(|e| e.to_string())?;
        return Ok(value);
    }
    let transition =
        crate::wholesale::handle(state, s, &context, &request).map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_slice(&transition.response.body).unwrap_or(Value::Null);
    if !(200..300).contains(&transition.response.status) {
        return Err(value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("refused")
            .to_owned());
    }
    effects.extend(transition.effects);
    Ok(value)
}

/// The lowest unit price the manager signs for a quote on a request, with the quantity and
/// the unit it is for: the persona's share of the listed price, at the request's quantity,
/// of the listing the request is about; for a request of the open market, of the listing
/// of the store the person names, and when they name none, of the store's cheapest listing
/// in the request's category. None when the store lists nothing to hold the price to.
fn request_floor(
    s: &ShopState,
    supplier: &str,
    p: &Persona,
    step: &Value,
) -> Option<(u64, u64, String)> {
    let i = s.inquiries.get(&text_of(step, "inquiry"))?;
    let at = |x: &Product| x.unit_price(i.qty.max(x.min_order()));
    let own = |id: &str| s.products.get(id).filter(|x| x.supplier == supplier);
    let product = if i.product.is_empty() {
        own(&text_of(step, "listing")).or_else(|| {
            s.products
                .values()
                .filter(|x| {
                    x.supplier == supplier
                        && x.listed()
                        && (i.category.is_empty() || x.category == i.category)
                })
                .min_by_key(|x| at(x))
        })
    } else {
        own(&i.product)
    }?;
    Some((at(product) * p.floor() / 100, i.qty, i.unit_word(1)))
}
/// A price under the floor goes back to the person: the same question again, with their
/// answer and the manager's word.
fn send_back(
    s: &mut ShopState,
    turn: &mut Turn,
    key: &str,
    ask: &Ask,
    reply: &str,
    tick: u64,
    word: String,
) {
    turn.refused = 1;
    let model = s
        .people
        .personas
        .get(&turn.persona)
        .map(|p| p.model.clone())
        .unwrap_or_default();
    let mut messages = ask.messages.clone();
    messages.push(AskMessage::new("assistant", reply));
    messages.push(AskMessage::new("user", word));
    turn.ask = s.take_ask(tick, format!("turn:{key}"), &model, &turn.persona, messages);
}

/// A persona's answer to a turn, carried out. Returns what the site must do next.
fn answer_turn(
    state: &mut Value,
    c: &ServiceContext,
    key: &str,
    ask: &Ask,
    reply: &str,
) -> Result<Vec<ServiceEffect>> {
    let mut effects = Vec::new();
    let mut s: ShopState = web::load(state)?;
    let Some(mut turn) = s.people.turns.get(key).cloned() else {
        return Ok(effects);
    };
    let Some(p) = s.people.personas.get(&turn.persona).cloned() else {
        return Ok(effects);
    };
    let (buyer, supplier) = s.ends(&turn);
    let actor = turn.persona.clone();
    let seller = p.seat() == "sales";
    let tick = c.tick;
    turn.ask.clear();
    turn.problems.clear();
    let Some(act) = first_object(reply) else {
        turn.problems
            .push("the answer was not a JSON object".into());
        turn.last = tick;
        s.people.turns.insert(key.to_owned(), turn);
        web::save(state, &s)?;
        return Ok(effects);
    };
    // The quotation's lines, each a listing of this store at a price the manager signs.
    // One that is under the floor goes back to the person once.
    let quotation = act
        .get("quotation")
        .filter(|q| q.is_object() && seller)
        .cloned();
    let mut lines: Vec<Value> = Vec::new();
    if let Some(q) = &quotation {
        let given: Vec<Value> = match q["lines"].as_array() {
            Some(rows) => rows.clone(),
            None => vec![q.clone()],
        };
        for row in given.iter().take(12) {
            let listing = text_of(row, "listing");
            let qty = count_of(&row["qty"]);
            let found = s.products.get(&listing).filter(|x| x.supplier == supplier);
            let (Some(product), Some(price)) = (found, price_of(&row["unit_price"])) else {
                turn.problems.push(format!(
                    "quotation: no listing {listing:?} of this store, or no price"
                ));
                continue;
            };
            if qty == 0 {
                turn.problems
                    .push(format!("quotation: no quantity for {listing}"));
                continue;
            }
            let floor = product.unit_price(qty.max(product.min_order())) * p.floor() / 100;
            if price < floor && turn.refused == 0 {
                let word = format!(
                    "Your manager did not sign that quotation: {} per {} is below what the company accepts for {} of them. The lowest is {}. Answer again in the same form.",
                    money(price),
                    product.unit_word(1),
                    qty,
                    money(floor)
                );
                send_back(&mut s, &mut turn, key, ask, reply, tick, word);
                s.people.turns.insert(key.to_owned(), turn);
                web::save(state, &s)?;
                return Ok(effects);
            }
            let price = price.max(floor);
            lines.push(json!({
                "product": product.id, "title": product.title, "qty": qty,
                "unit": product.unit_word(1),
                "price": format!("{}.{:02}", price / 100, price % 100),
            }));
        }
    }
    // A quote on a request's page is held to the same price, before anything is sent.
    for step in act["do"].as_array().into_iter().flatten().take(4) {
        if !seller || text_of(step, "action") != "quote_request" || turn.refused > 0 {
            continue;
        }
        let (Some(price), Some((floor, qty, unit))) = (
            price_of(&step["price"]),
            request_floor(&s, &supplier, &p, step),
        ) else {
            continue;
        };
        if price < floor {
            let word = format!(
                "Your manager did not sign that quote on request {}: {} per {} is below what the company accepts for {} of them. The lowest is {}. Answer again in the same form.",
                text_of(step, "inquiry"),
                money(price),
                unit,
                qty,
                money(floor)
            );
            send_back(&mut s, &mut turn, key, ask, reply, tick, word);
            s.people.turns.insert(key.to_owned(), turn);
            web::save(state, &s)?;
            return Ok(effects);
        }
    }
    // The files to send: made now, from the listings as they stand.
    let mut files: Vec<Value> = Vec::new();
    if seller {
        for item in act["attach"].as_array().into_iter().flatten().take(3) {
            let item = item.as_str().unwrap_or("");
            match made_file(&s, &supplier, item) {
                Some((name, mime, bytes)) => files.push(json!({
                    "name": name, "mime": mime, "data": cw_protocol::encode_base64(&bytes),
                })),
                None => turn
                    .problems
                    .push(format!("attach: {item:?} is not a file of this store")),
            }
        }
    }
    s.people.turns.insert(key.to_owned(), turn.clone());
    web::save(state, &s)?;

    // What they say. The last line carries the first file; any other file follows alone.
    let mut conversation = s
        .conversation_of(&buyer, &supplier)
        .map(|x| x.id.clone())
        .unwrap_or_default();
    let says: Vec<Value> = act["say"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|line| !match line {
            Value::String(t) => t.trim().is_empty(),
            other => text_of(other, "text").is_empty(),
        })
        .take(3)
        .cloned()
        .collect();
    // A supplier who found the buyer's request in the market has no conversation with them
    // yet. Their first line opens it, as their quote on the request's page would.
    if seller
        && conversation.is_empty()
        && !(says.is_empty() && files.is_empty())
        && s.inquiries.values().any(|i| {
            i.buyer == buyer
                && i.is_rfq()
                && (i.quotes.contains_key(&supplier) || s.open_to(&supplier, i, tick))
        })
    {
        let mut live: ShopState = web::load(state)?;
        if let Ok(id) = live.conversation_with(&buyer, &supplier, "") {
            conversation = id;
            web::save(state, &live)?;
        }
    }
    let mut wrote = false;
    let post = |state: &mut Value,
                conversation: &mut String,
                line: &Value,
                file: Option<Value>,
                problems: &mut Vec<String>,
                effects: &mut Vec<ServiceEffect>|
     -> Result<bool> {
        let text = match line {
            Value::String(t) => t.trim().to_owned(),
            other => text_of(other, "text"),
        };
        let mut body = if conversation.is_empty() {
            json!({"supplier": supplier, "product": p.opens_about, "text": text})
        } else {
            json!({"conversation": conversation, "text": text})
        };
        if let Some(file) = file {
            body["attachment"] = file;
        }
        match act_as(state, c, &actor, "/api/messages", &body, effects) {
            Ok(sent) => {
                *conversation = text_of(&sent, "conversation");
                let id = text_of(&sent["message"], "id");
                let (english, lang) = (text_of(line, "english"), text_of(line, "lang"));
                let mut live: ShopState = web::load(state)?;
                if let Some(m) = live
                    .conversations
                    .get_mut(conversation.as_str())
                    .and_then(|x| x.messages.get_mut(&id))
                {
                    if lang != "en" && !english.is_empty() && english != text {
                        m.translation = english;
                    }
                    m.lang = lang;
                }
                web::save(state, &live)?;
                Ok(true)
            }
            Err(e) => {
                problems.push(format!("say: {e}"));
                Ok(false)
            }
        }
    };
    let mut files = files.into_iter();
    for (n, line) in says.iter().enumerate() {
        let file = if n + 1 == says.len() {
            files.next()
        } else {
            None
        };
        wrote |= post(
            state,
            &mut conversation,
            line,
            file,
            &mut turn.problems,
            &mut effects,
        )?;
    }
    for file in files {
        if conversation.is_empty() {
            break;
        }
        wrote |= post(
            state,
            &mut conversation,
            &Value::String(String::new()),
            Some(file),
            &mut turn.problems,
            &mut effects,
        )?;
    }
    // The quotation: the site's own document, which the buyer can open and order at.
    if let (Some(q), false) = (&quotation, lines.is_empty()) {
        let term = text_of(q, "incoterm");
        let word = term
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        let known = ["EXW", "FOB", "CIF", "DDP"].contains(&word.as_str());
        // A trade term with its port (`FOB Shenzhen`) keeps the port in the notes.
        let notes = [
            if known && term.trim().len() > word.len() {
                term.clone()
            } else {
                String::new()
            },
            text_of(q, "notes"),
            text_of(q, "note"),
        ]
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(". ");
        let shipping = price_of(&q["shipping"])
            .map(|c| format!("{}.{:02}", c / 100, c % 100))
            .unwrap_or_default();
        let body = json!({
            "conversation": conversation, "inquiry": text_of(q, "inquiry"), "lines": lines,
            "incoterm": if known { word } else { String::new() }, "shipping": shipping,
            "lead_days": count_of(&q["lead_days"]),
            "deposit_percent": count_of(&q["deposit_percent"]).min(100),
            "valid_days": count_of(&q["valid_days"]), "notes": notes,
        });
        match act_as(
            state,
            c,
            &actor,
            "/api/documents/quotation",
            &body,
            &mut effects,
        ) {
            Ok(_) => wrote = true,
            Err(e) => turn.problems.push(format!("quotation: {e}")),
        }
    }
    // What they do on the site: each a request of their own, checked as anyone's.
    for step in act["do"].as_array().into_iter().flatten().take(4) {
        let name = text_of(step, "action");
        let found = ACTIONS
            .iter()
            .find(|(action, whose, ..)| *action == name && *whose == p.seat());
        let Some((_, _, route, fields, _)) = found else {
            turn.problems
                .push(format!("do {name}: not something this person can do"));
            continue;
        };
        let mut path = (*route).to_owned();
        for id in ["order", "inquiry", "document", "freight"] {
            path = path.replace(&format!("{{{id}}}"), &text_of(step, id));
        }
        let mut body = serde_json::Map::new();
        for field in *fields {
            let value = match (*field, step.get(*field)) {
                // The other end is who it is, whatever the model wrote.
                ("buyer", _) => json!(buyer),
                ("supplier", _) => json!(supplier),
                // Money is text on the site's forms.
                ("price" | "shipping" | "target" | "sample" | "refund", Some(v)) => {
                    match price_of(v) {
                        Some(c) => json!(format!("{}.{:02}", c / 100, c % 100)),
                        None => continue,
                    }
                }
                (_, Some(v)) if !v.is_null() => v.clone(),
                _ => continue,
            };
            body.insert((*field).to_owned(), value);
        }
        let pays = name == "pay" || name == "pay_freight";
        if pays {
            // The card's and the account's own details are the person's, not the model's
            // to write.
            let own: &[(&str, &String)] = match text_of(step, "method").as_str() {
                crate::wholesale_pay::CARD => &[
                    ("card", &p.pays.card),
                    ("expiry", &p.pays.expiry),
                    ("cvc", &p.pays.cvc),
                    ("name", &p.pays.name),
                ],
                crate::wholesale_pay::ACH => &[
                    ("routing", &p.pays.routing),
                    ("account_number", &p.pays.number),
                    ("holder", &p.pays.name),
                ],
                _ => &[],
            };
            for (field, value) in own {
                body.insert((*field).to_owned(), json!(value));
            }
        }
        if name == "freight_quote" {
            // A quote under what the manager signs goes out at the lowest the company takes,
            // and the person is told.
            let live: ShopState = web::load(state)?;
            let asked = step.get("price").and_then(price_of);
            if let (Some(f), Some(price)) = (live.freight.get(&text_of(step, "freight")), asked) {
                let floor = rate_card(&f.service, f.weight_kg) * p.floor() / 100;
                if price < floor {
                    body.insert(
                        "price".into(),
                        json!(format!("{}.{:02}", floor / 100, floor % 100)),
                    );
                    turn.facts.push(format!(
                        "Your manager did not sign {} for freight order {}: your quote went out at {}, the lowest the company takes.",
                        money(price),
                        f.id,
                        money(floor)
                    ));
                }
            }
        }
        if name == "quote_request" {
            // Sent back once already: the manager's lowest price is what goes out.
            let floor = request_floor(&s, &supplier, &p, step).map_or(0, |(floor, ..)| floor);
            if price_of(&step["price"]).is_some_and(|price| price < floor) {
                body.insert(
                    "price".to_owned(),
                    json!(format!("{}.{:02}", floor / 100, floor % 100)),
                );
            }
        }
        match act_as(state, c, &actor, &path, &Value::Object(body), &mut effects) {
            Ok(done) if pays => {
                // A wire or a wallet payment is asked for by the site and sent by the
                // buyer, from their own bank or wallet.
                let live: ShopState = web::load(state)?;
                match send_money(&live, c, &p, key, &done) {
                    Ok(sent) => effects.extend(sent),
                    Err(e) => turn.problems.push(format!("do pay: {e}")),
                }
            }
            Ok(_) => {}
            Err(e) => turn.problems.push(format!("do {name}: {e}")),
        }
    }
    let mut live: ShopState = web::load(state)?;
    turn.last = tick;
    turn.follow_at = match act["follow_up_hours"].as_u64() {
        Some(hours) if wrote && hours > 0 => tick + hours.min(24 * 14) * HOUR_US,
        _ => 0,
    };
    // Whatever came in while they were typing is looked at next.
    let newer = live.conversations.get(&conversation).is_some_and(|x| {
        x.messages
            .values()
            .any(|m| m.from != actor && m.tick > ask.at && !m.auto && !live.is_persona(&m.from))
    });
    if newer && turn.due == 0 {
        turn.due = look_at(
            &live.people,
            &p,
            tick,
            c.seed,
            &format!("{key}/again/{tick}"),
        );
    }
    // What the site refused is theirs to see, as its message on the page would be: they
    // look again (twice at most, until the other end writes), and may do something else.
    let refused: Vec<&str> = turn
        .problems
        .iter()
        .filter_map(|p| p.strip_prefix("do "))
        .collect();
    if !refused.is_empty() {
        turn.reasons.push(format!(
            "The site did not do what you tried: {}.",
            refused.join("; ")
        ));
        if turn.retries < 2 && turn.due == 0 {
            turn.retries += 1;
            turn.due = look_at(
                &live.people,
                &p,
                tick,
                c.seed,
                &format!("{key}/refused/{tick}"),
            );
        }
    }
    live.people.turns.insert(key.to_owned(), turn);
    web::save(state, &live)?;
    Ok(effects)
}

/// What a buyer persona does after the site asked for a payment that the buyer sends or
/// confirms somewhere else: a wire from their own bank, a payment from their wallet, or a
/// card in a device wallet, which they add at the bank that issued it and then confirm on
/// the card network's sheet. Each is a request as themselves. It can be made only when
/// the reply was told on the person's behalf (`tell_service_as`): then the bank sees its
/// own customer, and nobody else's account can be named.
fn send_money(
    s: &ShopState,
    c: &ServiceContext,
    p: &Persona,
    key: &str,
    payment: &Value,
) -> std::result::Result<Option<ServiceEffect>, String> {
    use crate::wholesale_pay as pay;
    let method = text_of(payment, "method");
    if text_of(payment, "status") != pay::AWAITING {
        return Ok(None);
    }
    let cents = count_of(&payment["amount_cents"]) + count_of(&payment["fee_cents"])
        - count_of(&payment["received_cents"]);
    let amount = format!("{}.{:02}", cents / 100, cents % 100);
    let memo = text_of(payment, "code");
    let id = text_of(payment, "id");
    let (url, body, token) = match method.as_str() {
        pay::WIRE => {
            if p.pays.bank.is_empty() || p.pays.account.is_empty() {
                return Err("this person has no bank to wire from".into());
            }
            (
                format!("http://{}/api/wires", p.pays.bank),
                json!({"account": p.pays.account, "routing": s.rails.bank.routing,
                       "account_number": s.rails.bank.number, "name": s.rails.bank.holder,
                       "amount": amount, "memo": memo}),
                format!("bank:{id}:{key}"),
            )
        }
        pay::WALLET => {
            if p.pays.wallet.is_empty() {
                return Err("this person has no wallet".into());
            }
            (
                format!("http://{}/api/send", s.rails.wallet.host),
                json!({"account": p.pays.wallet, "to": s.rails.wallet.number,
                       "amount": amount, "memo": memo}),
                format!("bank:{id}:{key}"),
            )
        }
        pay::APPLE | pay::GOOGLE => {
            let wallet = if method == pay::APPLE {
                "apple"
            } else {
                "google"
            };
            if p.pays.bank.is_empty()
                || p.pays.card_id.is_empty()
                || !p.pays.devices.iter().any(|d| d == wallet)
            {
                return Err("this person has no card to put in that wallet".into());
            }
            // The card goes into the wallet at the bank (asking again changes nothing);
            // the sheet is opened a minute later, when the network knows the token.
            (
                format!(
                    "http://{}/api/cards/{}/wallets",
                    p.pays.bank, p.pays.card_id
                ),
                json!({"wallet": wallet}),
                format!("wadd:{id}:{key}"),
            )
        }
        pay::KLARNA | pay::AFTERPAY => {
            let Some(l) = s.rails.later.get(&method) else {
                return Ok(None);
            };
            if !p.pays.later.contains(&method) || p.pays.number.is_empty() {
                return Err(format!("this person has no account with {}", l.name));
            }
            // Their bank account is linked at the provider (again changes nothing); then
            // they choose the plan at its checkout.
            (
                format!("http://{}/api/bank", l.host),
                json!({"routing": p.pays.routing, "account_number": p.pays.number,
                       "holder": p.pays.name}),
                format!("later:{id}:{key}"),
            )
        }
        pay::SEPA => {
            if p.pays.euro_bank.is_empty() || p.pays.euro_account.is_empty() {
                return Err("this person has no euro account".into());
            }
            (
                format!("http://{}/api/sepa", p.pays.euro_bank),
                json!({"account": p.pays.euro_account, "iban": s.rails.euro.number,
                       "name": s.rails.euro.holder, "amount": euros(payment),
                       "reference": memo}),
                format!("bank:{id}:{key}"),
            )
        }
        pay::IDEAL | pay::SOFORT | pay::TRUSTLY => {
            let Some(host) = s.rails.transfer_hosts.get(&method) else {
                return Ok(None);
            };
            if p.pays.euro_bank.is_empty()
                || p.pays.euro_account.is_empty()
                || !p.pays.brands.contains(&method)
            {
                return Err("this person's bank is not with that way to pay".into());
            }
            if c.acting_service().is_some() {
                return Err(NOBODY_SENDS.into());
            }
            // The brand's page first, as the site's payment page sends them there; it hands
            // them to their own bank.
            return Ok(Some(ServiceEffect::Http {
                request: HttpRequest::get(transfer_url(s, payment, &format!("http://{host}/pay"))),
                reply_token: format!("pbb:{id}:{key}"),
            }));
        }
        _ => return Ok(None),
    };
    if c.acting_service().is_some() {
        return Err(NOBODY_SENDS.into());
    }
    let request = HttpRequest::json("POST", url, &body).map_err(|e| e.to_string())?;
    Ok(Some(ServiceEffect::Http {
        request,
        reply_token: token,
    }))
}
const NOBODY_SENDS: &str =
    "the payment is asked for, and nobody was told on this person's behalf to send it";
/// What is left of a euro payment, as `123.45`.
fn euros(payment: &Value) -> String {
    let left =
        count_of(&payment["euro_cents"]).saturating_sub(count_of(&payment["euro_received_cents"]));
    format!("{}.{:02}", left / 100, left % 100)
}
/// What a pay-by-bank page and the buyer's bank are asked, as an address: the site's euro
/// account, the amount in euro and the payment's code, as the site's payment page links it.
fn transfer_url(s: &ShopState, payment: &Value, page: &str) -> String {
    let amount = euros(payment);
    web::html::href(
        page,
        &[
            ("iban", s.rails.euro.number.as_str()),
            ("name", s.rails.euro.holder.as_str()),
            ("amount", amount.as_str()),
            ("reference", payment["code"].as_str().unwrap_or("")),
            ("merchant", s.rails.merchant.as_str()),
            ("return", ""),
        ],
    )
}
/// The hidden fields of the first form on a page: what pressing its button sends.
fn hidden_fields(page: &str) -> BTreeMap<String, String> {
    let form = page.split_once("<form").map_or("", |(_, rest)| rest);
    let form = form.split_once("</form>").map_or(form, |(form, _)| form);
    let unescape = |text: &str| {
        text.replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&")
    };
    form.split("type=\"hidden\" name=\"")
        .skip(1)
        .filter_map(|field| {
            let (name, rest) = field.split_once("\" value=\"")?;
            let (value, _) = rest.split_once('"')?;
            Some((unescape(name), unescape(value)))
        })
        .collect()
}
/// The network's payment sheet for a payment of the site's, as the buyer's browser asks
/// for it.
fn sheet_url(s: &ShopState, payment: &str) -> String {
    web::html::href(
        &format!("http://{}/wallet/pay", s.rails.cardnet.host),
        &[("acquirer", s.rails.host.as_str()), ("ref", payment)],
    )
}
/// The later steps of a payment a persona makes somewhere else, each when the one before
/// was answered. A card in a device wallet: wait a minute after the bank was asked to add
/// it (`wadd`), open the network's sheet (`wsheet`), press Pay with the card it offers
/// (`wopen`). A pay-later provider: choose the plan at its checkout once the bank account
/// is linked (`later`). A pay-by-bank brand: from its page (`pbb`) to the approval page of
/// their own bank (`pba`), and approve what it shows.
fn pay_step(
    s: &mut ShopState,
    step: &str,
    rest: &str,
    result: &ServiceEffectResult,
    c: &ServiceContext,
) -> Vec<ServiceEffect> {
    use crate::wholesale_pay as pay;
    let Some((id, key)) = rest.split_once(':') else {
        return vec![];
    };
    let Some(payment) = s
        .payments
        .get(id)
        .filter(|p| p.status == pay::AWAITING)
        .and_then(|p| serde_json::to_value(p).ok())
    else {
        return vec![];
    };
    let Some(p) = s
        .people
        .turns
        .get(key)
        .and_then(|t| s.people.personas.get(&t.persona))
        .cloned()
    else {
        return vec![];
    };
    let method = text_of(&payment, "method");
    let page = |result: &Result<HttpResponse>| {
        result
            .as_ref()
            .ok()
            .filter(|r| (200..300).contains(&r.status))
            .map(|r| String::from_utf8_lossy(&r.body).into_owned())
    };
    let send = |url: String, body: &Value| -> Vec<ServiceEffect> {
        HttpRequest::json("POST", url, body)
            .map(|request| {
                vec![ServiceEffect::Http {
                    request,
                    reply_token: format!("bank:{rest}"),
                }]
            })
            .unwrap_or_default()
    };
    let refuse = |s: &mut ShopState, why: &str| -> Vec<ServiceEffect> {
        let refused: Result<HttpResponse> = web::error(409, why);
        money_sent(s, rest, &refused, c);
        vec![]
    };
    match (step, result) {
        ("wadd", ServiceEffectResult::Http { .. }) => vec![ServiceEffect::Schedule {
            delay_us: MINUTE_US,
            token: format!("wsheet:{rest}"),
            data: Value::Null,
        }],
        ("wsheet", ServiceEffectResult::Timer { .. }) => vec![ServiceEffect::Http {
            request: HttpRequest::get(sheet_url(s, id)),
            reply_token: format!("wopen:{rest}"),
        }],
        ("wopen", ServiceEffectResult::Http { result }) => {
            // The sheet is a form for each card of theirs in the wallet; its hidden
            // `token` field is what pressing Pay sends.
            let fields = hidden_fields(&page(result).unwrap_or_default());
            match fields.get("token") {
                Some(token) => send(
                    format!("http://{}/wallet/pay", s.rails.cardnet.host),
                    &json!({"acquirer": s.rails.host, "ref": id, "token": token, "return": ""}),
                ),
                None => refuse(
                    s,
                    "the wallet's sheet offered no card of yours: the bank did not add it",
                ),
            }
        }
        ("later", ServiceEffectResult::Http { .. }) => {
            let Some(l) = s.rails.later.get(&method) else {
                return vec![];
            };
            let cents = count_of(&payment["amount_cents"]) + count_of(&payment["fee_cents"]);
            send(
                format!("http://{}/api/checkout", l.host),
                &json!({"merchant": l.merchant, "ref": payment["code"],
                        "amount": format!("{}.{:02}", cents / 100, cents % 100),
                        "return": "", "plan": "pay4"}),
            )
        }
        ("pbb", ServiceEffectResult::Http { result }) => {
            // The brand's page lists the banks it is with: theirs must be one of them.
            let approve = format!("http://{}/sepa/approve", p.pays.euro_bank);
            if page(result).is_some_and(|page| page.contains(&approve)) {
                vec![ServiceEffect::Http {
                    request: HttpRequest::get(transfer_url(s, &payment, &approve)),
                    reply_token: format!("pba:{rest}"),
                }]
            } else {
                refuse(s, "that way to pay does not offer your bank")
            }
        }
        ("pba", ServiceEffectResult::Http { result }) => {
            // The bank shows its customer what is asked; the form carries it, sealed.
            let mut fields = hidden_fields(&page(result).unwrap_or_default());
            if !fields.contains_key("seal") {
                return refuse(s, "your bank did not show the payment to approve");
            }
            fields.insert("account".into(), p.pays.euro_account.clone());
            send(
                format!("http://{}/sepa/approve", p.pays.euro_bank),
                &json!(fields),
            )
        }
        _ => vec![],
    }
}
/// The bank's or the wallet's answer to money a persona sent: a refusal is theirs to hear.
fn money_sent(s: &mut ShopState, rest: &str, result: &Result<HttpResponse>, c: &ServiceContext) {
    let Some((payment, key)) = rest.split_once(':') else {
        return;
    };
    let refused = match result {
        Ok(r) if (200..300).contains(&r.status) => return,
        Ok(r) => serde_json::from_slice::<Value>(&r.body)
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_owned))
            .unwrap_or_else(|| format!("status {}", r.status)),
        Err(e) => e.message.clone(),
    };
    let order = s
        .payments
        .get(payment)
        .map(|p| p.order.clone())
        .unwrap_or_default();
    let Some(p) = s
        .people
        .turns
        .get(key)
        .and_then(|t| s.people.personas.get(&t.persona))
        .cloned()
    else {
        return;
    };
    let due = look_at(
        &s.people,
        &p,
        c.tick,
        c.seed,
        &format!("{key}/bank/{payment}"),
    );
    if let Some(turn) = s.people.turns.get_mut(key) {
        turn.problems.push(format!("pay {payment}: {refused}"));
        turn.reasons.push(format!(
            "The money you sent for {} did not go through: {refused}. The payment is still open.",
            if order.is_empty() {
                "that payment".to_owned()
            } else {
                format!("order {order}")
            }
        ));
        if turn.due == 0 || due < turn.due {
            turn.due = due;
        }
    }
}
/// A translation that came back: under the message, where `Translate` shows it.
fn answer_translation(s: &mut ShopState, target: &str, reply: &str) {
    s.people.translating.retain(|t| t != target);
    let Some((conversation, message)) = target.split_once('/') else {
        return;
    };
    let translation = first_object(reply)
        .map(|v| text_of(&v, "translation"))
        .unwrap_or_default();
    if let Some(m) = s
        .conversations
        .get_mut(conversation)
        .and_then(|c| c.messages.get_mut(message))
    {
        if !translation.is_empty() && !m.recalled {
            m.translation = translation;
        }
    }
}
/// `Translate` on a message nobody translated yet: a question for the model.
fn ask_translation(
    s: &mut ShopState,
    actor: &str,
    conversation: &str,
    message: &str,
    tick: u64,
) -> std::result::Result<(), String> {
    let conv = s
        .conversations
        .get(conversation)
        .filter(|c| s.side_in(actor, c).is_some())
        .ok_or("unknown conversation")?;
    let m = conv.messages.get(message).ok_or("unknown message")?;
    if m.recalled {
        return Err("this message was recalled".into());
    }
    let target = format!("{conversation}/{message}");
    if !m.translation.is_empty() || s.people.translating.contains(&target) {
        return Ok(());
    }
    let messages = vec![
        AskMessage::new(
            "system",
            "You translate one chat message between a buyer and a supplier on a wholesale marketplace. If it is not in English, translate it into English. If it is in English, translate it into Simplified Chinese. Keep numbers, prices, units and product names exactly. Answer with one JSON object and nothing else: {\"translation\": \"...\"}",
        ),
        AskMessage::new("user", m.text.clone()),
    ];
    s.take_ask(tick, format!("translate:{target}"), "", "", messages);
    s.people.translating.push(target);
    Ok(())
}

// ---- files --------------------------------------------------------------------------

fn catalogue_lines(s: &ShopState, supplier: &str) -> Vec<Line> {
    let store = s.suppliers.get(supplier).cloned().unwrap_or_default();
    let mut lines = vec![
        Line::Title(format!("{} - Product catalogue", store.name)),
        Line::Text(format!(
            "{} | {} years | {} staff",
            store.location, store.years, store.staff
        )),
    ];
    for part in pdf::wrap(&store.about, 95) {
        lines.push(Line::Text(part));
    }
    for p in s
        .products
        .values()
        .filter(|p| p.supplier == supplier && p.listed())
    {
        lines.push(Line::Gap);
        lines.push(Line::Head(p.title.clone()));
        lines.push(Line::Text(format!(
            "Model {} | minimum order {} {} | lead time {} days",
            p.id,
            p.min_order(),
            p.unit_word(p.min_order()),
            p.lead_days
        )));
        lines.push(Line::Text(format!("Price by quantity (USD): {}", tiers(p))));
        for bullet in &p.bullets {
            lines.push(Line::Text(format!("  - {bullet}")));
        }
    }
    lines.push(Line::Gap);
    lines.push(Line::Text(
        "Simulated document. No goods and no company are real.".into(),
    ));
    lines
}
fn spec_lines(p: &Product) -> Vec<Line> {
    let mut lines = vec![
        Line::Title(p.title.clone()),
        Line::Text(format!("Specification sheet | model {}", p.id)),
        Line::Gap,
    ];
    for part in pdf::wrap(&p.description, 95) {
        lines.push(Line::Text(part));
    }
    lines.push(Line::Gap);
    for bullet in &p.bullets {
        lines.push(Line::Text(format!("- {bullet}")));
    }
    lines.push(Line::Gap);
    lines.push(Line::Text(format!(
        "Minimum order {} {} | lead time {} days",
        p.min_order(),
        p.unit_word(p.min_order()),
        p.lead_days
    )));
    lines.push(Line::Text("Simulated document. No goods are real.".into()));
    lines
}
/// A listing's picture as a photograph: 96 pixels square, a PNG file.
fn photo(product: &str) -> Vec<u8> {
    let (w, h, small) = picture(product);
    let scale = 2u32;
    let mut rgb = Vec::with_capacity((w * scale * h * scale * 3) as usize);
    for y in 0..h * scale {
        for x in 0..w * scale {
            let at = (((y / scale) * w + x / scale) * 4) as usize;
            rgb.extend_from_slice(&small[at..at + 3]);
        }
    }
    pdf::png(w * scale, h * scale, &rgb)
}
/// A file a store's person sends: its name, its media type and its bytes, made from the
/// store's listings as they stand. `item` is `catalogue`, `photo:<listing>` or
/// `spec:<listing>`; a listing of another store is no file of this one.
fn made_file(s: &ShopState, supplier: &str, item: &str) -> Option<(String, &'static str, Vec<u8>)> {
    let (kind, of) = item.split_once(':').unwrap_or((item, ""));
    let listing = s.products.get(of).filter(|x| x.supplier == supplier);
    match (kind, listing) {
        ("catalogue", _) => Some((
            format!("{}-Catalogue.pdf", crate::wholesale::slug(supplier)),
            "application/pdf",
            pdf::document(&catalogue_lines(s, supplier)),
        )),
        ("photo", Some(x)) => Some((format!("{}.png", x.id), "image/png", photo(&x.id))),
        ("spec", Some(x)) => Some((
            format!("{}-Specification.pdf", x.id),
            "application/pdf",
            pdf::document(&spec_lines(x)),
        )),
        _ => None,
    }
}

// ---- the service's two doors --------------------------------------------------------

/// Every request to the wholesale site comes through here: the routes of this module
/// first, then the site's own; and after anything changed, what the change means for the
/// personas and for the mail the site sends.
pub(crate) fn handle(
    state: &mut Value,
    mut s: ShopState,
    c: &ServiceContext,
    r: &HttpRequest,
) -> Result<ServiceTransition> {
    let path = web::path(r);
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let method = r.method.to_ascii_uppercase();
    let before = s.clone();
    let mine = matches!(
        (method.as_str(), parts.as_slice()),
        ("GET", ["api", "ai"])
            | (
                "POST",
                ["api", "messages", "translate"] | ["ai"] | ["api", "ai"]
            )
    );
    if let ["api", "forwarder", ..] = parts.as_slice() {
        if let Some(response) = crate::wholesale_guard::gate(state, &mut s, c, r, &path, &path)? {
            return Ok(ServiceTransition {
                response,
                effects: vec![],
            });
        }
        let b = if method == "GET" {
            Value::Null
        } else {
            web::body(r)?
        };
        let mut effects = Vec::new();
        let done = crate::wholesale_forwarder::route(
            &mut s,
            &c.actor,
            &method,
            &parts,
            &b,
            c.tick,
            &mut effects,
        );
        let response = match done {
            Some(Ok(value)) => {
                if method != "GET" {
                    web::save(state, &s)?;
                    effects.extend(settle(&before, state, c)?);
                }
                HttpResponse::json(200, &value)?
            }
            Some(Err(e)) => {
                effects.clear();
                web::domain::<Value>(Err(e))?
            }
            None => web::error(404, "route not found")?,
        };
        return Ok(ServiceTransition { response, effects });
    }
    if !mine {
        let mut transition = crate::wholesale::handle(state, s, c, r)?;
        if method != "GET" {
            transition.effects.extend(settle(&before, state, c)?);
        }
        return Ok(transition);
    }
    let here = r
        .url
        .split_once("://")
        .and_then(|(_, rest)| rest.find('/').map(|at| rest[at..].to_owned()))
        .unwrap_or_else(|| path.clone());
    let plain = |response: HttpResponse| ServiceTransition {
        response,
        effects: vec![],
    };
    if let Some(response) = crate::wholesale_guard::gate(state, &mut s, c, r, &path, &here)? {
        return Ok(plain(response));
    }
    let actor = c.actor.as_str();
    if method == "GET" {
        return HttpResponse::json(200, &s.ai.get(actor).cloned().unwrap_or_default()).map(plain);
    }
    let b = web::body(r)?;
    let submitted = r
        .header("content-type")
        .is_some_and(|h| h.starts_with("application/x-www-form-urlencoded"));
    let mut params = crate::wholesale::Params::new();
    let (outcome, next): (std::result::Result<Value, String>, &str) = match parts.as_slice() {
        ["api", "messages", "translate"] => {
            let (conversation, message) = (web::text(&b, "conversation"), web::text(&b, "message"));
            params.insert("c".into(), conversation.clone());
            params.insert("t".into(), message.clone());
            (
                ask_translation(&mut s, actor, &conversation, &message, c.tick)
                    .map(|()| json!({"conversation": conversation, "message": message, "translating": true})),
                "/message/messenger.htm",
            )
        }
        _ => (
            crate::wholesale_ai::ask(&mut s, actor, &web::text(&b, "q"), c.tick)
                .map(|index| json!({"asked": web::text(&b, "q").trim(), "turn": index})),
            "/ai",
        ),
    };
    let value = match outcome {
        Ok(v) => v,
        Err(e) => return web::domain::<Value>(Err(e)).map(plain),
    };
    web::save(state, &s)?;
    let effects = settle(&before, state, c)?;
    let response = if submitted {
        let s: ShopState = web::load(state)?;
        crate::wholesale::render(&s, c, next, next, &params)?
    } else {
        HttpResponse::json(200, &value)?
    };
    Ok(ServiceTransition { response, effects })
}

/// After a change: the personas plan, and the site's mail goes out.
fn settle(before: &ShopState, state: &mut Value, c: &ServiceContext) -> Result<Vec<ServiceEffect>> {
    let mut s: ShopState = web::load(state)?;
    let mut effects = Vec::new();
    notice_changes(before, &mut s, c);
    crate::wholesale_mail::notify(before, &mut s, &mut effects);
    s.wake_at = s.next_wake(c.seed);
    if s.people != before.people
        || s.mail != before.mail
        || s.asks != before.asks
        || s.wake_at != before.wake_at
    {
        web::save(state, &s)?;
    }
    Ok(effects)
}

/// What the owner told the site: that time has passed (`wake`), or a model's reply to a
/// question (`ask:<id>`, `{"reply": "<text>"}`).
pub(crate) fn on_told(
    state: &mut Value,
    c: &ServiceContext,
    token: &str,
    data: &Value,
) -> Result<Vec<ServiceEffect>> {
    let before: ShopState = web::load(state)?;
    let mut s = before.clone();
    let mut effects = Vec::new();
    if token == "wake" {
        // Time has passed: orders move on their timers and the monitor sees what changed,
        // at this tick and not only when somebody next asks for a page.
        s.watch(c.tick);
        wake(&mut s, c);
        web::save(state, &s)?;
    } else if let Some(ask) = token.strip_prefix("ask:").and_then(|id| s.asks.remove(id)) {
        let reply = data
            .get("reply")
            .and_then(Value::as_str)
            .or_else(|| data.as_str())
            .unwrap_or("")
            .to_owned();
        let (kind, rest) = ask.purpose.split_once(':').unwrap_or(("", ""));
        match kind {
            "turn" => {
                web::save(state, &s)?;
                effects.extend(answer_turn(state, c, rest, &ask, &reply)?);
            }
            "translate" => {
                answer_translation(&mut s, rest, &reply);
                web::save(state, &s)?;
            }
            "ai" => {
                effects.extend(crate::wholesale_ai::answer(
                    &mut s, rest, &ask, &reply, c.tick,
                ));
                web::save(state, &s)?;
            }
            _ => web::save(state, &s)?,
        }
    } else {
        return Ok(effects);
    }
    effects.extend(settle(&before, state, c)?);
    Ok(effects)
}

/// A timer, or another site's answer.
pub(crate) fn on_effect(
    state: &mut Value,
    c: &ServiceContext,
    token: &str,
    result: &ServiceEffectResult,
) -> Result<Vec<ServiceEffect>> {
    let before: ShopState = web::load(state)?;
    let mut s = before.clone();
    let mut effects = Vec::new();
    match (token.split_once(':'), result) {
        (Some(("aiweb", rest)), ServiceEffectResult::Http { result }) => {
            crate::wholesale_ai::web_answer(&mut s, rest, result, c.tick);
        }
        (Some(("bank", rest)), ServiceEffectResult::Http { result }) => {
            money_sent(&mut s, rest, result, c);
        }
        (Some((step @ ("wadd" | "wsheet" | "wopen" | "later" | "pbb" | "pba"), rest)), _) => {
            effects.extend(pay_step(&mut s, step, rest, result, c));
        }
        (Some(("mail", rest)), ServiceEffectResult::Http { result }) => {
            effects.extend(crate::wholesale_mail::delivered(&mut s, rest, result));
            web::save(state, &s)?;
            return Ok(effects);
        }
        _ => effects.extend(s.on_effect(token, result, c.tick)),
    }
    web::save(state, &s)?;
    effects.extend(settle(&before, state, c)?);
    Ok(effects)
}

// ---- on the page --------------------------------------------------------------------

impl WView<'_> {
    /// `Translate` for a message that has no translation yet: asks for one. `name` says
    /// whose message, so two such buttons on a page are told apart.
    pub(crate) fn translate_ask(
        &self,
        conversation: &str,
        m: &ChatMessage,
        id: &str,
        name: &str,
    ) -> Html {
        let target = format!("{conversation}/{}", m.id);
        if self.s.people.translating.contains(&target) {
            return span("fine")
                .id(format!("{id}-translating"))
                .text("Translating. Reload to see it.");
        }
        form(
            &format!("translate-{}", m.id),
            "/api/messages/translate",
            "post",
        )
        .child(hidden("conversation", conversation))
        .child(hidden("message", &m.id))
        .child(
            button(
                &format!("translate-{}-go", m.id),
                format!("Translate {name}"),
            )
            .class("textlink"),
        )
    }
}
