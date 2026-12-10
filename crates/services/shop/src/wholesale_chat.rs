//! The messenger beyond plain text, and the documents a supplier sends through it: a file
//! attached to a message, a card (a listing, an order, a quotation, a proforma invoice, a
//! request for quotation) shown in one, a message that answers another, what a reader
//! thought of a message, a group chat, an order drafted from a conversation, and what a
//! store's messenger says by itself (a welcome line, an auto-reply).
//!
//! Routes. `POST /api/messages` (`conversation` or `supplier`/`product`, `text`,
//! `reply_to`, `card_kind` + `card_id`, a file as the multipart field `file` or as JSON
//! `attachment: {name, mime, data}` in base64), `POST /api/messages/feedback`
//! (`conversation`, `message`, `mark`: `helpful`, `unhelpful` or `none`),
//! `POST /api/conversations/<id>/members` (`person`), `/leave` (`person`, or oneself),
//! `/title` (`title`), `/rate` (`stars`), `/draft-order` (the fields of a draft),
//! `POST /api/documents/quotation`, `/api/documents/invoice` (`order`),
//! `/api/documents/<id>/order` (the buyer) and `/draft` (the store),
//! `POST /api/seller/messenger-settings` (`welcome`, `auto_reply`). `GET
//! /api/conversations/<id>`, `/api/documents`, `/api/documents/<id>`,
//! `/api/seller/messenger-settings`, `/message/file/<conversation>/<message>` (the file's
//! own bytes), `/doc/<id>` (the page) and `/doc/<id>.txt` (the same as text).
//!
//! Element ids. In a thread, beside the messenger's own: `chat-members`, `chat-rating`,
//! `msg-<id>-auto`, `msg-<id>-quote`, `msg-<id>-file`, `msg-<id>-card` (`-card-kind`,
//! `-card-link`, `-confirm`), `msg-<id>-reply`, `msg-<id>-marks`, `helpful-<id>`,
//! `unhelpful-<id>` (each with `-go`), `replying`, `reply-cancel`, `attach`
//! (`attach-file`, `attach-text`, `attach-go`), `chat-product`, `chat-order`,
//! `chat-quote`, `chat-invoice`, `chat-draft`, `chat-group`, `chat-rate` (each a button
//! `-go`), `chat-settings`. The panels they open: `send-product-<listing>`,
//! `send-order-<order>`, `invoice-order-<order>`, `qdoc` (`q-product-<n>`, `q-title-<n>`,
//! `q-sku-<n>`, `q-qty-<n>`, `q-unit-<n>`, `q-price-<n>`, `q-shipping`, `q-incoterm`,
//! `q-lead`, `q-deposit`, `q-valid`, `q-notes`, `qdoc-go`), `cdraft` (`cd-product`,
//! `cd-title`, `cd-qty`, `cd-price`, `cd-incoterm`, `cd-shipping`, `cd-deposit`,
//! `cd-days`, `cdraft-go`), `member-<n>`, `remove-<person>`, `group-leave`, `group-add`
//! (`group-add-person`, `group-add-go`), `group-title` (`group-title-text`,
//! `group-title-go`), `rating`, `rate-<n>`, `panel-empty`. A document's page: `lead`,
//! `doc-date`, `doc-valid`, `doc-lapsed`, `doc-order-ref`, `doc-supplier`, `doc-contact`,
//! `doc-buyer`, `dl-<n>` (`-n`, `-q`, `-p`), `doc-subtotal`, `doc-shipping`,
//! `doc-discount`, `total`, `doc-term`, `doc-lead`, `doc-initial`, `doc-balance`,
//! `doc-notes`, `doc-bank` (`wire-beneficiary`, `wire-bank`, `wire-routing`,
//! `wire-account`, `wire-memo`), `doc-download`, `doc-chat`, `doc-order`, `doc-draft`,
//! `doc-order-link`, `doc-stock`. Messenger settings: `mset` (`mset-welcome`, `mset-auto`,
//! `mset-go`), `mset-saved`, `mset-open`.
use crate::wholesale::{cents, date, stamp, ChatMessage, Conversation, Params};
use crate::wholesale::{CLOSED, TO_CONFIRM, UNPAID};
use crate::wholesale_trade::{Terms, Trade, INCOTERMS};
use crate::wholesale_view::{min_order, range, thousands, WView};
use crate::{money, Order, OrderItem, ShopState};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::{ServiceContext, ServiceEffect};
use cw_service_common as web;
use cw_service_common::civil::DAY_US;
use cw_service_common::html::{button, div, el, form, hidden, href, label, span, text_input, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The largest file a message carries. The bytes live in the site's state.
pub(crate) const ATTACHMENT_LIMIT: usize = 64 * 1024;
/// The most lines a quotation has, and how many its form offers.
const DOC_LINES: usize = 12;
const FORM_LINES: usize = 3;
/// The most people a group chat holds beside its two ends.
const GROUP_LIMIT: usize = 20;
const MESSENGER: &str = "/message/messenger.htm";
pub(crate) const QUOTATION: &str = "quotation";
pub(crate) const INVOICE: &str = "invoice";

/// A file sent with a message or a request: what it is called, its media type, its size,
/// its bytes in base64, and the fingerprint (FNV-1a, hex) two copies share.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub print: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub data: String,
}
/// What a message shows besides its words: `product`, `order`, `quotation`, `invoice`,
/// `rfq`, and the id of the thing.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Card {
    pub kind: String,
    pub id: String,
}
/// A quotation (`QT-<n>`) or a proforma invoice (`PI-<n>`): a document of the supplier's,
/// addressed to one buyer, that either can open, print and download.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Doc {
    pub id: String,
    /// `quotation` or `invoice`.
    pub kind: String,
    pub supplier: String,
    pub buyer: String,
    pub by: String,
    pub tick: u64,
    pub conversation: String,
    /// The request it answers and the order it bills, when it has one.
    pub inquiry: String,
    pub order: String,
    pub lines: Vec<DocLine>,
    pub shipping_cents: u64,
    pub incoterm: String,
    pub lead_days: u64,
    pub deposit_percent: u64,
    /// The tick the offer lapses at; 0 never does.
    pub valid_until: u64,
    pub notes: String,
    /// What a coupon took off the order an invoice bills.
    #[serde(skip_serializing_if = "crate::zero")]
    pub discount_cents: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DocLine {
    pub title: String,
    pub product: String,
    pub sku: String,
    pub qty: u64,
    pub unit: String,
    pub price_cents: u64,
}
/// What a store's messenger says by itself: the first line of a conversation a buyer
/// opens, and the answer to a buyer's first message while nobody of the store has written.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Messenger {
    pub welcome: String,
    pub auto_reply: String,
}
/// What a message carries besides its words.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Extras {
    pub attachment: Option<Attachment>,
    pub card: Option<Card>,
    pub reply_to: String,
}
/// One line of a quotation as a form or a JSON body gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LineIn {
    pub title: String,
    pub product: String,
    pub sku: String,
    pub qty: u64,
    pub unit: String,
    pub price_cents: u64,
}
/// A quotation as a form or a JSON body gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct QuoteIn {
    pub conversation: String,
    pub buyer: String,
    pub inquiry: String,
    pub lines: Vec<LineIn>,
    pub shipping_cents: u64,
    pub incoterm: String,
    pub lead_days: u64,
    pub deposit_percent: u64,
    pub valid_until: u64,
    pub notes: String,
}

impl Doc {
    /// The goods before shipping and any coupon.
    pub fn subtotal_cents(&self) -> u64 {
        self.lines.iter().map(|l| l.qty * l.price_cents).sum()
    }
    pub fn total_cents(&self) -> u64 {
        (self.subtotal_cents() + self.shipping_cents).saturating_sub(self.discount_cents)
    }
    /// The part paid first when the document names a share; the whole otherwise.
    pub fn initial_cents(&self) -> u64 {
        if (1..100).contains(&self.deposit_percent) {
            (self.total_cents() * self.deposit_percent).div_ceil(100)
        } else {
            self.total_cents()
        }
    }
    pub fn balance_cents(&self) -> u64 {
        self.total_cents() - self.initial_cents()
    }
    /// Whether the offer's time is over.
    pub fn lapsed(&self, tick: u64) -> bool {
        self.valid_until > 0 && tick >= self.valid_until
    }
    /// `Quotation` or `Proforma invoice`.
    pub fn kind_words(&self) -> &'static str {
        if self.kind == INVOICE {
            "Proforma invoice"
        } else {
            "Quotation"
        }
    }
}

// ---- bytes ---------------------------------------------------------------------------
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}
/// The bytes of a base64 text; `None` when it is not one. White space is passed over.
fn unbase64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}
fn fnv_hex(bytes: &[u8]) -> String {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in bytes {
        h = (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}
/// `812 bytes`, `12.3 KB`.
pub(crate) fn size_words(n: u64) -> String {
    if n < 1024 {
        format!("{n} byte{}", if n == 1 { "" } else { "s" })
    } else {
        format!("{}.{} KB", n / 1024, (n % 1024) * 10 / 1024)
    }
}
impl Attachment {
    /// A file as it was sent. One larger than a message carries is refused.
    pub(crate) fn of(name: &str, mime: &str, bytes: &[u8]) -> std::result::Result<Self, String> {
        if bytes.is_empty() {
            return Err("the file is empty".into());
        }
        if bytes.len() > ATTACHMENT_LIMIT {
            return Err(format!(
                "the file is {}; a message carries a file of at most {}",
                size_words(bytes.len() as u64),
                size_words(ATTACHMENT_LIMIT as u64)
            ));
        }
        // A name is one path segment a header and a page can print.
        let name: String = name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_control() && *c != '"')
            .take(120)
            .collect();
        let name = name.trim();
        let mime = mime.trim();
        let plain = !mime.is_empty()
            && mime.len() <= 100
            && mime
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/+-.;= ".contains(c));
        Ok(Self {
            name: if name.is_empty() { "file" } else { name }.to_owned(),
            mime: if plain {
                mime
            } else {
                "application/octet-stream"
            }
            .to_owned(),
            size: bytes.len() as u64,
            print: fnv_hex(bytes),
            data: base64(bytes),
        })
    }
    /// The file's own bytes.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        unbase64(&self.data).unwrap_or_default()
    }
    /// The size a page prints: the one recorded, or the bytes' own when a world wrote the
    /// file into the state without one.
    pub(crate) fn length(&self) -> u64 {
        if self.size > 0 {
            self.size
        } else {
            self.bytes().len() as u64
        }
    }
}

