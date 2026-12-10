//! The mail the wholesale site sends as itself: a sign-in code, a new message, a
//! quotation, an order's steps, an enforcement notice. Each goes to the address in the
//! account's settings, through the world's mail services, from the site's own address
//! (`mail.from`, at a domain the mail service lets this site send as).
//!
//! The world has no mail exchangers: the site offers a letter to each of `mail.hosts` in
//! turn, and the one that serves the address takes it. What to send is read off the
//! change itself (the state before against the state after), so every way a message or an
//! order can change is covered, whichever part of the site made the change.
use crate::{money, ShopState};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::ServiceEffect;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

fn zero(n: &u64) -> bool {
    *n == 0
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SiteMail {
    /// The site's own address: `no-reply@alibaba.com`. Empty sends nothing.
    pub from: String,
    /// The mail services to offer a letter to, in order: `http://mail.google.com`.
    pub hosts: Vec<String>,
    /// Letters on their way, by id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub outbox: BTreeMap<String, Letter>,
    #[serde(skip_serializing_if = "zero")]
    pub next: u64,
    /// The enforcement notices already mailed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    /// How many letters a mail service took, and how many none would take.
    #[serde(skip_serializing_if = "zero")]
    pub delivered: u64,
    #[serde(skip_serializing_if = "zero")]
    pub undelivered: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Letter {
    pub to: String,
    pub subject: String,
    pub body: String,
}

fn offer(mail: &SiteMail, id: &str, host: usize) -> Option<ServiceEffect> {
    let letter = mail.outbox.get(id)?;
    let request = HttpRequest::json(
        "POST",
        format!("{}/api/messages", mail.hosts.get(host)?.trim_end_matches('/')),
        &json!({"from": mail.from, "to": [letter.to], "subject": letter.subject, "body": letter.body}),
    )
    .ok()?;
    Some(ServiceEffect::HttpAsService {
        request,
        reply_token: format!("mail:{id}:{host}"),
    })
}
/// One letter to one actor, if the account has an address.
fn send(
    s: &mut ShopState,
    actor: &str,
    subject: String,
    body: String,
    effects: &mut Vec<ServiceEffect>,
) {
    let to = match s.accounts.get(actor) {
        Some(a) if !a.email.trim().is_empty() => a.email.trim().to_owned(),
        _ => return,
    };
    if s.mail.from.is_empty() || s.mail.hosts.is_empty() || s.people.personas.contains_key(actor) {
        return;
    }
    s.mail.next += 1;
    let id = format!("l{}", s.mail.next);
    s.mail.outbox.insert(
        id.clone(),
        Letter {
            to,
            subject,
            body: format!(
                "{body}\n\nThis is a simulated notification from {}. Nothing here is real.",
                s.brand
            ),
        },
    );
    effects.extend(offer(&s.mail, &id, 0));
}
/// A mail service answered: taken, or the next one is offered the letter.
pub(crate) fn delivered(
    s: &mut ShopState,
    rest: &str,
    result: &Result<HttpResponse>,
) -> Vec<ServiceEffect> {
    let Some((id, host)) = rest.split_once(':') else {
        return vec![];
    };
    let host: usize = host.parse().unwrap_or(usize::MAX);
    if !s.mail.outbox.contains_key(id) {
        return vec![];
    }
    if result
        .as_ref()
        .is_ok_and(|r| (200..300).contains(&r.status))
    {
        s.mail.outbox.remove(id);
        s.mail.delivered += 1;
        return vec![];
    }
    match offer(&s.mail, id, host.saturating_add(1)) {
        Some(effect) => vec![effect],
        None => {
            s.mail.outbox.remove(id);
            s.mail.undelivered += 1;
            vec![]
        }
    }
}

/// What changed between `before` and `s`, as letters to the people it concerns.
pub(crate) fn notify(before: &ShopState, s: &mut ShopState, effects: &mut Vec<ServiceEffect>) {
    if s.mail.from.is_empty() || s.mail.hosts.is_empty() {
        return;
    }
    let mut letters: Vec<(String, String, String)> = Vec::new();
    // A sign-in code that was just made.
    for (actor, session) in &s.security.sessions {
        let old = before.security.sessions.get(actor);
        if !session.code.is_empty()
            && old.is_none_or(|o| o.code != session.code || o.code_tick != session.code_tick)
        {
            letters.push((
                actor.clone(),
                format!("{} is your {} verification code", session.code, s.brand),
                format!(
                    "Your verification code is {}.\n\nEnter it on the sign-in page. If you did not ask for it, ignore this message.",
                    session.code
                ),
            ));
        }
    }
    // Enforcement notices, each once, however they came into the state.
    let fresh: Vec<_> = s
        .security
        .notices
        .values()
        .filter(|n| !s.mail.notices.contains(&n.id))
        .cloned()
        .collect();
    for n in fresh {
        let words = match n.kind.as_str() {
            crate::wholesale_guard::WARNING => "Risk-control warning on your account",
            crate::wholesale_guard::TAKEDOWN => "A listing of yours was removed",
            crate::wholesale_guard::RESTRICTION => "Your account was restricted",
            crate::wholesale_guard::SUSPENSION => "Your account was suspended",
            _ => "A notice on your account",
        };
        letters.push((
            n.actor.clone(),
            words.to_owned(),
            format!(
                "{words}.\n\nReason: {}{}\n\nSee the notice under My Alibaba, Notices.",
                n.reason,
                if n.listing.is_empty() {
                    String::new()
                } else {
                    format!("\nListing: {}", n.listing)
                }
            ),
        ));
        s.mail.notices.push(n.id);
    }
    // New messages, to the other end.
    for conv in s.conversations.values() {
        let old = before.conversations.get(&conv.id);
        for m in conv.messages.values() {
            if old.is_some_and(|o| o.messages.contains_key(&m.id)) || m.recalled {
                continue;
            }
            let store = s.suppliers.get(&conv.supplier);
            let to: Vec<String> = if m.side == "buyer" {
                store.map(|x| x.members.clone()).unwrap_or_default()
            } else {
                vec![conv.buyer.clone()]
            };
            let from = if m.from.is_empty() {
                store.map_or_else(String::new, |x| x.contact.clone())
            } else {
                s.person(&m.from)
            };
            // What the message carries besides its words.
            let mut said = m.text.clone();
            if let Some(a) = &m.attachment {
                said.push_str(&format!("\n[File: {}]", a.name));
            }
            if let Some(card) = &m.card {
                said.push_str(&format!("\n[{} {}]", card.kind, card.id));
            }
            for actor in to {
                letters.push((
                    actor,
                    format!("New message from {from}"),
                    format!(
                        "{from} wrote to you on {}:\n\n{}\n\nAnswer in the messenger: http://message.alibaba.com/message/messenger.htm?c={}",
                        s.brand,
                        said.trim(),
                        conv.id
                    ),
                ));
            }
        }
    }
    // A quote on a request, to the buyer.
    for i in s.inquiries.values() {
        let old = before.inquiries.get(&i.id);
        for (supplier, quote) in &i.quotes {
            if old.and_then(|o| o.quotes.get(supplier)) == Some(quote) {
                continue;
            }
            let name = s
                .suppliers
                .get(supplier)
                .map_or_else(|| supplier.clone(), |x| x.name.clone());
            letters.push((
                i.buyer.clone(),
                format!("{name} quoted your request {}", i.id),
                format!(
                    "{name} quoted {} per {} for {} {} of {}.\n{}\n\nSee it and order: http://alibaba.com/rfq/{}",
                    money(quote.price_cents),
                    if i.unit.is_empty() { "piece" } else { i.unit.as_str() },
                    i.qty,
                    i.unit,
                    i.title,
                    quote.text,
                    i.id
                ),
            ));
        }
    }
    // An order placed, or moved to another step, to both ends but the one who did it.
    for o in s.orders.values() {
        if o.supplier.is_empty()
            || before
                .orders
                .get(&o.id)
                .is_some_and(|x| x.status == o.status)
        {
            continue;
        }
        let by = o.events.last().map_or("", |e| e.by.as_str());
        let what = o.events.last().map_or("", |e| e.what.as_str());
        let item = o
            .items
            .first()
            .map_or_else(String::new, |i| format!("{} x {}", i.qty, i.title));
        let mut to = vec![o.buyer.clone()];
        to.extend(
            s.suppliers
                .get(&o.supplier)
                .map(|x| x.members.clone())
                .unwrap_or_default(),
        );
        for actor in to.into_iter().filter(|a| a != by) {
            letters.push((
                actor,
                format!("Order {}: {}", o.id, o.status),
                format!(
                    "Order {} ({item}, {}) is now: {}.\n{what}\n\nSee the order: http://biz.alibaba.com/order/{}",
                    o.id,
                    money(o.total_cents),
                    o.status,
                    o.id
                ),
            ));
        }
    }
    // A payment that came in, or failed, to whoever was paying.
    for pay in s.payments.values() {
        let was = before.payments.get(&pay.id).map(|x| x.status.as_str());
        if was == Some(pay.status.as_str())
            || ![crate::wholesale_pay::PAID, crate::wholesale_pay::FAILED]
                .contains(&pay.status.as_str())
        {
            continue;
        }
        let words = pay.purpose_words();
        letters.push((
            pay.payer.clone(),
            format!("{words}: {}", pay.status),
            format!(
                "{words} of {} {} is {}.{}\n\nSee the payment: http://biz.alibaba.com/payment/{}",
                money(pay.amount_cents),
                pay.method_words(),
                pay.status,
                if pay.decline.is_empty() {
                    String::new()
                } else {
                    format!("\n{}", pay.decline)
                },
                pay.id
            ),
        ));
    }
    for (actor, subject, body) in letters {
        send(s, &actor, subject, body, effects);
    }
}