// ---- the state -----------------------------------------------------------------------
fn next_message_id(c: &Conversation) -> String {
    let mut n = c.messages.len() + 1;
    while c.messages.contains_key(&format!("m{n:04}")) {
        n += 1;
    }
    format!("m{n:04}")
}
fn push_line(
    c: &mut Conversation,
    from: &str,
    side: &str,
    text: &str,
    extras: Extras,
    auto: bool,
    tick: u64,
) -> ChatMessage {
    let m = ChatMessage {
        id: next_message_id(c),
        from: from.to_owned(),
        side: side.to_owned(),
        text: text.trim().to_owned(),
        tick,
        attachment: extras.attachment,
        card: extras.card,
        reply_to: extras.reply_to,
        auto,
        ..ChatMessage::default()
    };
    c.messages.insert(m.id.clone(), m.clone());
    m
}
/// Whether someone of the store has written in the conversation themselves.
pub(crate) fn answered(c: &Conversation) -> bool {
    c.messages
        .values()
        .any(|m| m.side == "supplier" && !m.auto && !m.recalled)
}

impl ShopState {
    /// One message with whatever it carries, from whichever end the actor holds. A buyer
    /// who names a supplier (or a listing) instead of a conversation opens the
    /// conversation with this message; the store's welcome line goes in before it, and
    /// its auto-reply after a buyer's first message nobody of the store has answered.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn post_message(
        &mut self,
        actor: &str,
        conversation: &str,
        supplier: &str,
        product: &str,
        text: &str,
        extras: Extras,
        tick: u64,
    ) -> std::result::Result<(String, ChatMessage), String> {
        if text.trim().is_empty() && extras.attachment.is_none() && extras.card.is_none() {
            return Err("message required".into());
        }
        let (id, fresh) = if conversation.is_empty() {
            let supplier = if supplier.is_empty() {
                self.product(product)?.supplier.clone()
            } else {
                supplier.to_owned()
            };
            let before = self.conversations.len();
            let id = self.conversation_with(actor, &supplier, product)?;
            (id, self.conversations.len() > before)
        } else {
            (conversation.to_owned(), false)
        };
        let c = self.conversations.get(&id).ok_or("unknown conversation")?;
        let side = self.side_in(actor, c).ok_or("unknown conversation")?;
        if !extras.reply_to.is_empty() && !c.messages.contains_key(&extras.reply_to) {
            return Err("the message answered is not in this conversation".into());
        }
        if let Some(card) = &extras.card {
            self.card_allowed(actor, c, card)?;
        }
        let own = self
            .suppliers
            .get(&c.supplier)
            .map(|s| s.messenger.clone())
            .unwrap_or_default();
        let c = self
            .conversations
            .get_mut(&id)
            .ok_or("unknown conversation")?;
        if fresh && !own.welcome.trim().is_empty() {
            push_line(
                c,
                "",
                "supplier",
                &own.welcome,
                Extras::default(),
                true,
                tick,
            );
        }
        let m = push_line(c, actor, side, text, extras, false, tick);
        let first = c.messages.values().filter(|x| x.side == "buyer").count() == 1;
        if side == "buyer" && first && !answered(c) && !own.auto_reply.trim().is_empty() {
            push_line(
                c,
                "",
                "supplier",
                &own.auto_reply,
                Extras::default(),
                true,
                tick,
            );
        }
        Ok((id, m))
    }
    /// Whether the actor may put this card in this conversation: the thing exists, the
    /// actor may see it, and an order or a document is one between these two parties.
    fn card_allowed(
        &self,
        actor: &str,
        c: &Conversation,
        card: &Card,
    ) -> std::result::Result<(), String> {
        match card.kind.as_str() {
            "product" => self
                .listing_for(actor, &card.id)
                .map(|_| ())
                .ok_or_else(|| "unknown product".into()),
            "order" => self
                .order_for(actor, &card.id)
                .filter(|o| o.buyer == c.buyer && o.supplier == c.supplier)
                .map(|_| ())
                .ok_or_else(|| "unknown order".into()),
            kind @ (QUOTATION | INVOICE) => self
                .doc_for(actor, &card.id)
                .filter(|d| d.kind == kind && d.buyer == c.buyer && d.supplier == c.supplier)
                .map(|_| ())
                .ok_or_else(|| "unknown document".into()),
            "rfq" => self
                .inquiry_for(actor, &card.id)
                .filter(|i| i.buyer == c.buyer)
                .map(|_| ())
                .ok_or_else(|| "unknown request".into()),
            _ => Err("a card is a product, an order, a quotation, an invoice or an rfq".into()),
        }
    }
    /// A document as its buyer or its store may read it.
    pub(crate) fn doc_for(&self, actor: &str, id: &str) -> Option<&Doc> {
        let d = self.documents.get(id)?;
        (d.buyer == actor || self.runs(actor, &d.supplier)).then_some(d)
    }
    /// Every document the actor may read, newest first.
    pub(crate) fn docs_of(&self, actor: &str) -> Vec<&Doc> {
        let mut v: Vec<&Doc> = self
            .documents
            .values()
            .filter(|d| d.buyer == actor || self.runs(actor, &d.supplier))
            .collect();
        v.sort_by(|a, b| b.tick.cmp(&a.tick).then_with(|| a.id.cmp(&b.id)));
        v
    }
    fn take_doc_id(&self, prefix: &str) -> String {
        let mut n = self
            .documents
            .keys()
            .filter(|k| k.starts_with(prefix))
            .count()
            + 1;
        while self.documents.contains_key(&format!("{prefix}{n}")) {
            n += 1;
        }
        format!("{prefix}{n}")
    }
    /// Puts a card into a conversation as the actor's own line. The conversation is one
    /// the actor holds an end of; anything else is left alone.
    fn post_card(
        &mut self,
        actor: &str,
        conversation: &str,
        kind: &str,
        id: &str,
        text: &str,
        tick: u64,
    ) -> Option<ChatMessage> {
        let side = self
            .conversations
            .get(conversation)
            .and_then(|c| self.side_in(actor, c))?;
        let c = self.conversations.get_mut(conversation)?;
        let extras = Extras {
            card: Some(Card {
                kind: kind.to_owned(),
                id: id.to_owned(),
            }),
            ..Extras::default()
        };
        Some(push_line(c, actor, side, text, extras, false, tick))
    }
    /// A store writes a quotation for the buyer of a conversation: `QT-<n>`, posted into
    /// the conversation as a card.
    pub(crate) fn write_quotation(
        &mut self,
        actor: &str,
        q: QuoteIn,
        tick: u64,
    ) -> std::result::Result<(Doc, ChatMessage), String> {
        let store = self
            .store_of(actor)
            .ok_or("only a supplier writes a quotation")?
            .id
            .clone();
        let (conversation, buyer) = if q.conversation.is_empty() {
            if q.buyer.trim().is_empty() || !self.known(q.buyer.trim()) {
                return Err("name the conversation or the buyer the quotation is for".into());
            }
            let buyer = q.buyer.trim().to_owned();
            (self.conversation_with(&buyer, &store, "")?, buyer)
        } else {
            let c = self
                .conversations
                .get(&q.conversation)
                .filter(|c| c.supplier == store)
                .ok_or("unknown conversation")?;
            (c.id.clone(), c.buyer.clone())
        };
        if q.lines.is_empty() {
            return Err("a quotation has at least one line".into());
        }
        if q.lines.len() > DOC_LINES {
            return Err(format!("a quotation has at most {DOC_LINES} lines"));
        }
        let incoterm = q.incoterm.trim().to_ascii_uppercase();
        if !incoterm.is_empty() && !INCOTERMS.iter().any(|(t, ..)| *t == incoterm) {
            return Err("the trade term is one of EXW, FOB, CIF and DDP".into());
        }
        if q.deposit_percent > 100 {
            return Err("the initial payment is a share of 100".into());
        }
        if q.valid_until > 0 && q.valid_until <= tick {
            return Err("the quotation must be valid until a later day".into());
        }
        if !q.inquiry.is_empty()
            && !self
                .inquiry_for(actor, &q.inquiry)
                .is_some_and(|i| i.buyer == buyer)
        {
            return Err("unknown request".into());
        }
        let mut lines = Vec::new();
        let mut total = q.shipping_cents;
        for (n, l) in q.lines.iter().enumerate() {
            let at = n + 1;
            if l.qty == 0 || l.price_cents == 0 {
                return Err(format!("line {at} needs a quantity and a unit price"));
            }
            let mut line = DocLine {
                title: l.title.trim().to_owned(),
                sku: l.sku.trim().to_owned(),
                qty: l.qty,
                unit: l.unit.trim().to_owned(),
                price_cents: l.price_cents,
                ..DocLine::default()
            };
            if !l.product.trim().is_empty() {
                let p = self
                    .products
                    .get(l.product.trim())
                    .filter(|p| p.supplier == store)
                    .ok_or_else(|| format!("line {at} names a listing that is not this store's"))?;
                if !line.sku.is_empty()
                    && !p.skus.is_empty()
                    && !p
                        .skus
                        .iter()
                        .any(|s| s.id == line.sku || s.name == line.sku)
                {
                    return Err(format!(
                        "line {at} names a variant the listing does not have"
                    ));
                }
                line.product.clone_from(&p.id);
                if line.title.is_empty() {
                    line.title.clone_from(&p.title);
                }
                if line.unit.is_empty() {
                    line.unit = p.unit_word(1);
                }
            }
            if line.title.is_empty() {
                return Err(format!("line {at} needs a listing or a title"));
            }
            if line.unit.is_empty() {
                line.unit = "piece".into();
            }
            total = l
                .price_cents
                .checked_mul(l.qty)
                .and_then(|x| total.checked_add(x))
                .ok_or("the quotation is too large")?;
            lines.push(line);
        }
        let id = self.take_doc_id("QT-");
        let doc = Doc {
            id: id.clone(),
            kind: QUOTATION.into(),
            supplier: store.clone(),
            buyer,
            by: actor.to_owned(),
            tick,
            conversation: conversation.clone(),
            inquiry: q.inquiry.clone(),
            lines,
            shipping_cents: q.shipping_cents,
            incoterm,
            lead_days: q.lead_days,
            deposit_percent: q.deposit_percent,
            valid_until: q.valid_until,
            notes: q.notes.trim().to_owned(),
            ..Doc::default()
        };
        self.documents.insert(id.clone(), doc.clone());
        // The store's quote on the request points at its document.
        if let Some(quote) = self
            .inquiries
            .get_mut(&q.inquiry)
            .and_then(|i| i.quotes.get_mut(&store))
        {
            quote.document.clone_from(&id);
        }
        let text = format!("Quotation {id}: {}", money(doc.total_cents()));
        let m = self
            .post_card(actor, &conversation, QUOTATION, &id, &text, tick)
            .ok_or("unknown conversation")?;
        Ok((doc, m))
    }
    /// A store makes a proforma invoice from one of its orders: `PI-<n>`, with the
    /// order's lines and terms, posted into the conversation with its buyer.
    pub(crate) fn write_invoice(
        &mut self,
        actor: &str,
        order: &str,
        tick: u64,
    ) -> std::result::Result<(Doc, ChatMessage), String> {
        let o = self
            .orders
            .get(order)
            .filter(|o| self.runs(actor, &o.supplier))
            .ok_or("unknown order")?
            .clone();
        if o.status == CLOSED {
            return Err("the order is closed".into());
        }
        let conversation = self.conversation_with(&o.buyer, &o.supplier, "")?;
        let lines = o
            .items
            .iter()
            .map(|i| DocLine {
                title: i.title.clone(),
                product: i.product.clone(),
                sku: i.sku.clone(),
                qty: i.qty,
                unit: self
                    .products
                    .get(&i.product)
                    .map_or_else(|| "piece".to_owned(), |p| p.unit_word(1)),
                price_cents: i.price_cents,
            })
            .collect();
        let id = self.take_doc_id("PI-");
        let doc = Doc {
            id: id.clone(),
            kind: INVOICE.into(),
            supplier: o.supplier.clone(),
            buyer: o.buyer.clone(),
            by: actor.to_owned(),
            tick,
            conversation: conversation.clone(),
            inquiry: o.inquiry.clone(),
            order: o.id.clone(),
            lines,
            shipping_cents: o.trade.shipping_cents,
            incoterm: o.trade.incoterm.clone(),
            lead_days: o.trade.ship_days,
            deposit_percent: o.trade.deposit_percent,
            discount_cents: o.discount_cents,
            ..Doc::default()
        };
        self.documents.insert(id.clone(), doc.clone());
        let text = format!(
            "Proforma invoice {id} for order {}: {}",
            o.id,
            money(doc.total_cents())
        );
        let m = self
            .post_card(actor, &conversation, INVOICE, &id, &text, tick)
            .ok_or("unknown conversation")?;
        Ok((doc, m))
    }
    /// Why an order cannot be placed on this quotation now, if it cannot.
    pub(crate) fn quotation_closed(&self, d: &Doc, tick: u64) -> Option<String> {
        if d.kind != QUOTATION {
            return Some("only a quotation is ordered on".into());
        }
        if !d.order.is_empty() {
            return Some(format!("order {} was already made from {}", d.order, d.id));
        }
        if d.lapsed(tick) {
            return Some(format!(
                "{} lapsed on {}; ask the supplier for a new quotation",
                d.id,
                date(d.valid_until - 1)
            ));
        }
        None
    }
    /// The first listing of a quotation the stock does not cover, with what is left.
    pub(crate) fn quotation_short(&self, d: &Doc) -> Option<(String, u64)> {
        let mut wanted: BTreeMap<&str, u64> = BTreeMap::new();
        for l in d.lines.iter().filter(|l| !l.product.is_empty()) {
            *wanted.entry(l.product.as_str()).or_default() += l.qty;
        }
        wanted.into_iter().find_map(|(id, qty)| {
            let p = self.products.get(id)?;
            (qty > p.stock).then(|| (p.title.clone(), p.stock))
        })
    }
    /// An order on a quotation's terms. Its buyer places it (the stock is held and the
    /// first payment falls due); its store drafts it (the buyer confirms it first). One
    /// order per quotation, while the quotation is valid.
    pub(crate) fn order_on_quotation(
        &mut self,
        actor: &str,
        doc: &str,
        as_buyer: bool,
        tick: u64,
    ) -> std::result::Result<Order, String> {
        let d = self
            .doc_for(actor, doc)
            .filter(|d| {
                if as_buyer {
                    d.buyer == actor
                } else {
                    self.runs(actor, &d.supplier)
                }
            })
            .ok_or("unknown quotation")?
            .clone();
        if let Some(why) = self.quotation_closed(&d, tick) {
            return Err(why);
        }
        let terms = Terms {
            incoterm: d.incoterm.clone(),
            ship_days: d.lead_days,
            shipping_cents: d.shipping_cents,
            deposit_percent: d.deposit_percent,
            ..Terms::default()
        }
        .checked()?;
        let mut total = 0u64;
        for l in &d.lines {
            total = l
                .price_cents
                .checked_mul(l.qty)
                .and_then(|x| total.checked_add(x))
                .ok_or("the order is too large")?;
        }
        if total == 0 {
            return Err("the quotation has no lines".into());
        }
        if as_buyer {
            if let Some((title, stock)) = self.quotation_short(&d) {
                return Err(format!("only {stock} of {title} in stock"));
            }
            for l in &d.lines {
                if let Some(p) = self.products.get_mut(&l.product) {
                    p.stock -= l.qty;
                    p.sold += l.qty;
                }
            }
            if let Some(i) = self.inquiries.get_mut(&d.inquiry) {
                i.status = "Ordered".into();
            }
        }
        let id = self.take_order_id("");
        let mut order = Order {
            confirmation: crate::confirmation("TA", &d.buyer, &id),
            id: id.clone(),
            buyer: d.buyer.clone(),
            tick,
            items: d
                .lines
                .iter()
                .map(|l| OrderItem {
                    product: l.product.clone(),
                    title: l.title.clone(),
                    qty: l.qty,
                    price_cents: l.price_cents,
                    sku: l.sku.clone(),
                })
                .collect(),
            total_cents: total,
            status: if as_buyer { UNPAID } else { TO_CONFIRM }.into(),
            supplier: d.supplier.clone(),
            inquiry: d.inquiry.clone(),
            ..Order::default()
        };
        order.trade = Trade {
            drafted_by: actor.to_owned(),
            drafted: tick.max(1),
            confirmed: if as_buyer { tick.max(1) } else { 0 },
            ..Trade::default()
        };
        order.set_terms(terms);
        order.note(
            tick,
            actor,
            if as_buyer {
                format!("Order placed on quotation {}", d.id)
            } else {
                format!("Order drafted by the supplier from quotation {}", d.id)
            },
        );
        self.orders.insert(id.clone(), order.clone());
        if let Some(d) = self.documents.get_mut(doc) {
            d.order.clone_from(&id);
        }
        let text = format!("Order {id} on quotation {}", d.id);
        self.post_card(actor, &d.conversation, "order", &id, &text, tick);
        Ok(order)
    }
    /// A store drafts an order for the buyer of a conversation and posts it there.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draft_in_chat(
        &mut self,
        actor: &str,
        conversation: &str,
        product: &str,
        title: &str,
        qty: u64,
        price_cents: u64,
        terms: Terms,
        tick: u64,
    ) -> std::result::Result<(Order, ChatMessage), String> {
        let buyer = self
            .conversations
            .get(conversation)
            .filter(|c| self.runs(actor, &c.supplier))
            .ok_or("unknown conversation")?
            .buyer
            .clone();
        let order = self.draft_order(
            actor,
            &buyer,
            product,
            title,
            qty,
            price_cents,
            terms,
            "",
            tick,
        )?;
        let text = format!("Draft order {}: please confirm it", order.id);
        let m = self
            .post_card(actor, conversation, "order", &order.id, &text, tick)
            .ok_or("unknown conversation")?;
        Ok((order, m))
    }

    // ---- group chats, feedback, rating, settings ------------------------------------
    /// Someone the site knows: a person with an account, or a member of a store.
    fn known(&self, person: &str) -> bool {
        self.accounts.contains_key(person) || self.suppliers.values().any(|s| s.runs(person))
    }
    /// Either end adds a person to a conversation, on the adder's own side.
    pub(crate) fn add_member(
        &mut self,
        actor: &str,
        conversation: &str,
        person: &str,
    ) -> std::result::Result<Conversation, String> {
        let person = person.trim();
        let c = self
            .conversations
            .get(conversation)
            .ok_or("unknown conversation")?;
        let side = self.side_in(actor, c).ok_or("unknown conversation")?;
        if person.is_empty() {
            return Err("name the person to add".into());
        }
        if !self.known(person) {
            return Err(format!("{person} has no account on the site"));
        }
        if self.side_in(person, c).is_some() {
            return Err(format!(
                "{} is already in this conversation",
                self.person(person)
            ));
        }
        if c.members.len() >= GROUP_LIMIT {
            return Err(format!("a group chat holds {GROUP_LIMIT} added people"));
        }
        let c = self
            .conversations
            .get_mut(conversation)
            .ok_or("unknown conversation")?;
        c.members.insert(person.to_owned(), side.to_owned());
        Ok(c.clone())
    }
    /// A person added to a group leaves it, or the end that added them takes them out.
    /// The first buyer and the store's own people stay.
    pub(crate) fn remove_member(
        &mut self,
        actor: &str,
        conversation: &str,
        person: &str,
    ) -> std::result::Result<Conversation, String> {
        let person = match person.trim() {
            "" => actor,
            p => p,
        };
        let c = self
            .conversations
            .get(conversation)
            .ok_or("unknown conversation")?;
        let side = self.side_in(actor, c).ok_or("unknown conversation")?;
        let first = |who: &str| c.buyer == who || self.runs(who, &c.supplier);
        if first(person) {
            return Err("the first buyer and the store stay in their conversation".into());
        }
        let Some(theirs) = c.members.get(person) else {
            return Err("that person is not in this conversation".into());
        };
        if person != actor && !(first(actor) && theirs == side) {
            return Err("only the end that added a person takes them out".into());
        }
        let c = self
            .conversations
            .get_mut(conversation)
            .ok_or("unknown conversation")?;
        c.members.remove(person);
        if c.members.is_empty() {
            c.title.clear();
        }
        Ok(c.clone())
    }
    /// Names a group chat; an empty name takes the name away.
    pub(crate) fn retitle(
        &mut self,
        actor: &str,
        conversation: &str,
        title: &str,
    ) -> std::result::Result<Conversation, String> {
        let c = self
            .conversations
            .get(conversation)
            .filter(|c| self.side_in(actor, c).is_some())
            .ok_or("unknown conversation")?;
        if c.members.is_empty() {
            return Err("only a group chat has a name: add a person first".into());
        }
        let title = title.trim();
        if title.chars().count() > 60 {
            return Err("a group's name has at most 60 characters".into());
        }
        let c = self
            .conversations
            .get_mut(conversation)
            .ok_or("unknown conversation")?;
        title.clone_into(&mut c.title);
        Ok(c.clone())
    }
    /// What a reader thought of someone else's message: `helpful`, `unhelpful`, or `none`
    /// to take the mark back. One mark per reader.
    pub(crate) fn mark_message(
        &mut self,
        actor: &str,
        conversation: &str,
        message: &str,
        mark: &str,
    ) -> std::result::Result<ChatMessage, String> {
        let c = self
            .conversations
            .get(conversation)
            .filter(|c| self.side_in(actor, c).is_some())
            .ok_or("unknown conversation")?;
        let m = c.messages.get(message).ok_or("unknown message")?;
        if m.from == actor {
            return Err("this is your own message".into());
        }
        if m.recalled {
            return Err("this message was recalled".into());
        }
        if !matches!(mark, "helpful" | "unhelpful" | "none" | "") {
            return Err("a mark is helpful, unhelpful or none".into());
        }
        let m = self
            .conversations
            .get_mut(conversation)
            .and_then(|c| c.messages.get_mut(message))
            .ok_or("unknown message")?;
        if matches!(mark, "helpful" | "unhelpful") {
            m.feedback.insert(actor.to_owned(), mark.to_owned());
        } else {
            m.feedback.remove(actor);
        }
        Ok(m.clone())
    }
    /// The buyer says how the store served them in this conversation, 1 to 5, once
    /// someone of the store has answered. A second rating replaces the first.
    pub(crate) fn rate_service(
        &mut self,
        actor: &str,
        conversation: &str,
        stars: u64,
        tick: u64,
    ) -> std::result::Result<Conversation, String> {
        let c = self
            .conversations
            .get_mut(conversation)
            .filter(|c| c.buyer == actor)
            .ok_or("unknown conversation")?;
        if !(1..=5).contains(&stars) {
            return Err("a rating is 1 to 5".into());
        }
        if !answered(c) {
            return Err("the supplier has not answered yet".into());
        }
        c.rating = stars;
        c.rated = tick.max(1);
        Ok(c.clone())
    }
    /// A store sets what its messenger says by itself. An empty line turns one off.
    pub(crate) fn set_messenger(
        &mut self,
        actor: &str,
        welcome: &str,
        auto_reply: &str,
    ) -> std::result::Result<Messenger, String> {
        let store = self
            .store_of(actor)
            .ok_or("this account runs no store")?
            .id
            .clone();
        for line in [welcome, auto_reply] {
            if line.trim().chars().count() > 500 {
                return Err("a line has at most 500 characters".into());
            }
        }
        let s = self.suppliers.get_mut(&store).ok_or("unknown store")?;
        s.messenger = Messenger {
            welcome: welcome.trim().to_owned(),
            auto_reply: auto_reply.trim().to_owned(),
        };
        Ok(s.messenger.clone())
    }
}

/// A conversation as the API serves it: everything but the bytes of its files, which
/// `/message/file/<conversation>/<message>` serves.
fn lean(c: &Conversation) -> Conversation {
    let mut c = c.clone();
    for m in c.messages.values_mut() {
        if let Some(a) = &mut m.attachment {
            a.size = a.length();
            a.data.clear();
        }
    }
    c
}
/// Every conversation the actor is in, newest message first.
pub(crate) fn conversations_json(s: &ShopState, actor: &str) -> Vec<Conversation> {
    s.conversations_of(actor).into_iter().map(lean).collect()
}

// ---- a document, as a page and as text -------------------------------------------------
/// One printed fact: the element's id, its label and its value.
type Fact = (&'static str, String, String);
/// Everything a document says, in the order it says it.
struct Sheet {
    heading: String,
    head: Vec<Fact>,
    parties: Vec<Fact>,
    /// What a line is, its quantity at its price, its amount, and its listing if any.
    lines: Vec<(String, String, String, String)>,
    sums: Vec<Fact>,
    terms: Vec<Fact>,
    bank: Vec<Fact>,
}
fn sheet(s: &ShopState, d: &Doc, tick: u64) -> Sheet {
    let fact = |id: &'static str, label: &str, value: String| (id, label.to_owned(), value);
    let mut head = vec![fact("doc-date", "Date", date(d.tick))];
    if d.valid_until > 0 {
        head.push(fact("doc-valid", "Valid until", date(d.valid_until - 1)));
        if d.kind == QUOTATION && d.lapsed(tick) {
            head.push(fact(
                "doc-lapsed",
                "Status",
                "Lapsed: ask the supplier for a new quotation".into(),
            ));
        }
    }
    if !d.order.is_empty() {
        head.push(fact("doc-order-ref", "Order", d.order.clone()));
    }
    let store = s.suppliers.get(&d.supplier);
    let mut parties = vec![fact(
        "doc-supplier",
        "Supplier",
        match store {
            Some(x) if !x.location.is_empty() => format!("{} ({})", x.name, x.location),
            Some(x) => x.name.clone(),
            None => d.supplier.clone(),
        },
    )];
    if !d.by.is_empty() {
        parties.push(fact("doc-contact", "Issued by", s.person(&d.by)));
    }
    let account = s.accounts.get(&d.buyer);
    let company = account.map(|a| a.company.as_str()).unwrap_or_default();
    let country = account.map(|a| a.country.as_str()).unwrap_or_default();
    parties.push(fact(
        "doc-buyer",
        "Buyer",
        format!(
            "{}{}{}",
            s.person(&d.buyer),
            if company.is_empty() {
                String::new()
            } else {
                format!(", {company}")
            },
            if country.is_empty() {
                String::new()
            } else {
                format!(" ({country})")
            }
        ),
    ));
    let lines = d
        .lines
        .iter()
        .map(|l| {
            let unit = if l.unit.is_empty() { "piece" } else { &l.unit };
            (
                if l.sku.is_empty() {
                    l.title.clone()
                } else {
                    format!("{} ({})", l.title, l.sku)
                },
                format!(
                    "{} {}{} × {}",
                    thousands(l.qty),
                    unit,
                    if l.qty == 1 { "" } else { "s" },
                    money(l.price_cents)
                ),
                money(l.qty * l.price_cents),
                l.product.clone(),
            )
        })
        .collect();
    let mut sums = vec![fact("doc-subtotal", "Subtotal", money(d.subtotal_cents()))];
    if d.shipping_cents > 0 {
        sums.push(fact("doc-shipping", "Shipping", money(d.shipping_cents)));
    }
    if d.discount_cents > 0 {
        sums.push(fact(
            "doc-discount",
            "Coupon",
            format!("-{}", money(d.discount_cents)),
        ));
    }
    sums.push(fact("total", "Total", money(d.total_cents())));
    let mut terms = Vec::new();
    if let Some((term, means, ..)) = INCOTERMS.iter().find(|(t, ..)| *t == d.incoterm) {
        terms.push(fact("doc-term", "Trade term", format!("{term}: {means}")));
    }
    if d.lead_days > 0 {
        terms.push(fact(
            "doc-lead",
            "Lead time",
            format!(
                "{} day{} from the first payment",
                d.lead_days,
                if d.lead_days == 1 { "" } else { "s" }
            ),
        ));
    }
    if d.balance_cents() > 0 {
        terms.push(fact(
            "doc-initial",
            "Initial payment",
            format!("{}% ({})", d.deposit_percent, money(d.initial_cents())),
        ));
        terms.push(fact("doc-balance", "Balance", money(d.balance_cents())));
    } else {
        terms.push(fact(
            "doc-initial",
            "Payment",
            format!("{} in one payment", money(d.total_cents())),
        ));
    }
    if !d.notes.is_empty() {
        terms.push(fact("doc-notes", "Notes", d.notes.clone()));
    }
    let mut bank = Vec::new();
    let b = &s.rails.bank;
    if d.kind == INVOICE && !b.number.is_empty() {
        bank.push(fact("wire-beneficiary", "Beneficiary", b.holder.clone()));
        bank.push(fact("wire-bank", "Bank", b.bank.clone()));
        bank.push(fact("wire-routing", "Routing number", b.routing.clone()));
        bank.push(fact("wire-account", "Account number", b.number.clone()));
        bank.push(fact(
            "wire-memo",
            "Reference",
            format!(
                "Start the payment on order {} and use the reference it gives",
                d.order
            ),
        ));
    }
    Sheet {
        heading: format!("{} {}", d.kind_words(), d.id),
        head,
        parties,
        lines,
        sums,
        terms,
        bank,
    }
}
/// The document as plain text: what the page prints, line by line.
fn doc_text(s: &ShopState, d: &Doc, tick: u64) -> String {
    let sh = sheet(s, d, tick);
    let mut out = format!("{}\n", sh.heading.to_uppercase());
    let facts = |out: &mut String, facts: &[Fact]| {
        for (_, label, value) in facts {
            out.push_str(&format!("{label}: {value}\n"));
        }
    };
    facts(&mut out, &sh.head);
    out.push('\n');
    facts(&mut out, &sh.parties);
    out.push_str("\nItems\n");
    for (n, (what, qty, amount, _)) in sh.lines.iter().enumerate() {
        out.push_str(&format!("{}. {what}: {qty} = {amount}\n", n + 1));
    }
    out.push('\n');
    facts(&mut out, &sh.sums);
    out.push_str("\nTerms\n");
    facts(&mut out, &sh.terms);
    if !sh.bank.is_empty() {
        out.push_str("\nPay by wire transfer (T/T)\n");
        facts(&mut out, &sh.bank);
    }
    out
}
fn download(content_type: &str, name: &str, body: Vec<u8>) -> HttpResponse {
    HttpResponse {
        status: 200,
        headers: BTreeMap::from([
            ("content-type".into(), content_type.into()),
            (
                "content-disposition".into(),
                format!("attachment; filename=\"{name}\""),
            ),
        ]),
        body,
    }
}

// ---- the pages -------------------------------------------------------------------------
/// A field with its label above it.
fn field(id: &str, name: &str, text: &str, value: &str) -> Html {
    div("fld")
        .child(label(id, text))
        .child(text_input(id, name, value))
}
/// A choice among a few values, with its label above it.
fn choice(id: &str, name: &str, text: &str, options: &[(String, String)], on: &str) -> Html {
    div("fld")
        .child(label(id, text))
        .child(
            el("select")
                .id(id)
                .attr("name", name)
                .each(options.iter(), |(value, words)| {
                    el("option")
                        .attr("value", value.as_str())
                        .when(value == on, |o| o.flag("selected"))
                        .text(words.as_str())
                }),
        )
}
fn incoterm_options() -> Vec<(String, String)> {
    std::iter::once((String::new(), "No trade term".to_owned()))
        .chain(
            INCOTERMS
                .iter()
                .map(|(t, ..)| ((*t).to_owned(), (*t).to_owned())),
        )
        .collect()
}

impl WView<'_> {
    /// The people of a conversation by name: the buyer, the store, and whoever was added.
    pub(crate) fn chat_people(&self, c: &Conversation) -> Vec<String> {
        let mut names = vec![self.s.person(&c.buyer), self.supplier_name(&c.supplier)];
        names.extend(c.members.keys().map(|m| self.s.person(m)));
        names
    }
    /// What each message of a conversation is called by a control that acts on it:
    /// "Lin Wei's message of Sep 19, 2026, 10:00", told apart when two share that.
    pub(crate) fn chat_names(&self, c: &Conversation) -> BTreeMap<String, String> {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        let mut lines: Vec<&ChatMessage> = c.messages.values().collect();
        lines.sort_by(|a, b| a.tick.cmp(&b.tick).then_with(|| a.id.cmp(&b.id)));
        lines
            .into_iter()
            .map(|m| {
                let name = format!("{}'s message of {}", self.author(c, m), stamp(m.tick));
                let n = seen.entry(name.clone()).or_default();
                *n += 1;
                let name = if *n > 1 {
                    format!("{name} ({n})")
                } else {
                    name
                };
                (m.id.clone(), name)
            })
            .collect()
    }
    /// A message's card: the thing's own facts as they are now, and a link to its page
    /// for someone who may open it.
    fn chat_card(&self, id: &str, card: &crate::Card) -> Html {
        let s = self.s;
        let mut links: Vec<Html> = Vec::new();
        let open = |url: &str, text: String| self.lnk(&format!("{id}-card-link"), url, text);
        let (kind, facts) = match card.kind.as_str() {
            "product" => match s.listing_for(self.actor, &card.id) {
                Some(p) => {
                    links.push(open(
                        &Self::product_url(&p.id),
                        format!("View listing: {}", p.title),
                    ));
                    (
                        "Product",
                        format!("{} · {} · {}", p.title, range(p), min_order(p)),
                    )
                }
                None => ("Product", "This listing is no longer on sale.".to_owned()),
            },
            "order" => match s.orders.get(&card.id) {
                Some(o) => {
                    if s.order_for(self.actor, &o.id).is_some() {
                        let url = format!("/order/{}", o.id);
                        links.push(open(&url, format!("Open order {}", o.id)));
                        if o.buyer == self.actor && o.status == TO_CONFIRM {
                            links.push(
                                self.lnk(
                                    &format!("{id}-confirm"),
                                    &url,
                                    format!("Confirm the order {}", o.id),
                                )
                                .class("strong"),
                            );
                        }
                    }
                    (
                        "Order",
                        format!("Order {} · {} · {}", o.id, o.status, money(o.grand_cents())),
                    )
                }
                None => ("Order", "This order is no longer on the site.".to_owned()),
            },
            QUOTATION | INVOICE => match s.documents.get(&card.id) {
                Some(d) => {
                    if s.doc_for(self.actor, &d.id).is_some() {
                        links.push(open(
                            &format!("/doc/{}", d.id),
                            format!("Open {} {}", d.kind_words().to_lowercase(), d.id),
                        ));
                    }
                    let mut facts = format!(
                        "{} {} · Total {}",
                        d.kind_words(),
                        d.id,
                        money(d.total_cents())
                    );
                    if !d.order.is_empty() {
                        facts.push_str(&format!(" · Order {}", d.order));
                    }
                    if d.valid_until > 0 {
                        facts.push_str(&format!(" · Valid until {}", date(d.valid_until - 1)));
                    }
                    (d.kind_words(), facts)
                }
                None => (
                    "Document",
                    "This document is no longer on the site.".to_owned(),
                ),
            },
            "rfq" => match s.inquiries.get(&card.id) {
                Some(i) => {
                    if s.inquiry_for(self.actor, &i.id).is_some() {
                        links.push(open(
                            &format!("/rfq/{}", i.id),
                            format!("Open request {}", i.id),
                        ));
                    }
                    (
                        "Request for quotation",
                        format!(
                            "{} · {} · Quantity {} ({}) · {}",
                            i.id,
                            i.title,
                            thousands(i.qty),
                            if i.unit.is_empty() { "piece" } else { &i.unit },
                            i.status
                        ),
                    )
                }
                None => (
                    "Request for quotation",
                    "This request is no longer on the site.".to_owned(),
                ),
            },
            _ => ("Card", "This card cannot be shown.".to_owned()),
        };
        div("cardbox")
            .child(span("kind").id(format!("{id}-card-kind")).text(kind))
            .text(" ")
            .child(span("facts").id(format!("{id}-card")).text(facts))
            .each(links, |l| l)
    }
    /// One line of a thread.
    pub(crate) fn chat_line(
        &self,
        c: &Conversation,
        m: &ChatMessage,
        side: &str,
        translate: &str,
        names: &BTreeMap<String, String>,
    ) -> Html {
        let id = format!("msg-{}", m.id);
        let mine = m.side == side;
        let name = names.get(&m.id).cloned().unwrap_or_default();
        let line = div("line")
            .id(id.as_str())
            .class(if mine { "mine" } else { "theirs" })
            .child(span("from").id(format!("{id}-from")).text(format!(
                "{} · {}",
                self.author(c, m),
                stamp(m.tick)
            )))
            .when(m.auto, |n| {
                n.text(" ").child(
                    span("auto")
                        .id(format!("{id}-auto"))
                        .text("Automatic message"),
                )
            });
        if m.recalled {
            return line.child(span("text gone").id(format!("{id}-text")).text(
                if mine && m.from == self.actor {
                    "You've recalled a message."
                } else {
                    "This message was recalled."
                },
            ));
        }
        let quoted = c.messages.get(&m.reply_to).map(|q| {
            let first = if q.recalled {
                "This message was recalled.".to_owned()
            } else {
                let words = preview_of(q);
                words
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(80)
                    .collect()
            };
            span("quote")
                .id(format!("{id}-quote"))
                .text(format!("{}: {first}", self.author(c, q)))
        });
        let translate_url = href(MESSENGER, &[("c", c.id.as_str()), ("t", m.id.as_str())]);
        let reply_url = href(MESSENGER, &[("c", c.id.as_str()), ("reply", m.id.as_str())]);
        let count = |mark: &str| m.feedback.values().filter(|v| *v == mark).count();
        let my_mark = m.feedback.get(self.actor).map_or("", String::as_str);
        let mark_form = |mark: &str, words: &str| {
            let on = my_mark == mark;
            form(
                &format!("{mark}-{}", m.id),
                "/api/messages/feedback",
                "post",
            )
            .child(hidden("conversation", &c.id))
            .child(hidden("message", &m.id))
            .child(hidden("mark", if on { "none" } else { mark }))
            .child(
                button(
                    &format!("{mark}-{}-go", m.id),
                    if on {
                        format!("Take back \"{words}\": {name}")
                    } else {
                        format!("{words}: {name}")
                    },
                )
                .class("textlink"),
            )
        };
        line.maybe(quoted)
            .when(!m.text.is_empty(), |n| {
                n.child(span("text").id(format!("{id}-text")).text(m.text.as_str()))
            })
            .maybe(m.attachment.as_ref().map(|a| {
                self.lnk(
                    &format!("{id}-file"),
                    &format!("/message/file/{}/{}", c.id, m.id),
                    format!("{} ({})", a.name, size_words(a.length())),
                )
                .class("file")
                .attr("download", a.name.as_str())
            }))
            .maybe(m.card.as_ref().map(|card| self.chat_card(&id, card)))
            .when(translate == m.id && !m.translation.is_empty(), |n| {
                n.child(
                    span("tr")
                        .id(format!("{id}-tr"))
                        .text(m.translation.as_str()),
                )
            })
            .child(
                div("line-acts")
                    .when(mine, |n| {
                        n.child(span("state").id(format!("{id}-state")).text(if m.read {
                            "Read"
                        } else {
                            "Unread"
                        }))
                    })
                    .when(!m.feedback.is_empty(), |n| {
                        n.child(span("marks").id(format!("{id}-marks")).text(format!(
                            "Helpful {} · Not helpful {}",
                            count("helpful"),
                            count("unhelpful")
                        )))
                    })
                    .when(!m.translation.is_empty(), |n| {
                        n.child(
                            self.lnk(
                                &format!("{id}-translate"),
                                &translate_url,
                                // The newest line that can be translated carries the real
                                // site's own word; an older one says which line it is.
                                if c.messages
                                    .values()
                                    .filter(|x| !x.translation.is_empty())
                                    .map(|x| &x.id)
                                    .max()
                                    == Some(&m.id)
                                {
                                    "Translate".to_owned()
                                } else {
                                    format!("Translate {name}")
                                },
                            ),
                        )
                    })
                    .when(
                        !mine && m.translation.is_empty() && !m.text.is_empty(),
                        |n| n.child(self.translate_ask(&c.id, m, &id, &name)),
                    )
                    .child(self.lnk(
                        &format!("{id}-reply"),
                        &reply_url,
                        format!("Reply to {name}"),
                    ))
                    .when(m.from != self.actor, |n| {
                        n.child(mark_form("helpful", "Helpful"))
                            .child(mark_form("unhelpful", "Not helpful"))
                    })
                    .when(m.from == self.actor && !m.read, |n| {
                        n.child(
                            form(&format!("recall-{}", m.id), "/api/messages/recall", "post")
                                .child(hidden("conversation", &c.id))
                                .child(hidden("message", &m.id))
                                .child(
                                    button(
                                        &format!("recall-{}-go", m.id),
                                        // Likewise the newest message that can be
                                        // taken back.
                                        if c.messages
                                            .values()
                                            .filter(|x| {
                                                x.from == self.actor && !x.read && !x.recalled
                                            })
                                            .map(|x| &x.id)
                                            .max()
                                            == Some(&m.id)
                                        {
                                            "Recall".to_owned()
                                        } else {
                                            format!("Recall {name}")
                                        },
                                    )
                                    .class("textlink"),
                                ),
                        )
                    }),
            )
    }
    /// Under a thread: the message box (answering a message when the page says which),
    /// the file box, the buttons that open a panel, and the panel that is open.
    pub(crate) fn chat_compose(&self, c: &Conversation, side: &str) -> Vec<Html> {
        let s = self.s;
        let (reply, show) = (self.q("reply"), self.q("show"));
        let runs = s.runs(self.actor, &c.supplier);
        let here = href(MESSENGER, &[("c", c.id.as_str())]);
        let answering = c.messages.get(reply).filter(|m| !m.recalled);
        let mut out = Vec::new();
        if let Some(m) = answering {
            out.push(
                el("p")
                    .id("replying")
                    .class("fine replying")
                    .text(format!(
                        "Replying to {}: {} ",
                        self.author(c, m),
                        preview_of(m).chars().take(80).collect::<String>()
                    ))
                    .child(self.lnk("reply-cancel", &here, "Cancel the reply")),
            );
        }
        out.push(
            form("compose", "/api/messages", "post")
                .class("compose")
                .child(hidden("conversation", &c.id))
                .maybe(answering.map(|m| hidden("reply_to", &m.id)))
                .child(
                    text_input("compose-text", "text", "")
                        .attr("aria-label", "Please enter your message here")
                        .attr("placeholder", "Please enter your message here"),
                )
                .child(button("compose-go", "Send").class("primary")),
        );
        out.push(
            form("attach", "/api/messages", "post")
                .class("compose attach")
                .attr("enctype", "multipart/form-data")
                .child(hidden("conversation", &c.id))
                .child(
                    el("input")
                        .id("attach-file")
                        .attr("type", "file")
                        .attr("name", "file")
                        .attr(
                            "aria-label",
                            format!(
                                "File to send, at most {}",
                                size_words(ATTACHMENT_LIMIT as u64)
                            ),
                        ),
                )
                .child(
                    text_input("attach-text", "text", "")
                        .attr("aria-label", "A line to send with the file")
                        .attr("placeholder", "A line to send with the file"),
                )
                .child(button("attach-go", "Send file").class("ghost")),
        );
        let panel = |id: &str, name: &str, text: &str| {
            self.go(id, MESSENGER, &[("c", c.id.as_str()), ("show", name)], text)
        };
        out.push(
            div("chat-tools")
                .child(panel("chat-product", "product", "Send a product"))
                .child(panel("chat-order", "order", "Send an order"))
                .when(runs, |n| {
                    n.child(panel("chat-quote", "quote", "Write a quotation"))
                        .child(panel("chat-invoice", "invoice", "Send a proforma invoice"))
                        .child(panel("chat-draft", "draft", "Draft order"))
                })
                .child(panel("chat-group", "group", "People in this chat"))
                .when(c.buyer == self.actor && answered(c), |n| {
                    n.child(panel("chat-rate", "rate", "Rate the service"))
                }),
        );
        let none = |text: &str| el("p").id("panel-empty").class("empty").text(text);
        let between: Vec<&Order> = s
            .trade_orders(self.actor, runs)
            .into_iter()
            .filter(|o| o.buyer == c.buyer && o.supplier == c.supplier)
            .take(12)
            .collect();
        let listings: Vec<&crate::Product> = if runs {
            self.listings_of(&c.supplier)
        } else {
            let mut ids: Vec<&String> = Vec::new();
            for id in s
                .viewed
                .get(self.actor)
                .into_iter()
                .flatten()
                .chain(s.favorites.get(self.actor).into_iter().flatten())
            {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            ids.into_iter()
                .filter_map(|id| s.listing_for(self.actor, id))
                .collect()
        };
        let section = |title: &str| {
            el("section")
                .id("panel")
                .class("panel")
                .child(el("h3").text(title))
        };
        let send_card = |id: String, kind: &str, thing: &str, text: String| {
            form(&id, "/api/messages", "post")
                .class("go")
                .child(hidden("conversation", &c.id))
                .child(hidden("card_kind", kind))
                .child(hidden("card_id", thing))
                .child(button(&format!("{id}-go"), text).class("ghost"))
        };
        match show {
            "product" => out.push(
                section(if runs {
                    "Send one of your listings"
                } else {
                    "Send a product from your history or your saved list"
                })
                .each(listings.iter().take(12), |p| {
                    send_card(
                        format!("send-product-{}", p.id),
                        "product",
                        &p.id,
                        format!("Send {}", p.title),
                    )
                })
                .when(listings.is_empty(), |n| {
                    n.child(none(if runs {
                        "Your store has no listing on sale."
                    } else {
                        "Open or save a listing first; it is offered here afterwards."
                    }))
                }),
            ),
            "order" => out.push(
                section("Send an order between you and this party")
                    .each(between.iter(), |o| {
                        send_card(
                            format!("send-order-{}", o.id),
                            "order",
                            &o.id,
                            format!("Send order {} ({})", o.id, o.status),
                        )
                    })
                    .when(between.is_empty(), |n| {
                        n.child(none("There is no order between you yet."))
                    }),
            ),
            "invoice" if runs => {
                let open: Vec<&&Order> = between.iter().filter(|o| o.status != CLOSED).collect();
                out.push(
                    section("Make a proforma invoice from an order")
                        .each(open.iter(), |o| {
                            self.act(
                                &format!("invoice-order-{}", o.id),
                                "/api/documents/invoice",
                                &[("order", o.id.as_str())],
                                &format!("Invoice order {} ({})", o.id, money(o.grand_cents())),
                            )
                        })
                        .when(open.is_empty(), |n| {
                            n.child(none("There is no open order with this buyer yet."))
                        }),
                );
            }
            "quote" if runs => {
                let mut options = vec![(String::new(), "No listing: describe it".to_owned())];
                options.extend(
                    listings
                        .iter()
                        .take(50)
                        .map(|p| (p.id.clone(), p.title.clone())),
                );
                out.push(
                    section("Write a quotation").child(
                        form("qdoc", "/api/documents/quotation", "post")
                            .class("stack docform")
                            .child(hidden("conversation", &c.id))
                            .each(1..=FORM_LINES, |n| {
                                el("fieldset")
                                    .class("qline")
                                    .child(el("legend").text(format!("Line {n}")))
                                    .child(choice(
                                        &format!("q-product-{n}"),
                                        &format!("product{n}"),
                                        &format!("Listing of line {n}"),
                                        &options,
                                        "",
                                    ))
                                    .child(field(
                                        &format!("q-title-{n}"),
                                        &format!("title{n}"),
                                        &format!("Title of line {n}"),
                                        "",
                                    ))
                                    .child(field(
                                        &format!("q-sku-{n}"),
                                        &format!("sku{n}"),
                                        &format!("Variant of line {n}"),
                                        "",
                                    ))
                                    .child(field(
                                        &format!("q-qty-{n}"),
                                        &format!("qty{n}"),
                                        &format!("Quantity of line {n}"),
                                        "",
                                    ))
                                    .child(field(
                                        &format!("q-unit-{n}"),
                                        &format!("unit{n}"),
                                        &format!("Unit of line {n}"),
                                        "",
                                    ))
                                    .child(field(
                                        &format!("q-price-{n}"),
                                        &format!("price{n}"),
                                        &format!("Unit price of line {n} (USD)"),
                                        "",
                                    ))
                            })
                            .child(field("q-shipping", "shipping", "Shipping (USD)", ""))
                            .child(choice(
                                "q-incoterm",
                                "incoterm",
                                "Trade term",
                                &incoterm_options(),
                                "",
                            ))
                            .child(field("q-lead", "lead_days", "Lead time (days)", ""))
                            .child(field(
                                "q-deposit",
                                "deposit_percent",
                                "Initial payment (% of the total)",
                                "",
                            ))
                            .child(field(
                                "q-valid",
                                "valid_until",
                                "Valid until (YYYY-MM-DD)",
                                "",
                            ))
                            .child(field("q-notes", "notes", "Notes", ""))
                            .child(button("qdoc-go", "Send the quotation").class("primary")),
                    ),
                );
            }
            "draft" if runs => {
                let mut options = vec![(String::new(), "No listing: describe it".to_owned())];
                options.extend(
                    listings
                        .iter()
                        .take(50)
                        .map(|p| (p.id.clone(), p.title.clone())),
                );
                out.push(
                    section(&format!("Draft an order for {}", s.person(&c.buyer))).child(
                        form(
                            "cdraft",
                            format!("/api/conversations/{}/draft-order", c.id),
                            "post",
                        )
                        .class("stack docform")
                        .child(choice("cd-product", "product", "Listing", &options, ""))
                        .child(field("cd-title", "title", "Or describe the goods", ""))
                        .child(field("cd-qty", "qty", "Quantity", ""))
                        .child(field("cd-price", "price", "Unit price (USD)", ""))
                        .child(choice(
                            "cd-incoterm",
                            "incoterm",
                            "Trade term of the order",
                            &incoterm_options(),
                            "",
                        ))
                        .child(field(
                            "cd-shipping",
                            "shipping",
                            "Shipping charge (USD)",
                            "",
                        ))
                        .child(field(
                            "cd-deposit",
                            "deposit_percent",
                            "Initial payment (% of the order)",
                            "",
                        ))
                        .child(field("cd-days", "ship_days", "Ships within (days)", ""))
                        .child(button("cdraft-go", "Draft the order").class("primary")),
                    ),
                );
            }
            "group" => {
                let first = c.buyer == self.actor || runs;
                let mut people = vec![
                    format!("{} (buyer)", s.person(&c.buyer)),
                    format!("{} (supplier)", self.supplier_name(&c.supplier)),
                ];
                people.extend(
                    c.members
                        .iter()
                        .map(|(who, end)| format!("{} (added on the {end}'s side)", s.person(who))),
                );
                out.push(
                    section("People in this chat")
                        .each(people.iter().enumerate(), |(n, who)| {
                            el("p").id(format!("member-{n}")).text(who.as_str())
                        })
                        .each(
                            c.members.iter().filter(|(who, end)| {
                                first && *end == side && who.as_str() != self.actor
                            }),
                            |(who, _)| {
                                self.act(
                                    &format!("remove-{who}"),
                                    &format!("/api/conversations/{}/leave", c.id),
                                    &[("person", who.as_str())],
                                    &format!("Remove {} from the chat", s.person(who)),
                                )
                            },
                        )
                        .when(c.members.contains_key(self.actor) && !first, |n| {
                            n.child(self.act(
                                "group-leave",
                                &format!("/api/conversations/{}/leave", c.id),
                                &[],
                                "Leave this chat",
                            ))
                        })
                        .child(
                            form(
                                "group-add",
                                format!("/api/conversations/{}/members", c.id),
                                "post",
                            )
                            .class("compose")
                            .child(
                                text_input("group-add-person", "person", "")
                                    .attr("aria-label", "Account id of the person to add")
                                    .attr("placeholder", "Account id of the person to add"),
                            )
                            .child(button("group-add-go", "Add to the chat").class("ghost")),
                        )
                        .when(!c.members.is_empty(), |n| {
                            n.child(
                                form(
                                    "group-title",
                                    format!("/api/conversations/{}/title", c.id),
                                    "post",
                                )
                                .class("compose")
                                .child(
                                    text_input("group-title-text", "title", &c.title)
                                        .attr("aria-label", "Name of the group")
                                        .attr("placeholder", "Name of the group"),
                                )
                                .child(button("group-title-go", "Name the group").class("ghost")),
                            )
                        }),
                );
            }
            "rate" if c.buyer == self.actor && answered(c) => out.push(
                section("Rate the service in this conversation")
                    .child(el("p").id("rating").class("fine").text(if c.rating > 0 {
                        format!(
                            "You rated the service {} of 5 on {}.",
                            c.rating,
                            date(c.rated)
                        )
                    } else {
                        "You have not rated the service yet.".to_owned()
                    }))
                    .each(1..=5u64, |n| {
                        self.act(
                            &format!("rate-{n}"),
                            &format!("/api/conversations/{}/rate", c.id),
                            &[("stars", &n.to_string())],
                            &format!("Rate the service {n} of 5"),
                        )
                    }),
            ),
            _ => {}
        }
        out
    }
    /// A quotation or a proforma invoice as a page that prints as the document.
    fn doc_page(&self, id: &str) -> Result<HttpResponse> {
        let s = self.s;
        let Some(d) = s.doc_for(self.actor, id) else {
            return web::error(404, "unknown document");
        };
        let sh = sheet(s, d, self.tick);
        let facts = |class: &str, facts: &[Fact]| {
            div(class).each(facts.iter(), |(id, label, value)| {
                el("p").id(*id).text(format!("{label}: {value}"))
            })
        };
        let buyer = d.buyer == self.actor;
        let mut body = vec![
            el("h1").id("lead").class("lead").text(sh.heading.as_str()),
            facts("docfacts", &sh.head),
            facts("docfacts", &sh.parties),
            div("receipt")
                .each(
                    sh.lines.iter().enumerate(),
                    |(n, (what, qty, amount, listing))| {
                        div("item")
                            .id(format!("dl-{n}"))
                            .child(match s.listing_for(self.actor, listing) {
                                Some(p) => self
                                    .lnk(
                                        &format!("dl-{n}-n"),
                                        &Self::product_url(&p.id),
                                        what.as_str(),
                                    )
                                    .class("name"),
                                None => span("what").id(format!("dl-{n}-n")).text(what.as_str()),
                            })
                            .text(" ")
                            .child(span("qty").id(format!("dl-{n}-q")).text(qty.as_str()))
                            .text(" ")
                            .child(span("price").id(format!("dl-{n}-p")).text(amount.as_str()))
                    },
                )
                .each(sh.sums.iter(), |(id, label, value)| {
                    el("p")
                        .id(*id)
                        .class(if *id == "total" { "total" } else { "sum" })
                        .text(format!("{label}: {value}"))
                }),
            el("h2").class("minor").text("Terms"),
            facts("docfacts", &sh.terms),
        ];
        if !sh.bank.is_empty() {
            body.push(el("h2").class("minor").text("Pay by wire transfer (T/T)"));
            body.push(facts("docfacts", &sh.bank).id("doc-bank"));
        }
        let mut acts = vec![self.lnk(
            "doc-download",
            &format!("/doc/{}.txt", d.id),
            format!("Download {} as text", d.id),
        )];
        if s.conversations.contains_key(&d.conversation) {
            acts.push(self.lnk(
                "doc-chat",
                &href(MESSENGER, &[("c", d.conversation.as_str())]),
                "Open the conversation",
            ));
        }
        if !d.order.is_empty() && s.order_for(self.actor, &d.order).is_some() {
            acts.push(self.lnk(
                "doc-order-link",
                &format!("/order/{}", d.order),
                format!("Open order {}", d.order),
            ));
        }
        body.push(div("docacts").each(acts, |a| a));
        if d.kind == QUOTATION && s.quotation_closed(d, self.tick).is_none() {
            if buyer {
                match s.quotation_short(d) {
                    Some((title, stock)) => body.push(el("p").id("doc-stock").class("fine").text(
                        format!(
                            "Only {stock} of {title} in stock now: ask the supplier for a new quotation."
                        ),
                    )),
                    None => body.push(self.act(
                        "doc-order",
                        &format!("/api/documents/{}/order", d.id),
                        &[],
                        "Order on this quotation",
                    )),
                }
            } else {
                body.push(self.act(
                    "doc-draft",
                    &format!("/api/documents/{}/draft", d.id),
                    &[],
                    "Draft an order from this quotation",
                ));
            }
        }
        self.desk(&sh.heading, "doc", vec![div("docsheet").children(body)])
    }
    /// What a store's messenger says by itself.
    fn messenger_settings(&self) -> Result<HttpResponse> {
        let Some(store) = self.store else {
            return self.desk(
                "Messenger settings",
                "mset",
                vec![
                    el("h1").id("lead").class("lead").text("Messenger settings"),
                    el("p")
                        .class("fine")
                        .text("A store sets a welcome message and an auto-reply here."),
                    self.lnk("mset-open", "/seller/start", "Open a store"),
                ],
            );
        };
        let m = &store.messenger;
        self.desk(
            "Messenger settings",
            "mset",
            vec![
                el("h1").id("lead").class("lead").text("Messenger settings"),
                el("p").id("mset-saved").class("fine").text(format!(
                    "Welcome message: {}. Auto-reply: {}.",
                    if m.welcome.is_empty() { "off" } else { "on" },
                    if m.auto_reply.is_empty() { "off" } else { "on" }
                )),
                form("mset", "/api/seller/messenger-settings", "post")
                    .class("stack")
                    .child(label("mset-welcome", "Welcome message"))
                    .child(text_input("mset-welcome", "welcome", &m.welcome))
                    .child(el("p").class("fine").text(
                        "Sent as your store's first line when a buyer opens a new conversation.",
                    ))
                    .child(label("mset-auto", "Auto-reply"))
                    .child(text_input("mset-auto", "auto_reply", &m.auto_reply))
                    .child(el("p").class("fine").text(
                        "Sent once to a buyer's first message while nobody of your store has \
                         answered. Leave a line empty to turn it off.",
                    ))
                    .child(button("mset-go", "Save messenger settings").class("primary")),
            ],
        )
    }
}

/// What a message is in one line: its words, or what it carries.
pub(crate) fn preview_of(m: &ChatMessage) -> String {
    if !m.text.is_empty() {
        return m.text.clone();
    }
    if let Some(a) = &m.attachment {
        return format!("File: {}", a.name);
    }
    match &m.card {
        Some(card) => format!(
            "{} {}",
            match card.kind.as_str() {
                "product" => "Product",
                "order" => "Order",
                QUOTATION => "Quotation",
                INVOICE => "Proforma invoice",
                "rfq" => "Request for quotation",
                _ => "Card",
            },
            card.id
        ),
        None => String::new(),
    }
}

/// A page of this module, or `None` for a path that is not its.
pub(crate) fn page(view: &WView, parts: &[&str]) -> Option<Result<HttpResponse>> {
    match parts {
        ["doc", id] => Some(view.doc_page(id)),
        ["seller", "messenger-settings"] => Some(view.messenger_settings()),
        _ => None,
    }
}
/// A `GET` that answers with data or a file (`/api/...`, a download).
pub(crate) fn get(
    s: &ShopState,
    c: &ServiceContext,
    parts: &[&str],
) -> Option<Result<HttpResponse>> {
    let actor = c.actor.as_str();
    Some(match parts {
        ["message", "file", conversation, message] => {
            let file = s
                .conversations
                .get(*conversation)
                .filter(|x| s.side_in(actor, x).is_some())
                .and_then(|x| x.messages.get(*message))
                .filter(|m| !m.recalled)
                .and_then(|m| m.attachment.as_ref());
            match file {
                Some(a) => Ok(download(
                    if a.mime.is_empty() {
                        "application/octet-stream"
                    } else {
                        &a.mime
                    },
                    &a.name.replace('"', ""),
                    a.bytes(),
                )),
                None => web::error(404, "unknown file"),
            }
        }
        ["doc", file] if file.ends_with(".txt") => {
            let id = file.trim_end_matches(".txt");
            match s.doc_for(actor, id) {
                Some(d) => Ok(download(
                    "text/plain; charset=utf-8",
                    &format!("{}.txt", d.id),
                    doc_text(s, d, c.tick).into_bytes(),
                )),
                None => web::error(404, "unknown document"),
            }
        }
        ["api", "documents"] => HttpResponse::json(200, &s.docs_of(actor)),
        ["api", "documents", id] => match s.doc_for(actor, id) {
            Some(d) => HttpResponse::json(200, d),
            None => web::error(404, "unknown document"),
        },
        ["api", "conversations", id] => {
            match s
                .conversations
                .get(*id)
                .filter(|x| s.side_in(actor, x).is_some())
            {
                Some(x) => HttpResponse::json(200, &lean(x)),
                None => web::error(404, "unknown conversation"),
            }
        }
        ["api", "seller", "messenger-settings"] => match s.store_of(actor) {
            Some(store) => HttpResponse::json(200, &store.messenger),
            None => web::error(400, "this account runs no store"),
        },
        _ => return None,
    })
}

/// The lines of a quotation: a JSON body's `lines`, or a form's numbered fields
/// (`title1`, `product1`, `sku1`, `qty1`, `unit1`, `price1`, ...). A row left empty is
/// passed over.
fn lines_of(b: &Value) -> std::result::Result<Vec<LineIn>, String> {
    let line = |v: &Value, n: &str| -> std::result::Result<Option<LineIn>, String> {
        let text = |k: &str| web::text(v, &format!("{k}{n}"));
        let price = text("price");
        let price_cents = match price.trim() {
            "" => web::number(v, &format!("price_cents{n}")).unwrap_or(0),
            p => cents(p)?,
        };
        let qty_field = format!("qty{n}");
        let qty = web::number(v, &qty_field).unwrap_or(0);
        let empty = text("title").trim().is_empty()
            && text("product").trim().is_empty()
            && price_cents == 0
            && v.get(&qty_field)
                .is_none_or(|q| q.as_str().is_some_and(|q| q.trim().is_empty()));
        if empty {
            return Ok(None);
        }
        Ok(Some(LineIn {
            title: text("title"),
            product: text("product"),
            sku: text("sku"),
            qty,
            unit: text("unit"),
            price_cents,
        }))
    };
    let mut out = Vec::new();
    if let Some(rows) = b.get("lines").and_then(Value::as_array) {
        for row in rows {
            out.extend(line(row, "")?);
        }
    } else {
        for n in 1..=DOC_LINES {
            out.extend(line(b, &n.to_string())?);
        }
    }
    Ok(out)
}
/// A price field that may be left empty.
fn optional_cents(b: &Value, key: &str) -> std::result::Result<u64, String> {
    match web::text(b, key).trim() {
        "" => Ok(web::number(b, &format!("{key}_cents")).unwrap_or(0)),
        price => cents(price),
    }
}
/// What a `POST` answers: the record, and the page a form goes on to; or why not.
type Outcome = std::result::Result<(Value, (String, Params)), String>;
/// A `POST` of this module: the record and the page a form goes on to.
pub(crate) fn post(
    s: &mut ShopState,
    c: &ServiceContext,
    r: &HttpRequest,
    parts: &[&str],
    b: &Value,
    _effects: &mut Vec<ServiceEffect>,
) -> Option<Outcome> {
    let actor = c.actor.as_str();
    let text = |k: &str| web::text(b, k);
    let number = |k: &str| web::number(b, k).unwrap_or(0);
    let tick = c.tick;
    let chat = |id: &str| -> (String, Params) {
        (
            MESSENGER.to_owned(),
            Params::from([("c".to_owned(), id.to_owned())]),
        )
    };
    let panel = |id: &str, show: &str| -> (String, Params) {
        (
            MESSENGER.to_owned(),
            Params::from([
                ("c".to_owned(), id.to_owned()),
                ("show".to_owned(), show.to_owned()),
            ]),
        )
    };
    Some(match parts {
        ["api", "messages"] => (|| {
            let attachment = match web::uploads(r).into_iter().next() {
                Some(u) => Some(Attachment::of(&u.filename, &u.content_type, &u.bytes)?),
                None => match b.get("attachment").filter(|a| a.get("data").is_some()) {
                    Some(a) => {
                        let bytes = unbase64(&web::text(a, "data"))
                            .ok_or("the attachment's data is not base64")?;
                        Some(Attachment::of(
                            &web::text(a, "name"),
                            &web::text(a, "mime"),
                            &bytes,
                        )?)
                    }
                    None => None,
                },
            };
            let card = match b.get("card").filter(|v| v.is_object()) {
                Some(v) => Some(crate::Card {
                    kind: web::text(v, "kind"),
                    id: web::text(v, "id"),
                }),
                None if !text("card_kind").is_empty() => Some(crate::Card {
                    kind: text("card_kind"),
                    id: text("card_id"),
                }),
                None => None,
            };
            let extras = Extras {
                attachment,
                card,
                reply_to: text("reply_to"),
            };
            let (id, m) = s.post_message(
                actor,
                &text("conversation"),
                &text("supplier"),
                &text("product"),
                &text("text"),
                extras,
                tick,
            )?;
            let mut shown = m;
            if let Some(a) = &mut shown.attachment {
                a.data.clear();
            }
            Ok((json!({"conversation": id, "message": shown}), chat(&id)))
        })(),
        ["api", "messages", "feedback"] => s
            .mark_message(actor, &text("conversation"), &text("message"), &text("mark"))
            .map(|m| {
                (
                    json!({"conversation": text("conversation"), "message": m.id, "feedback": m.feedback}),
                    chat(&text("conversation")),
                )
            }),
        ["api", "conversations", id, "members"] => s
            .add_member(actor, id, &text("person"))
            .map(|x| (json!(lean(&x)), panel(id, "group"))),
        ["api", "conversations", id, "leave"] => {
            s.remove_member(actor, id, &text("person")).map(|x| {
                // Someone who left has no conversation to go back to.
                let next = if s.side_in(actor, &x).is_some() {
                    panel(id, "group")
                } else {
                    (MESSENGER.to_owned(), Params::new())
                };
                (json!(lean(&x)), next)
            })
        }
        ["api", "conversations", id, "title"] => s
            .retitle(actor, id, &text("title"))
            .map(|x| (json!(lean(&x)), panel(id, "group"))),
        ["api", "conversations", id, "rate"] => s
            .rate_service(actor, id, number("stars"), tick)
            .map(|x| (json!({"conversation": x.id, "rating": x.rating}), panel(id, "rate"))),
        ["api", "conversations", id, "draft-order"] => cents(&text("price"))
            .and_then(|price| {
                let terms = crate::wholesale_trade::terms_of(b)?;
                s.draft_in_chat(
                    actor,
                    id,
                    &text("product"),
                    &text("title"),
                    number("qty"),
                    price,
                    terms,
                    tick,
                )
            })
            .map(|(order, m)| (json!({"order": order, "message": m}), chat(id))),
        ["api", "documents", "quotation"] => (|| {
            let valid_until = match text("valid_until").trim() {
                "" => match number("valid_days") {
                    0 => 0,
                    days => tick + days * DAY_US,
                },
                // Valid through the day named.
                day => {
                    cw_service_common::civil::parse(day)
                        .ok_or("the validity date reads YYYY-MM-DD")?
                        + DAY_US
                }
            };
            let q = QuoteIn {
                conversation: text("conversation"),
                buyer: text("buyer"),
                inquiry: text("inquiry"),
                lines: lines_of(b)?,
                shipping_cents: optional_cents(b, "shipping")?,
                incoterm: text("incoterm"),
                lead_days: number("lead_days"),
                deposit_percent: number("deposit_percent"),
                valid_until,
                notes: text("notes"),
            };
            let (doc, m) = s.write_quotation(actor, q, tick)?;
            let next = chat(&doc.conversation);
            Ok((json!({"document": doc, "message": m}), next))
        })(),
        ["api", "documents", "invoice"] => s.write_invoice(actor, &text("order"), tick).map(
            |(doc, m)| {
                let next = chat(&doc.conversation);
                (json!({"document": doc, "message": m}), next)
            },
        ),
        ["api", "documents", id, step @ ("order" | "draft")] => s
            .order_on_quotation(actor, id, *step == "order", tick)
            .map(|o| {
                let next = (format!("/order/{}", o.id), Params::new());
                (json!(o), next)
            }),
        ["api", "seller", "messenger-settings"] => s
            .set_messenger(actor, &text("welcome"), &text("auto_reply"))
            .map(|m| {
                (
                    json!(m),
                    ("/seller/messenger-settings".to_owned(), Params::new()),
                )
            }),
        _ => return None,
    })
}
