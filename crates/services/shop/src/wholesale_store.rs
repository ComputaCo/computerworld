//! A store's back office beyond its listings' basics: variants with their own stock, the
//! price by quantity, a listing's quality score, what happened to each listing each day
//! (shown, opened, asked about, ordered), how fast and how often the store answers, its
//! quotations and the requests it may bid on, its page, its membership, the platform's
//! notices to it, its payouts, and the monitor: every change over time to its own listings
//! and to the listings of the stores it watches.
//!
//! The monitor does not depend on who made a change. The site keeps the last state it saw
//! of every listing (`monitor.seen`) and compares it with the listings on every request and
//! every timer, so a change a world writes straight into the state is recorded like one a
//! store made through its pages.
//!
//! What the public help pages of the real site say is kept as they say it: a title of at
//! most 128 characters, a price ladder of at most 3 tiers, the score's scale (base 5.0,
//! bonus 1.0, "High quality" from 5.5), the quote quota by membership (20, 40, 60), the
//! showcases (20, 20, 60), the response rate and time (first inquiries and messages of the
//! last 30 days, answered within 24 hours), the penalty thresholds (no stars at 36, closed
//! at 48, points lapse after 12 months, 3 days to appeal). The score's weights, the
//! membership prices, the quota of a store with no membership, the days an on-site check
//! takes and the whole monitor are this site's own design.
//!
//! Pages, all under `/seller` and all with the store's menu `store-nav` (`sn-<page>`):
//! `/seller/analytics` (`days-7|30|90`, `tot-<number>`, `an-<listing>` with `-imp`, `-views`,
//! `-ctr`, `-inq`, `-inqrate`, `-orders`, `-conv`, `-rev`, `-days`; `day-<date>` with the
//! same; `np-<listing>`; `cmp-you|average|leader` with `-views`, `-inq`, `-orders`, `-rev`),
//! `/seller/inquiries` (`response-rate`, `response-time`, `inq-<inquiry>` with `-t`, `-from`,
//! `-qty`, `-wait`; `wait-<conversation>` with `-from`, `-text`, `-wait`),
//! `/seller/quotations` (`qt-<n>` with `-what`, `-buyer`, `-price`, `-state`, `-rfq`,
//! `-order`, `-chat`), `/seller/rfq` (`quota`, `rc-all`, `rc-<category>`, `inq-<request>` with
//! `-t`, `-from`, `-qty`, `-dest`, `-slots`, `-age`, `-mine`), `/seller/store` (`page` with
//! `page-banner`, `page-intro`; `showcase-n`, `show-<listing>`, `unshow-<listing>`,
//! `first-<listing>`; `group` with `group-name`, `group-product`; `grp-<n>-name`,
//! `ungrp-<n>-<listing>`, `delgrp-<n>`), `/seller/membership` (`tier`, `mt-<tier>` with
//! `-price`, `-quota`, `-showcase`; `buy-gold`, `buy-gold-plus`, `audit`, `audit-request`,
//! `prices-note`), `/seller/notices` (`points`, `standing`, `th-<n>`, `nt-<id>` with `-kind`,
//! `-reason`, `-when`, `-points`, `-ack`, `-appeal`; `ack-<id>`, `appeal-<id>` with
//! `appeal-<id>-text`), `/seller/funds` (`balance`, `bank` with `bank-name`, `bank-routing`,
//! `bank-number`; `withdraw`, `withdraw-note`, `po-<order>` with `-amount`, `-fee`, `-when`,
//! `-ref`, `-state`; `wd-<n>` with `-amount`, `-when`, `-ref`, `-state`), `/seller/monitor`
//! (`ms-all`, `ms-mine`, `ms-<store>`, `mk-all`, `mk-<kind>`, `ev-<n>` with `-when`,
//! `-store`, `-p`, `-kind`, `-from`, `-to`; `mon-prev`, `mon-next`, `ws-<store>` with
//! `unwatch-<store>`, `wl-<listing>` with `-price`, `-moq`, `-stock`, `-state`; `watch-add`
//! with `watch-store`), and a closed store's `closure`, `to-notices`, `to-funds`.
use crate::wholesale::{cents, date, stamp, Change, Params, PriceTier, Supplier};
use crate::wholesale_guard::{RESTRICTION, SUSPENSION, TAKEDOWN, WARNING};
use crate::wholesale_view::{spaced, thousands, WView};
use crate::{money, ChatMessage, Product, ShopState};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::{ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_common as web;
use cw_service_common::civil::{civil, DAY_US, HOUR_US};
use cw_service_common::html::{
    button, div, el, empty, form, hidden, href, label, span, text_input, Html,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// One variant of a listing.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Sku {
    pub id: String,
    /// `Black / 400 W`: what the buyer chooses.
    pub name: String,
    /// What the variant adds to the listing's price at any quantity; may be zero.
    pub extra_cents: u64,
    pub stock: u64,
}
/// One listing on one day.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Stat {
    /// Times it was shown in a search or a list to someone outside its store.
    pub impressions: u64,
    /// Times its page was opened by someone outside its store.
    pub views: u64,
    /// Inquiries and first messages about it.
    pub inquiries: u64,
    pub orders: u64,
    pub units: u64,
    pub revenue_cents: u64,
}
/// A listing as the monitor last saw it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Snap {
    pub supplier: String,
    pub title: String,
    /// The lowest and highest unit price across the tiers.
    pub low_cents: u64,
    pub high_cents: u64,
    pub moq: u64,
    pub stock: u64,
    pub listed: bool,
}
/// One change to one listing: `price`, `stock`, `moq`, `new`, `removed`, `delisted`,
/// `relisted`, `title`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FeedEvent {
    pub n: u64,
    pub tick: u64,
    pub supplier: String,
    pub product: String,
    pub title: String,
    pub kind: String,
    pub from: String,
    pub to: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Monitor {
    pub seen: BTreeMap<String, Snap>,
    pub events: Vec<FeedEvent>,
    pub next: u64,
}
/// What a store shows on its own page.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StorePage {
    pub banner: String,
    pub intro: String,
    /// The listings it puts first.
    pub showcase: Vec<String>,
    /// Its own groups of listings, by name.
    pub groups: BTreeMap<String, Vec<String>>,
}
/// A store's paid membership (`tier`: `gold` or `gold-plus`, from `since` until `renews`),
/// the tier it asked to pay for (`wanted`), and the on-site check that makes a store a
/// Verified Supplier (`audit`: `Requested`, `Scheduled`, `Passed` or `Failed`; `audit_at`
/// is when the next step of it falls due, or when it passed).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Membership {
    pub tier: String,
    pub since: u64,
    pub renews: u64,
    pub audit: String,
    pub audit_at: u64,
    /// Quotes on requests for quotation this month (`2026-09` -> how many).
    pub quotes: BTreeMap<String, u64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub wanted: String,
}
/// Where the site pays a store: an account at a bank on the simulated rails.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PayoutBank {
    pub routing: String,
    pub number: String,
    pub name: String,
}
/// One withdrawal of what the site held for a store: `Sent`, or `Returned` when the bank
/// refused it and the amount went back to the balance.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Withdrawal {
    pub amount_cents: u64,
    pub tick: u64,
    pub by: String,
    pub status: String,
    pub reference: String,
}

pub(crate) const GOLD: &str = "gold";
pub(crate) const GOLD_PLUS: &str = "gold-plus";
/// What a year of each paid membership costs. Invented: the real prices are not public.
pub(crate) const GOLD_FEE_CENTS: u64 = 299_900;
pub(crate) const GOLD_PLUS_FEE_CENTS: u64 = 599_900;
const YEAR_US: u64 = 365 * DAY_US;
/// An on-site check is scheduled this long after it is asked for, and made this long
/// after it is scheduled.
const AUDIT_SCHEDULED_AFTER: u64 = 2 * DAY_US;
const AUDIT_VISIT_AFTER: u64 = 5 * DAY_US;
/// A request for quotation takes this many quotes.
pub(crate) const RFQ_SLOTS: u64 = 10;
const FEED_KEEP: usize = 5000;
const FEED_PAGE: usize = 30;
const WATCH_MAX: usize = 20;
const NO_STARS_AT: u64 = 36;
const CLOSE_AT: u64 = 48;
const APPEAL_WINDOW: u64 = 3 * DAY_US;
const TITLE_MAX: usize = 128;
const KINDS: &[(&str, &str)] = &[
    ("price", "Price"),
    ("stock", "Stock"),
    ("moq", "Minimum order"),
    ("title", "Title"),
    ("new", "New listing"),
    ("removed", "Removed"),
    ("delisted", "Delisted"),
    ("relisted", "Relisted"),
];

// ---- days ---------------------------------------------------------------------------
/// Days since 1970-01-01 of a date, so a day before the world clock's first has a number.
fn ordinal(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
fn from_ordinal(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}
/// The day a tick falls on, as a number.
pub(crate) fn day_of(tick: u64) -> i64 {
    let c = civil(tick);
    ordinal(c.year, c.month, c.day)
}
/// `2026-09-17`: the key a listing's day is kept under.
pub(crate) fn day_key(day: i64) -> String {
    let (y, m, d) = from_ordinal(day);
    format!("{y:04}-{m:02}-{d:02}")
}
fn day_number(key: &str) -> Option<i64> {
    let mut it = key.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (it.next()??, it.next()??, it.next()??);
    (it.next().is_none() && (1..=12).contains(&m) && (1..=31).contains(&d))
        .then(|| ordinal(y, m, d))
}
/// `3 hours`, `2 days 5 hours`: how long something has waited.
pub(crate) fn waited(us: u64) -> String {
    let hours = us / HOUR_US;
    let word = |n: u64, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    match (hours / 24, hours % 24) {
        (0, 0) => "less than 1 hour".into(),
        (0, h) => word(h, "hour"),
        (d, 0) => word(d, "day"),
        (d, h) => format!("{} {}", word(d, "day"), word(h, "hour")),
    }
}
/// `$12.30-13.80`, or one price when the lowest is the highest.
pub(crate) fn price_words(lo: u64, hi: u64) -> String {
    if lo == hi {
        money(lo)
    } else {
        format!("{}-{}", money(lo), money(hi).trim_start_matches('$'))
    }
}
/// `12.50`: an amount as a form field holds it.
pub(crate) fn plain(cents: u64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}
/// `12.5%`, or a dash when there is nothing to divide by.
pub(crate) fn percent(part: u64, whole: u64) -> String {
    if whole == 0 {
        return "-".into();
    }
    let tenths = (part * 1000 + whole / 2) / whole;
    format!("{}.{}%", tenths / 10, tenths % 10)
}

// ---- a store's level ------------------------------------------------------------------
impl Supplier {
    /// `verified`, `gold-plus`, `gold`, or nothing: the highest level the store holds.
    pub(crate) fn level(&self) -> &'static str {
        if self.verified {
            "verified"
        } else if self.membership.tier == GOLD_PLUS {
            GOLD_PLUS
        } else if self.membership.tier == GOLD {
            GOLD
        } else {
            ""
        }
    }
    /// The badge a buyer reads.
    pub(crate) fn badge(&self) -> &'static str {
        tier_name(self.level())
    }
    /// Quotes on requests for quotation the store may send in one month.
    pub fn quote_quota(&self) -> u64 {
        tier_quota(self.level())
    }
    /// Listings the store may put first on its page.
    pub(crate) fn showcase_max(&self) -> usize {
        tier_showcases(self.level())
    }
    /// 0 through 5: the buyers' rating in whole stars, and none at 36 penalty points.
    pub(crate) fn star_level(&self) -> u64 {
        if self.points >= NO_STARS_AT {
            0
        } else {
            (self.stars_tenths() + 5) / 10
        }
    }
    /// Quotes on requests for quotation sent in the month `tick` falls in.
    pub fn quotes_used(&self, tick: u64) -> u64 {
        self.membership
            .quotes
            .get(&civil(tick).month_key())
            .copied()
            .unwrap_or(0)
    }
}
pub(crate) fn tier_name(tier: &str) -> &'static str {
    match tier {
        "verified" => "Verified Supplier",
        GOLD_PLUS => "Gold Supplier Plus",
        GOLD => "Gold Supplier",
        _ => "",
    }
}
fn tier_quota(tier: &str) -> u64 {
    match tier {
        "verified" => 60,
        GOLD_PLUS => 40,
        GOLD => 20,
        _ => 5,
    }
}
fn tier_showcases(tier: &str) -> usize {
    match tier {
        "verified" => 60,
        _ => 20,
    }
}
fn tier_fee(tier: &str) -> u64 {
    if tier == GOLD_PLUS {
        GOLD_PLUS_FEE_CENTS
    } else {
        GOLD_FEE_CENTS
    }
}

// ---- a listing's quality score --------------------------------------------------------
/// A listing's product information score, in tenths (0 through 60), its level, and what
/// would raise it with the tenths each is worth.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Score {
    pub tenths: u64,
    pub level: &'static str,
    pub tips: Vec<String>,
}
impl Score {
    pub(crate) fn words(&self) -> String {
        format!("{}.{} · {}", self.tenths / 10, self.tenths % 10, self.level)
    }
}
/// The score of a listing. The base (up to 5.0) is how complete the listing is: title 1.0,
/// description 0.8, keywords 0.5, category 0.4, price tiers 0.6, variants or attributes
/// 0.5, lead time 0.4, a sample 0.4, stock 0.4. The bonus (up to 1.0) is clear pricing (a
/// full ladder of three tiers, 0.4) and services (dispatch within 15 days or from local
/// stock, 0.3; a store with a membership, 0.3). The weights are this site's own.
pub(crate) fn score(s: &ShopState, p: &Product) -> Score {
    let mut tenths = 0;
    let mut tips = Vec::new();
    let mut part = |got: u64, of: u64, tip: &str| {
        tenths += got;
        if got < of {
            let gain = of - got;
            tips.push(format!("{tip} (+{}.{})", gain / 10, gain % 10));
        }
    };
    let title = p.title.chars().count();
    part(
        match title {
            40..=TITLE_MAX => 10,
            20..=39 => 6,
            1..=19 => 3,
            _ => 0,
        },
        10,
        "Use a title of 40 to 128 characters",
    );
    part(
        match p.description.chars().count() {
            200.. => 8,
            80..=199 => 5,
            1..=79 => 2,
            _ => 0,
        },
        8,
        "Describe the product in 200 characters or more",
    );
    part(
        match p.keywords.len() {
            3.. => 5,
            1 | 2 => 3,
            _ => 0,
        },
        5,
        "Give three keywords or more",
    );
    part(
        if s.categories.iter().any(|c| c.id == p.category) {
            4
        } else {
            0
        },
        4,
        "File the listing under one of the site's categories",
    );
    part(
        match p.price_tiers.len() {
            2.. => 6,
            1 => 3,
            _ => 0,
        },
        6,
        "Price by quantity in two tiers or more",
    );
    part(
        if p.skus.len() >= 2 || p.bullets.len() >= 3 {
            5
        } else if !p.skus.is_empty() || !p.bullets.is_empty() {
            3
        } else {
            0
        },
        5,
        "Add two variants or more",
    );
    part(
        if p.lead_days > 0 { 4 } else { 0 },
        4,
        "State the lead time",
    );
    part(
        if p.sample_cents > 0 && p.sample_max > 0 {
            4
        } else {
            0
        },
        4,
        "Offer a sample",
    );
    part(
        if p.stock >= p.min_order() { 4 } else { 0 },
        4,
        "Keep at least one minimum order in stock",
    );
    let member = s
        .suppliers
        .get(&p.supplier)
        .is_some_and(|x| !x.level().is_empty());
    part(
        if p.price_tiers.len() >= 3 { 4 } else { 0 },
        4,
        "Bonus: a full ladder of three price tiers",
    );
    part(
        if p.local || (1..=15).contains(&p.lead_days) {
            3
        } else {
            0
        },
        3,
        "Bonus: dispatch within 15 days",
    );
    part(
        if member { 3 } else { 0 },
        3,
        "Bonus: a store with a membership",
    );
    Score {
        tenths,
        level: match tenths {
            55.. => "High quality",
            40..=54 => "Good",
            _ => "To be optimized",
        },
        tips,
    }
}

// ---- a store's listings -----------------------------------------------------------------
fn opt_number(b: &Value, k: &str) -> std::result::Result<Option<u64>, String> {
    let bad = || format!("{k} must be a whole number");
    match b.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n.as_u64().map(Some).ok_or_else(bad),
        Some(Value::String(t)) if t.trim().is_empty() => Ok(None),
        Some(Value::String(t)) => t.trim().parse().map(Some).map_err(|_| bad()),
        Some(_) => Err(bad()),
    }
}
/// An amount: text as a price (`12.50`), or a number of whole dollars.
fn opt_cents(b: &Value, k: &str) -> std::result::Result<Option<u64>, String> {
    match b.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|d| d.checked_mul(100))
            .map(Some)
            .ok_or_else(|| format!("{k} is not a price")),
        Some(Value::String(t)) if t.trim().is_empty() => Ok(None),
        Some(Value::String(t)) => cents(t).map(Some),
        Some(_) => Err(format!("{k} is not a price")),
    }
}
/// A field of text a body carries, or `None` when it does not name it.
fn opt_text(b: &Value, k: &str) -> Option<String> {
    b.get(k)
        .and_then(Value::as_str)
        .map(|t| t.trim().to_owned())
}
/// Keywords from a line of text with commas, or a list.
fn opt_keywords(b: &Value) -> Option<Vec<String>> {
    let words: Vec<String> = match b.get("keywords")? {
        Value::String(t) => t.split(',').map(|w| w.trim().to_owned()).collect(),
        Value::Array(a) => a
            .iter()
            .filter_map(|w| w.as_str().map(|w| w.trim().to_owned()))
            .collect(),
        _ => return None,
    };
    let mut out: Vec<String> = Vec::new();
    for w in words {
        if !w.is_empty() && !out.contains(&w) && out.len() < 10 {
            out.push(w.chars().take(50).collect());
        }
    }
    Some(out)
}
/// The price ladder a body names: `tiers` (a list of `min_qty` and `price_cents` or
/// `price`), or the first tier with `qty2`/`price2` and `qty3`/`price3`. `None` when the
/// body names no tier beyond the first.
fn ladder(b: &Value, moq: u64, price: u64) -> std::result::Result<Option<Vec<PriceTier>>, String> {
    if let Some(list) = b.get("tiers").and_then(Value::as_array) {
        let mut out = Vec::new();
        for t in list {
            let price_cents = match t.get("price_cents").and_then(Value::as_u64) {
                Some(c) => c,
                None => opt_cents(t, "price")?.ok_or("every tier needs a price")?,
            };
            out.push(PriceTier {
                min_qty: opt_number(t, "min_qty")?.ok_or("every tier needs a quantity")?,
                price_cents,
            });
        }
        return Ok(Some(out));
    }
    if !["qty2", "price2", "qty3", "price3"]
        .iter()
        .any(|k| b.get(*k).is_some())
    {
        return Ok(None);
    }
    let mut out = vec![PriceTier {
        min_qty: moq,
        price_cents: price,
    }];
    for n in [2, 3] {
        match (
            opt_number(b, &format!("qty{n}"))?,
            opt_cents(b, &format!("price{n}"))?,
        ) {
            (Some(min_qty), Some(price_cents)) => out.push(PriceTier {
                min_qty,
                price_cents,
            }),
            (None, None) => {}
            _ => return Err(format!("tier {n} needs both a quantity and a price")),
        }
    }
    Ok(Some(out))
}
/// The ladder's rules: one to three tiers, the first at the minimum order, each next one at
/// a larger quantity and at a price no higher.
pub(crate) fn check_ladder(tiers: &[PriceTier], moq: u64) -> std::result::Result<(), String> {
    if tiers.is_empty() || tiers.len() > 3 {
        return Err("a listing has one to three price tiers".into());
    }
    if tiers[0].min_qty != moq {
        return Err("the first price tier starts at the minimum order".into());
    }
    if tiers.iter().any(|t| t.price_cents == 0) {
        return Err("every tier needs a price".into());
    }
    for pair in tiers.windows(2) {
        if pair[1].min_qty <= pair[0].min_qty {
            return Err("each price tier starts at a larger quantity than the one before".into());
        }
        if pair[1].price_cents > pair[0].price_cents {
            return Err("a larger quantity cannot cost more per unit".into());
        }
    }
    Ok(())
}
fn ladder_words(tiers: &[PriceTier]) -> String {
    tiers
        .iter()
        .map(|t| format!("{}+ {}", t.min_qty, money(t.price_cents)))
        .collect::<Vec<_>>()
        .join(", ")
}
fn check_title(title: &str) -> std::result::Result<(), String> {
    if title.is_empty() {
        return Err("a title is required".into());
    }
    if title.chars().count() > TITLE_MAX {
        return Err(format!("a title has at most {TITLE_MAX} characters"));
    }
    Ok(())
}
/// The variants a body lists (`variants`: `name`, `extra` or `extra_cents`, `stock`).
fn variants(b: &Value) -> std::result::Result<Option<Vec<Sku>>, String> {
    let Some(list) = b.get("variants").and_then(Value::as_array) else {
        return Ok(None);
    };
    let mut out: Vec<Sku> = Vec::new();
    for v in list {
        let name = web::text(v, "name").trim().to_owned();
        if name.is_empty() {
            return Err("every variant needs a name".into());
        }
        if out.iter().any(|x| x.name == name) {
            return Err(format!("two variants are called {name}"));
        }
        let extra_cents = match v.get("extra_cents").and_then(Value::as_u64) {
            Some(c) => c,
            None => opt_cents(v, "extra")?.unwrap_or(0),
        };
        out.push(Sku {
            id: format!("v{}", out.len() + 1),
            name,
            extra_cents,
            stock: opt_number(v, "stock")?.unwrap_or(0),
        });
    }
    Ok(Some(out))
}

impl ShopState {
    fn open_store(&self, actor: &str) -> std::result::Result<String, String> {
        let store = self
            .store_of(actor)
            .ok_or_else(|| "this account runs no store".to_owned())?;
        if store.closed != 0 {
            return Err("this store is closed".into());
        }
        Ok(store.id.clone())
    }
    /// A new listing of the actor's store, from the fields a form or a JSON body names:
    /// `title`, `category`, `price` (the unit price at the minimum order) and `moq` are
    /// required; `unit`, `stock`, `description`, `keywords`, `lead_days`, the further
    /// tiers, `sample_price`, `sample_max` and `variants` are not.
    pub fn create_listing(
        &mut self,
        actor: &str,
        b: &Value,
        tick: u64,
    ) -> std::result::Result<Product, String> {
        let store = self.open_store(actor)?;
        let title = web::text(b, "title").trim().to_owned();
        check_title(&title)?;
        let category = web::text(b, "category");
        if !self.categories.iter().any(|c| c.id == category) {
            return Err("choose one of the site's categories".into());
        }
        let tiers_first = b
            .get("tiers")
            .and_then(Value::as_array)
            .and_then(|l| l.first())
            .cloned()
            .unwrap_or(Value::Null);
        let price = match opt_cents(b, "price")? {
            Some(p) => p,
            None => match tiers_first.get("price_cents").and_then(Value::as_u64) {
                Some(c) => c,
                None => opt_cents(&tiers_first, "price")?.unwrap_or(0),
            },
        };
        let moq = match opt_number(b, "moq")? {
            Some(m) => m,
            None => opt_number(&tiers_first, "min_qty")?.unwrap_or(0),
        };
        if price == 0 || moq == 0 {
            return Err("a price and a minimum order are required".into());
        }
        let tiers = ladder(b, moq, price)?.unwrap_or_else(|| {
            vec![PriceTier {
                min_qty: moq,
                price_cents: price,
            }]
        });
        check_ladder(&tiers, moq)?;
        let skus = variants(b)?.unwrap_or_default();
        let stock = if skus.is_empty() {
            opt_number(b, "stock")?.unwrap_or(0)
        } else {
            skus.iter().map(|v| v.stock).sum()
        };
        let sample_cents = opt_cents(b, "sample_price")?.unwrap_or(0);
        let sample_max = opt_number(b, "sample_max")?.unwrap_or(u64::from(sample_cents > 0));
        if (sample_cents == 0) != (sample_max == 0) {
            return Err("a sample needs a price and how many a buyer may take".into());
        }
        let mut id = crate::wholesale::slug(&title);
        if id.is_empty() {
            return Err("a title is required".into());
        }
        while self.products.contains_key(&id) {
            id.push_str("-2");
        }
        let unit = match opt_text(b, "unit").as_deref() {
            None | Some("") => "piece".to_owned(),
            Some(u) => u.to_owned(),
        };
        let mut what = format!(
            "Listed at {}, minimum order {moq}, stock {stock}",
            money(price)
        );
        if tiers.len() > 1 {
            what.push_str(&format!(", price tiers {}", ladder_words(&tiers)));
        }
        if !skus.is_empty() {
            what.push_str(&format!(", {} variants", skus.len()));
        }
        if sample_cents > 0 {
            what.push_str(&format!(", sample {}", money(sample_cents)));
        }
        let p = Product {
            id: id.clone(),
            category,
            title,
            seller: self.suppliers[&store].name.clone(),
            supplier: store,
            price_cents: price,
            moq,
            unit,
            price_tiers: tiers,
            stock,
            description: opt_text(b, "description").unwrap_or_default(),
            keywords: opt_keywords(b).unwrap_or_default(),
            lead_days: opt_number(b, "lead_days")?.unwrap_or(0),
            skus,
            sample_cents,
            sample_max,
            created: tick.max(1),
            history: vec![Change {
                tick,
                by: actor.to_owned(),
                what,
            }],
            ..Product::default()
        };
        self.products.insert(id, p.clone());
        Ok(p)
    }
    /// A store edits its own listing. A body changes the fields it names and leaves the
    /// rest. `price` alone moves every tier by the same amount; with `qty2`/`price2`,
    /// `qty3`/`price3` or `tiers` the ladder is what the body says. Each change is a line
    /// of the listing's history.
    pub fn edit_listing(
        &mut self,
        actor: &str,
        product: &str,
        b: &Value,
        tick: u64,
    ) -> std::result::Result<Product, String> {
        let store = self.open_store(actor)?;
        let old = self
            .products
            .get(product)
            .filter(|p| p.supplier == store)
            .ok_or("unknown listing")?
            .clone();
        let mut p = old.clone();
        if let Some(title) = opt_text(b, "title") {
            check_title(&title)?;
            p.title = title;
        }
        if let Some(category) = opt_text(b, "category") {
            if !self.categories.iter().any(|c| c.id == category) {
                return Err("choose one of the site's categories".into());
            }
            p.category = category;
        }
        if let Some(words) = opt_keywords(b) {
            p.keywords = words;
        }
        if let Some(text) = opt_text(b, "description") {
            p.description = text;
        }
        if let Some(unit) = opt_text(b, "unit").filter(|u| !u.is_empty() && *u != p.unit_word(1)) {
            p.unit = unit;
        }
        if b.get("lead_days").is_some() {
            p.lead_days = opt_number(b, "lead_days")?.unwrap_or(0);
        }
        // A list of tiers says the price and, when the body names no minimum order, that
        // too; otherwise each is what the body names, or what the listing has.
        let named = ladder(b, 0, 0)?;
        let first = named
            .as_ref()
            .filter(|_| b.get("tiers").is_some_and(Value::is_array))
            .and_then(|t| t.first())
            .cloned();
        let price = match (&first, b.get("price")) {
            (Some(t), _) => t.price_cents,
            (None, Some(_)) => opt_cents(b, "price")?.unwrap_or(0),
            (None, None) => old.price_cents,
        };
        let moq = match (b.get("moq"), &first) {
            (Some(_), _) => opt_number(b, "moq")?.unwrap_or(0),
            (None, Some(t)) => t.min_qty,
            (None, None) => old.min_order(),
        };
        if price == 0 || moq == 0 {
            return Err("a price and a minimum order are required".into());
        }
        match ladder(b, moq, price)? {
            Some(tiers) => {
                check_ladder(&tiers, moq)?;
                p.price_tiers = tiers;
            }
            None => {
                for tier in &mut p.price_tiers {
                    tier.price_cents = (tier.price_cents + price)
                        .saturating_sub(old.price_cents)
                        .max(1);
                }
                // The first tier starts at the minimum order, whatever it was before.
                if let Some(first) = p.price_tiers.first_mut() {
                    first.min_qty = moq;
                }
                let mut kept = 0;
                p.price_tiers.retain(|t| {
                    kept += 1;
                    kept == 1 || t.min_qty > moq
                });
            }
        }
        p.price_cents = price;
        p.moq = moq;
        if p.skus.is_empty() {
            if let Some(stock) = opt_number(b, "stock")? {
                p.stock = stock;
            }
        } else {
            let sum: u64 = p.skus.iter().map(|v| v.stock).sum();
            if opt_number(b, "stock")?.is_some_and(|n| n != sum) {
                return Err(
                    "this listing's stock is the sum of its variants: change a variant's stock"
                        .into(),
                );
            }
            p.stock = sum;
        }
        if b.get("sample_price").is_some() || b.get("sample_max").is_some() {
            let sample = match b.get("sample_price") {
                Some(_) => opt_cents(b, "sample_price")?.unwrap_or(0),
                None => old.sample_cents,
            };
            let most = match b.get("sample_max") {
                Some(_) => opt_number(b, "sample_max")?.unwrap_or(0),
                None => old.sample_max,
            };
            if (sample == 0) != (most == 0) {
                return Err("a sample needs a price and how many a buyer may take".into());
            }
            p.sample_cents = sample;
            p.sample_max = most;
        }
        let mut lines = Vec::new();
        if old.title != p.title {
            lines.push(format!("title \"{}\" to \"{}\"", old.title, p.title));
        }
        if old.category != p.category {
            lines.push(format!("category {} to {}", old.category, p.category));
        }
        if old.price_cents != p.price_cents {
            lines.push(format!(
                "price {} to {}",
                money(old.price_cents),
                money(p.price_cents)
            ));
        }
        if old.min_order() != p.moq {
            lines.push(format!("minimum order {} to {}", old.min_order(), p.moq));
        }
        if old.stock != p.stock {
            lines.push(format!("stock {} to {}", old.stock, p.stock));
        }
        if named.is_some() && old.price_tiers != p.price_tiers {
            lines.push(format!("price tiers to {}", ladder_words(&p.price_tiers)));
        }
        if old.unit != p.unit {
            lines.push(format!("unit {} to {}", old.unit_word(1), p.unit));
        }
        if old.lead_days != p.lead_days {
            lines.push(format!(
                "lead time {} to {} days",
                old.lead_days, p.lead_days
            ));
        }
        if old.keywords != p.keywords {
            lines.push(format!("keywords to {}", p.keywords.join(", ")));
        }
        if old.description != p.description {
            lines.push("the description".into());
        }
        if old.sample_cents != p.sample_cents {
            lines.push(format!(
                "sample price {} to {}",
                money(old.sample_cents),
                money(p.sample_cents)
            ));
        }
        if old.sample_max != p.sample_max {
            lines.push(format!(
                "samples a buyer may take {} to {}",
                old.sample_max, p.sample_max
            ));
        }
        if !lines.is_empty() {
            p.history.push(Change {
                tick,
                by: actor.to_owned(),
                what: format!("Changed {}", lines.join(", ")),
            });
        }
        self.products.insert(p.id.clone(), p.clone());
        Ok(p)
    }
    /// Adds a variant (`sku` empty), changes one, or removes one (`remove`). A listing with
    /// variants has their summed stock.
    pub fn set_variant(
        &mut self,
        actor: &str,
        product: &str,
        sku: &str,
        remove: bool,
        b: &Value,
        tick: u64,
    ) -> std::result::Result<Product, String> {
        let store = self.open_store(actor)?;
        let p = self
            .products
            .get_mut(product)
            .filter(|p| p.supplier == store)
            .ok_or("unknown listing")?;
        let what = if remove {
            let at = p
                .skus
                .iter()
                .position(|v| v.id == sku)
                .ok_or("unknown variant")?;
            let gone = p.skus.remove(at);
            format!("Removed variant {}", gone.name)
        } else {
            let name = opt_text(b, "name").unwrap_or_default();
            let extra = opt_cents(b, "extra")?;
            let stock = opt_number(b, "stock")?;
            if sku.is_empty() {
                if name.is_empty() {
                    return Err("a variant needs a name".into());
                }
                if p.skus.iter().any(|v| v.name == name) {
                    return Err(format!("this listing already has a variant {name}"));
                }
                if p.skus.len() >= 50 {
                    return Err("a listing has at most 50 variants".into());
                }
                let mut n = p.skus.len() + 1;
                while p.skus.iter().any(|v| v.id == format!("v{n}")) {
                    n += 1;
                }
                let v = Sku {
                    id: format!("v{n}"),
                    name,
                    extra_cents: extra.unwrap_or(0),
                    stock: stock.unwrap_or(0),
                };
                let line = format!(
                    "Added variant {}, extra {}, stock {}",
                    v.name,
                    money(v.extra_cents),
                    v.stock
                );
                p.skus.push(v);
                line
            } else {
                if !name.is_empty() && p.skus.iter().any(|v| v.name == name && v.id != sku) {
                    return Err(format!("this listing already has a variant {name}"));
                }
                let v = p
                    .skus
                    .iter_mut()
                    .find(|v| v.id == sku)
                    .ok_or("unknown variant")?;
                let was = v.clone();
                if !name.is_empty() {
                    v.name = name;
                }
                if let Some(extra) = extra {
                    v.extra_cents = extra;
                }
                if let Some(stock) = stock {
                    v.stock = stock;
                }
                if *v == was {
                    return Ok(p.clone());
                }
                let mut parts = Vec::new();
                if was.name != v.name {
                    parts.push(format!("name to {}", v.name));
                }
                if was.extra_cents != v.extra_cents {
                    parts.push(format!(
                        "extra {} to {}",
                        money(was.extra_cents),
                        money(v.extra_cents)
                    ));
                }
                if was.stock != v.stock {
                    parts.push(format!("stock {} to {}", was.stock, v.stock));
                }
                format!("Changed variant {}: {}", was.name, parts.join(", "))
            }
        };
        if !p.skus.is_empty() {
            p.stock = p.skus.iter().map(|v| v.stock).sum();
        }
        p.history.push(Change {
            tick,
            by: actor.to_owned(),
            what,
        });
        Ok(p.clone())
    }

    // ---- the monitor ----------------------------------------------------------------
    /// The monitor's first look: every listing as it is, and no event.
    pub(crate) fn monitor_baseline(&mut self) {
        if self.monitor.seen.is_empty() {
            self.monitor.seen = self
                .products
                .iter()
                .map(|(id, p)| (id.clone(), snap(p)))
                .collect();
        }
    }
    /// Brings the site up to date with the clock and the monitor up to date with the
    /// listings as they are now. Reports whether anything was written, so the caller
    /// saves the state.
    pub(crate) fn watch(&mut self, tick: u64) -> bool {
        let kept = self.upkeep(tick);
        let seen = &self.monitor.seen;
        let same = seen.len() == self.products.len()
            && self
                .products
                .iter()
                .zip(seen.iter())
                .all(|((id, p), (was_id, was))| id == was_id && same(was, p));
        if same {
            return kept;
        }
        let mut events = Vec::new();
        let mut note = |p: &str, snap: &Snap, kind: &str, from: String, to: String| {
            events.push(FeedEvent {
                n: 0,
                tick,
                supplier: snap.supplier.clone(),
                product: p.to_owned(),
                title: snap.title.clone(),
                kind: kind.to_owned(),
                from,
                to,
            });
        };
        let mut next = BTreeMap::new();
        for (id, p) in &self.products {
            let now = snap(p);
            match self.monitor.seen.get(id) {
                None => note(
                    id,
                    &now,
                    "new",
                    String::new(),
                    format!(
                        "{}, minimum order {}, stock {}",
                        price_words(now.low_cents, now.high_cents),
                        now.moq,
                        now.stock
                    ),
                ),
                Some(was) if *was != now => {
                    if was.title != now.title {
                        note(id, &now, "title", was.title.clone(), now.title.clone());
                    }
                    if (was.low_cents, was.high_cents) != (now.low_cents, now.high_cents) {
                        note(
                            id,
                            &now,
                            "price",
                            price_words(was.low_cents, was.high_cents),
                            price_words(now.low_cents, now.high_cents),
                        );
                    }
                    if was.moq != now.moq {
                        note(id, &now, "moq", was.moq.to_string(), now.moq.to_string());
                    }
                    if was.stock != now.stock {
                        note(
                            id,
                            &now,
                            "stock",
                            was.stock.to_string(),
                            now.stock.to_string(),
                        );
                    }
                    if was.listed != now.listed {
                        let words = |on: bool| if on { "On sale" } else { "Delisted" };
                        note(
                            id,
                            &now,
                            if now.listed { "relisted" } else { "delisted" },
                            words(was.listed).into(),
                            words(now.listed).into(),
                        );
                    }
                }
                Some(_) => {}
            }
            next.insert(id.clone(), now);
        }
        for (id, was) in &self.monitor.seen {
            if !self.products.contains_key(id) {
                note(
                    id,
                    was,
                    "removed",
                    format!(
                        "{}, minimum order {}, stock {}",
                        price_words(was.low_cents, was.high_cents),
                        was.moq,
                        was.stock
                    ),
                    String::new(),
                );
            }
        }
        for mut e in events {
            self.monitor.next += 1;
            e.n = self.monitor.next;
            self.monitor.events.push(e);
        }
        let extra = self.monitor.events.len().saturating_sub(FEED_KEEP);
        self.monitor.events.drain(..extra);
        self.monitor.seen = next;
        true
    }
    /// What the clock and the platform's notices change without anyone asking: a
    /// membership that ran out, an on-site check that fell due, a store's penalty points,
    /// and the closure of a store at 48.
    fn upkeep(&mut self, tick: u64) -> bool {
        let mut changed = false;
        let mut totals: BTreeMap<String, u64> = BTreeMap::new();
        for n in self.security.notices.values() {
            if n.points > 0 && tick < n.tick + YEAR_US && n.appeal_state != "Upheld" {
                if let Some(store) = self.suppliers.iter().find(|(_, s)| s.runs(&n.actor)) {
                    *totals.entry(store.0.clone()).or_default() += n.points;
                }
            }
        }
        let mut closing = Vec::new();
        for (id, s) in &mut self.suppliers {
            let m = &mut s.membership;
            if !m.tier.is_empty() && m.renews > 0 && tick >= m.renews {
                // The membership ran out, and the check that came with it.
                m.tier.clear();
                m.since = 0;
                m.renews = 0;
                if !m.audit.is_empty() {
                    if m.audit == "Passed" {
                        s.verified = false;
                    }
                    m.audit.clear();
                    m.audit_at = 0;
                }
                changed = true;
            }
            if m.audit_at > 0 && tick >= m.audit_at {
                if m.audit == "Requested" {
                    m.audit = "Scheduled".into();
                    m.audit_at = tick + AUDIT_VISIT_AFTER;
                    changed = true;
                } else if m.audit == "Scheduled" {
                    m.audit = "Passed".into();
                    m.audit_at = tick;
                    s.verified = true;
                    changed = true;
                }
            }
            let points = totals.get(id).copied().unwrap_or(0);
            if s.points != points {
                s.points = points;
                changed = true;
            }
            if points >= CLOSE_AT && s.closed == 0 {
                s.closed = tick.max(1);
                closing.push(id.clone());
                changed = true;
            } else if points < CLOSE_AT && s.closed != 0 {
                s.closed = 0;
                changed = true;
            }
        }
        for p in self.products.values_mut() {
            if p.listed() && closing.contains(&p.supplier) {
                p.status = "delisted".into();
                p.history.push(Change {
                    tick,
                    by: "platform".into(),
                    what: "Removed by the platform: the store is closed".into(),
                });
            }
        }
        changed
    }
    /// The stores whose changes a store reads: its own first, then the ones it watches.
    fn feed_stores(&self, store: &Supplier) -> Vec<String> {
        let mut out = vec![store.id.clone()];
        out.extend(
            store
                .watching
                .iter()
                .filter(|w| self.suppliers.contains_key(*w))
                .cloned(),
        );
        out
    }
    /// The store's feed, oldest first: its own listings' changes and its watched stores',
    /// narrowed to one store (`mine` is its own), one kind and one listing.
    pub(crate) fn feed(
        &self,
        store: &Supplier,
        only: &str,
        kind: &str,
        product: &str,
        since: u64,
    ) -> Vec<&FeedEvent> {
        let stores = self.feed_stores(store);
        let only = if only == "mine" { &store.id } else { only };
        self.monitor
            .events
            .iter()
            .filter(|e| e.n > since && stores.contains(&e.supplier))
            .filter(|e| only.is_empty() || e.supplier == only)
            .filter(|e| kind.is_empty() || e.kind == kind)
            .filter(|e| product.is_empty() || e.product == product)
            .collect()
    }
    /// Starts or stops watching another store, and reports the side it landed on.
    pub fn set_watching(&mut self, actor: &str, other: &str) -> std::result::Result<bool, String> {
        let store = self
            .store_of(actor)
            .ok_or("this account runs no store")?
            .id
            .clone();
        // A person types a store's name as they read it; its id is in its page's address.
        let named = other.trim();
        let other = match self.suppliers.get(named) {
            Some(found) => found.id.clone(),
            None => self
                .suppliers
                .values()
                .find(|x| x.name.eq_ignore_ascii_case(named))
                .map(|x| x.id.clone())
                .ok_or("unknown store")?,
        };
        let other = other.as_str();
        if other == store {
            return Err("a store's own listings are always in its monitor".into());
        }
        let list = &mut self
            .suppliers
            .get_mut(&store)
            .ok_or("unknown store")?
            .watching;
        match list.iter().position(|s| s == other) {
            Some(at) => {
                list.remove(at);
                Ok(false)
            }
            None if list.len() >= WATCH_MAX => {
                Err(format!("a store watches at most {WATCH_MAX} others"))
            }
            None => {
                list.push(other.to_owned());
                Ok(true)
            }
        }
    }

    // ---- membership -----------------------------------------------------------------
    /// The tier a payment of the store's membership would buy now.
    pub(crate) fn membership_wanted(&self, supplier: &str) -> &'static str {
        match self.suppliers.get(supplier) {
            Some(s) if s.membership.wanted == GOLD_PLUS || s.membership.tier == GOLD => GOLD_PLUS,
            _ => GOLD,
        }
    }
    /// What the actor's store owes for the membership it asked for.
    pub(crate) fn membership_bill(
        &self,
        actor: &str,
        supplier: &str,
    ) -> std::result::Result<u64, String> {
        let store = self
            .suppliers
            .get(supplier)
            .filter(|s| s.runs(actor))
            .ok_or("unknown store")?;
        if store.closed != 0 {
            return Err("this store is closed".into());
        }
        if store.membership.tier == GOLD_PLUS {
            return Err("this store is already a Gold Supplier Plus".into());
        }
        Ok(tier_fee(self.membership_wanted(supplier)))
    }
    /// The store says which membership it will pay for.
    pub fn want_membership(
        &mut self,
        actor: &str,
        tier: &str,
    ) -> std::result::Result<String, String> {
        let id = self.open_store(actor)?;
        if tier != GOLD && tier != GOLD_PLUS {
            return Err("choose Gold Supplier or Gold Supplier Plus".into());
        }
        let open = self
            .payments
            .values()
            .any(|p| p.membership == id && p.open());
        let store = self.suppliers.get_mut(&id).ok_or("unknown store")?;
        let have = store.membership.tier.as_str();
        if have == GOLD_PLUS || have == tier {
            return Err(format!("this store is already a {}", tier_name(have)));
        }
        if open && store.membership.wanted != tier {
            return Err("a membership payment is open: finish or cancel it first".into());
        }
        store.membership.wanted = tier.to_owned();
        Ok(id)
    }
    /// The store asks for the on-site check that makes it a Verified Supplier.
    pub fn request_audit(
        &mut self,
        actor: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Membership, String> {
        let id = self.open_store(actor)?;
        let store = self.suppliers.get_mut(&id).ok_or("unknown store")?;
        if store.verified {
            return Err("this store is already a Verified Supplier".into());
        }
        if store.membership.tier.is_empty() {
            return Err("the on-site check is for stores with a membership".into());
        }
        if matches!(store.membership.audit.as_str(), "Requested" | "Scheduled") {
            return Err("an on-site check is already under way".into());
        }
        store.membership.audit = "Requested".into();
        store.membership.audit_at = tick + AUDIT_SCHEDULED_AFTER;
        effects.push(ServiceEffect::Schedule {
            delay_us: AUDIT_SCHEDULED_AFTER,
            token: format!("store:audit:{id}"),
            data: Value::Null,
        });
        Ok(store.membership.clone())
    }

    // ---- notices --------------------------------------------------------------------
    /// The platform's notices to the members of a store, newest first.
    pub(crate) fn store_notices(&self, store: &Supplier) -> Vec<&crate::Notice> {
        let mut v: Vec<&crate::Notice> = self
            .security
            .notices
            .values()
            .filter(|n| store.runs(&n.actor))
            .collect();
        v.sort_by(|a, b| b.tick.cmp(&a.tick).then_with(|| a.id.cmp(&b.id)));
        v
    }
    fn notice_of(
        &mut self,
        actor: &str,
        id: &str,
    ) -> std::result::Result<&mut crate::Notice, String> {
        let store = self
            .store_of(actor)
            .ok_or("this account runs no store")?
            .clone();
        self.security
            .notices
            .get_mut(id)
            .filter(|n| store.runs(&n.actor))
            .ok_or_else(|| "unknown notice".to_owned())
    }
    pub fn acknowledge_notice(
        &mut self,
        actor: &str,
        id: &str,
        tick: u64,
    ) -> std::result::Result<crate::Notice, String> {
        let n = self.notice_of(actor, id)?;
        if n.acknowledged == 0 {
            n.acknowledged = tick.max(1);
        }
        Ok(n.clone())
    }
    /// An appeal: within 3 days of the notice, once. The platform rules on it later
    /// (`appeal_state` becomes `Upheld`, which removes the points, or `Rejected`).
    pub fn appeal_notice(
        &mut self,
        actor: &str,
        id: &str,
        text: &str,
        tick: u64,
    ) -> std::result::Result<crate::Notice, String> {
        let n = self.notice_of(actor, id)?;
        if text.trim().is_empty() {
            return Err("say why the notice is wrong".into());
        }
        if !n.appeal_state.is_empty() {
            return Err("this notice was already appealed".into());
        }
        if tick > n.tick + APPEAL_WINDOW {
            return Err("an appeal is made within 3 days of the notice".into());
        }
        n.appeal = text.trim().to_owned();
        n.appeal_tick = tick.max(1);
        n.appeal_state = "Submitted".into();
        Ok(n.clone())
    }

    // ---- payouts --------------------------------------------------------------------
    pub fn set_payout_bank(
        &mut self,
        actor: &str,
        name: &str,
        routing: &str,
        number: &str,
    ) -> std::result::Result<PayoutBank, String> {
        let id = self
            .store_of(actor)
            .ok_or("this account runs no store")?
            .id
            .clone();
        let digits = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit());
        let (name, routing, number) = (name.trim(), routing.trim(), number.trim());
        if name.is_empty() {
            return Err("the account holder's name is required".into());
        }
        if routing.len() != 9 || !digits(routing) {
            return Err("a routing number has 9 digits".into());
        }
        if !(4..=17).contains(&number.len()) || !digits(number) {
            return Err("an account number has 4 to 17 digits".into());
        }
        let bank = PayoutBank {
            routing: routing.to_owned(),
            number: number.to_owned(),
            name: name.to_owned(),
        };
        self.suppliers.get_mut(&id).ok_or("unknown store")?.payout = bank.clone();
        Ok(bank)
    }
    /// Sends everything the site holds for the store to its bank account by ACH.
    pub fn withdraw(
        &mut self,
        actor: &str,
        tick: u64,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Withdrawal, String> {
        let store = self.store_of(actor).ok_or("this account runs no store")?;
        let (id, amount, n) = (
            store.id.clone(),
            store.balance_cents,
            store.withdrawals.len(),
        );
        if amount == 0 {
            return Err("there is nothing to withdraw".into());
        }
        if store.payout.number.is_empty() || store.payout.routing.is_empty() {
            return Err("name the bank account to withdraw to first".into());
        }
        let sent = self.send_to_store(
            &id,
            amount,
            &format!("Withdrawal {}", n + 1),
            &format!("store:withdrawn:{id}:{n}"),
            effects,
        );
        if !sent {
            return Err("withdrawals cannot be sent now".into());
        }
        let w = Withdrawal {
            amount_cents: amount,
            tick,
            by: actor.to_owned(),
            status: "Sent".into(),
            reference: String::new(),
        };
        let store = self.suppliers.get_mut(&id).ok_or("unknown store")?;
        store.balance_cents = 0;
        store.withdrawals.push(w.clone());
        Ok(w)
    }

    // ---- the store's page -----------------------------------------------------------
    fn own_listing(&self, store: &str, product: &str) -> std::result::Result<(), String> {
        self.products
            .get(product)
            .filter(|p| p.supplier == store)
            .map(|_| ())
            .ok_or_else(|| "unknown listing".to_owned())
    }
    pub fn edit_store_page(
        &mut self,
        actor: &str,
        b: &Value,
    ) -> std::result::Result<StorePage, String> {
        let id = self.open_store(actor)?;
        let most = self.suppliers[&id].showcase_max();
        let mut page = self.suppliers[&id].page.clone();
        if let Some(banner) = opt_text(b, "banner") {
            if banner.chars().count() > 120 {
                return Err("a banner line has at most 120 characters".into());
            }
            page.banner = banner;
        }
        if let Some(intro) = opt_text(b, "intro") {
            if intro.chars().count() > 1000 {
                return Err("an introduction has at most 1,000 characters".into());
            }
            page.intro = intro;
        }
        if b.get("showcase").is_some_and(Value::is_array) {
            let list = web::strings(b, "showcase");
            let mut out: Vec<String> = Vec::new();
            for p in list {
                self.own_listing(&id, &p)?;
                if !out.contains(&p) {
                    out.push(p);
                }
            }
            if out.len() > most {
                return Err(format!("this store has {most} showcases"));
            }
            page.showcase = out;
        }
        if let Some(groups) = b.get("groups").and_then(Value::as_object) {
            let mut out = BTreeMap::new();
            for (name, list) in groups {
                let name = check_group(name)?;
                let mut members: Vec<String> = Vec::new();
                for p in list.as_array().into_iter().flatten() {
                    let p = p.as_str().unwrap_or_default();
                    self.own_listing(&id, p)?;
                    if !members.iter().any(|m| m == p) {
                        members.push(p.to_owned());
                    }
                }
                out.insert(name, members);
            }
            if out.len() > 10 {
                return Err("a store has at most 10 product groups".into());
            }
            page.groups = out;
        }
        self.suppliers.get_mut(&id).ok_or("unknown store")?.page = page.clone();
        Ok(page)
    }
    /// `add`, `remove` or `first`: a listing in the store's showcase.
    pub fn set_showcase(
        &mut self,
        actor: &str,
        product: &str,
        step: &str,
    ) -> std::result::Result<StorePage, String> {
        let id = self.open_store(actor)?;
        self.own_listing(&id, product)?;
        let store = self.suppliers.get_mut(&id).ok_or("unknown store")?;
        let most = store.showcase_max();
        let list = &mut store.page.showcase;
        let at = list.iter().position(|p| p == product);
        match (step, at) {
            ("remove", Some(at)) => {
                list.remove(at);
            }
            ("remove", None) => return Err("this listing is not in the showcase".into()),
            ("first", Some(at)) => {
                let p = list.remove(at);
                list.insert(0, p);
            }
            ("first", None) | ("add" | "", None) => {
                if list.len() >= most {
                    return Err(format!("this store has {most} showcases"));
                }
                if step == "first" {
                    list.insert(0, product.to_owned());
                } else {
                    list.push(product.to_owned());
                }
            }
            ("add" | "", Some(_)) => return Err("this listing is already in the showcase".into()),
            _ => return Err("unknown step".into()),
        }
        Ok(store.page.clone())
    }
    /// `add` a listing to a group (made when new), `remove` one from it, or `delete` it.
    pub fn set_group(
        &mut self,
        actor: &str,
        name: &str,
        product: &str,
        step: &str,
    ) -> std::result::Result<StorePage, String> {
        let id = self.open_store(actor)?;
        let name = check_group(name)?;
        if step != "delete" {
            self.own_listing(&id, product)?;
        }
        let store = self.suppliers.get_mut(&id).ok_or("unknown store")?;
        let groups = &mut store.page.groups;
        match step {
            "delete" => {
                groups.remove(&name).ok_or("unknown group")?;
            }
            "remove" => {
                let list = groups.get_mut(&name).ok_or("unknown group")?;
                let at = list
                    .iter()
                    .position(|p| p == product)
                    .ok_or("this listing is not in the group")?;
                list.remove(at);
            }
            "add" | "" => {
                if !groups.contains_key(&name) && groups.len() >= 10 {
                    return Err("a store has at most 10 product groups".into());
                }
                let list = groups.entry(name).or_default();
                if list.iter().any(|p| p == product) {
                    return Err("this listing is already in the group".into());
                }
                list.push(product.to_owned());
            }
            _ => return Err("unknown step".into()),
        }
        Ok(store.page.clone())
    }
}
fn check_group(name: &str) -> std::result::Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a group needs a name".into());
    }
    if name.chars().count() > 40 {
        return Err("a group's name has at most 40 characters".into());
    }
    Ok(name.to_owned())
}
fn snap(p: &Product) -> Snap {
    let (low_cents, high_cents) = p.price_range();
    Snap {
        supplier: p.supplier.clone(),
        title: p.title.clone(),
        low_cents,
        high_cents,
        moq: p.min_order(),
        stock: p.stock,
        listed: p.listed(),
    }
}
/// Whether a listing is still what the monitor saw, without building anything.
fn same(was: &Snap, p: &Product) -> bool {
    was.stock == p.stock
        && was.moq == p.min_order()
        && was.listed == p.listed()
        && (was.low_cents, was.high_cents) == p.price_range()
        && was.title == p.title
        && was.supplier == p.supplier
}

// ---- analytics ------------------------------------------------------------------------
impl Stat {
    fn add(&mut self, other: &Stat) {
        self.impressions += other.impressions;
        self.views += other.views;
        self.inquiries += other.inquiries;
        self.orders += other.orders;
        self.units += other.units;
        self.revenue_cents += other.revenue_cents;
    }
    fn json(&self) -> Value {
        json!({
            "impressions": self.impressions, "views": self.views,
            "ctr": percent(self.views, self.impressions),
            "inquiries": self.inquiries, "inquiry_rate": percent(self.inquiries, self.views),
            "orders": self.orders, "conversion": percent(self.orders, self.views),
            "units": self.units, "revenue_cents": self.revenue_cents,
        })
    }
}
/// The 7, 30 or 90 days a `days` parameter asks for; anything else is 30.
pub(crate) fn period(days: &str) -> u64 {
    match days {
        "7" => 7,
        "90" => 90,
        _ => 30,
    }
}
/// Every listing's days from `from` through `to`: what the site counted (and a world
/// seeded) in `stats`, and on top the inquiries, first messages and orders that name the
/// listing, each on the day it was made.
pub(crate) fn ledger(s: &ShopState, from: i64, to: i64) -> BTreeMap<&str, BTreeMap<i64, Stat>> {
    let mut out: BTreeMap<&str, BTreeMap<i64, Stat>> = BTreeMap::new();
    let within = |day: i64| (from..=to).contains(&day);
    for (id, days) in &s.stats {
        for (key, stat) in days {
            if let Some(day) = day_number(key).filter(|d| within(*d)) {
                out.entry(id.as_str())
                    .or_default()
                    .entry(day)
                    .or_default()
                    .add(stat);
            }
        }
    }
    // One buyer asking about one listing on one day is one inquiry, whether it came as
    // an inquiry, as the message the inquiry also sends, or as a first message.
    let mut asked: BTreeSet<(&str, &str, i64)> = BTreeSet::new();
    for i in s.inquiries.values().filter(|i| !i.product.is_empty()) {
        asked.insert((i.product.as_str(), i.buyer.as_str(), day_of(i.tick)));
    }
    for c in s.conversations.values().filter(|c| !c.product.is_empty()) {
        if let Some(first) = first_from_buyer(c) {
            asked.insert((c.product.as_str(), c.buyer.as_str(), day_of(first.tick)));
        }
    }
    for (product, _, day) in asked {
        if within(day) {
            out.entry(product)
                .or_default()
                .entry(day)
                .or_default()
                .inquiries += 1;
        }
    }
    for o in s.orders.values() {
        let day = day_of(o.tick);
        if !within(day) {
            continue;
        }
        let mut counted: Vec<&str> = Vec::new();
        for item in &o.items {
            let stat = out
                .entry(item.product.as_str())
                .or_default()
                .entry(day)
                .or_default();
            if !counted.contains(&item.product.as_str()) {
                counted.push(item.product.as_str());
                stat.orders += 1;
            }
            stat.units += item.qty;
            stat.revenue_cents += item.qty * item.price_cents;
        }
    }
    out
}
fn total<'a>(days: impl IntoIterator<Item = &'a Stat>) -> Stat {
    let mut sum = Stat::default();
    for d in days {
        sum.add(d);
    }
    sum
}
/// What the analytics page and its JSON show a store.
pub(crate) struct Analytics<'a> {
    pub days: u64,
    pub from: i64,
    pub to: i64,
    pub totals: Stat,
    /// The store's listings with their totals over the period.
    pub listings: Vec<(&'a Product, Stat)>,
    pub idle: Vec<&'a Product>,
    /// The category most of the store's listings are in, and in it: the store, the
    /// average of the other stores, and the other store that sold most.
    pub category: String,
    pub compare: Option<(Stat, Stat, Stat)>,
    /// One listing day by day, newest first, when one was asked for.
    pub daily: Option<(&'a Product, Vec<(i64, Stat)>)>,
}
pub(crate) fn analytics<'a>(
    s: &'a ShopState,
    store: &Supplier,
    tick: u64,
    days: u64,
    product: &str,
) -> Analytics<'a> {
    let to = day_of(tick);
    let from = to - days as i64 + 1;
    let book = ledger(s, from, to);
    let sum_of = |id: &str| book.get(id).map(|d| total(d.values())).unwrap_or_default();
    let mine: Vec<&Product> = s
        .products
        .values()
        .filter(|p| p.supplier == store.id)
        .collect();
    let listings: Vec<(&Product, Stat)> = mine.iter().map(|p| (*p, sum_of(&p.id))).collect();
    let totals = total(listings.iter().map(|(_, t)| t));
    let idle = listings
        .iter()
        .filter(|(p, t)| p.listed() && t.views == 0 && t.orders == 0)
        .map(|(p, _)| *p)
        .collect();
    let mut by_category: BTreeMap<&str, usize> = BTreeMap::new();
    for p in &mine {
        *by_category.entry(p.category.as_str()).or_default() += 1;
    }
    let category = by_category
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(c, _)| (*c).to_owned())
        .unwrap_or_default();
    let mut stores: BTreeMap<&str, Stat> = BTreeMap::new();
    for p in s.products.values().filter(|p| p.category == category) {
        stores
            .entry(p.supplier.as_str())
            .or_default()
            .add(&sum_of(&p.id));
    }
    let you = stores.remove(store.id.as_str()).unwrap_or_default();
    let compare = (!stores.is_empty()).then(|| {
        let n = stores.len() as u64;
        let sum = total(stores.values());
        let average = Stat {
            impressions: sum.impressions / n,
            views: sum.views / n,
            inquiries: sum.inquiries / n,
            orders: sum.orders / n,
            units: sum.units / n,
            revenue_cents: sum.revenue_cents / n,
        };
        let leader = stores
            .iter()
            .max_by(|a, b| {
                (a.1.revenue_cents, a.1.orders, a.1.views)
                    .cmp(&(b.1.revenue_cents, b.1.orders, b.1.views))
                    .then_with(|| b.0.cmp(a.0))
            })
            .map(|(_, t)| t.clone())
            .unwrap_or_default();
        (you, average, leader)
    });
    let daily = mine.iter().find(|p| p.id == product).map(|p| {
        let days = book.get(p.id.as_str());
        let rows = (from..=to)
            .rev()
            .map(|d| (d, days.and_then(|m| m.get(&d)).cloned().unwrap_or_default()))
            .collect();
        (*p, rows)
    });
    Analytics {
        days,
        from,
        to,
        totals,
        listings,
        idle,
        category,
        compare,
        daily,
    }
}
impl Analytics<'_> {
    fn json(&self) -> Value {
        let row = |p: &Product, t: &Stat| {
            let mut v = t.json();
            v["product"] = json!(p.id);
            v["title"] = json!(p.title);
            v
        };
        json!({
            "days": self.days, "from": day_key(self.from), "to": day_key(self.to),
            "totals": self.totals.json(),
            "listings": self.listings.iter().map(|(p, t)| row(p, t)).collect::<Vec<_>>(),
            "non_performing": self.idle.iter().map(|p| p.id.clone()).collect::<Vec<_>>(),
            "category": self.category,
            "compare": self.compare.as_ref().map(|(you, average, leader)| json!({
                "you": you.json(), "average": average.json(), "leader": leader.json()})),
            "daily": self.daily.as_ref().map(|(p, rows)| json!({
                "product": p.id,
                "days": rows.iter().map(|(d, t)| {
                    let mut v = t.json();
                    v["day"] = json!(day_key(*d));
                    v
                }).collect::<Vec<_>>()})),
        })
    }
}

// ---- how fast a store answers ---------------------------------------------------------
/// A line the site wrote for a store (a welcome, an auto-reply) is not an answer. The
/// messenger marks one `auto`; the field is read from the message as data so this holds
/// whether or not the messenger writes it.
fn automatic(m: &ChatMessage) -> bool {
    serde_json::to_value(m)
        .ok()
        .and_then(|v| v.get("auto").and_then(Value::as_bool))
        .unwrap_or(false)
}
fn first_from_buyer(c: &crate::Conversation) -> Option<&ChatMessage> {
    c.messages
        .values()
        .filter(|m| m.side == "buyer" && !m.recalled)
        .min_by_key(|m| (m.tick, &m.id))
}
fn first_answer<'a>(c: &'a crate::Conversation, first: &ChatMessage) -> Option<&'a ChatMessage> {
    c.messages
        .values()
        .filter(|m| {
            m.side == "supplier" && !m.recalled && (m.tick, &m.id) > (first.tick, &first.id)
        })
        .filter(|m| !automatic(m))
        .min_by_key(|m| (m.tick, &m.id))
}
/// Something a buyer sent that the store has not answered yet.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Waiting {
    /// `inquiry` or `message`.
    pub kind: &'static str,
    pub inquiry: String,
    pub conversation: String,
    pub buyer: String,
    pub product: String,
    pub title: String,
    pub qty: u64,
    pub unit: String,
    pub text: String,
    pub since: u64,
}
/// A store's response numbers over the last 30 days, and what waits for a first answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Responses {
    /// First inquiries and messages that have had their 24 hours.
    pub asked: u64,
    pub in_time: u64,
    pub answered: u64,
    pub wait_us: u64,
    pub waiting: Vec<Waiting>,
}
impl Responses {
    pub(crate) fn rate(&self) -> Option<String> {
        (self.asked > 0).then(|| format!("{}%", (self.in_time * 100 + self.asked / 2) / self.asked))
    }
    /// `3.5 h`: the average time to the first reply.
    pub(crate) fn time(&self) -> Option<String> {
        (self.answered > 0).then(|| {
            let tenths = (self.wait_us / self.answered * 10 + HOUR_US / 2) / HOUR_US;
            format!("{}.{} h", tenths / 10, tenths % 10)
        })
    }
}
pub(crate) fn responses(s: &ShopState, store: &Supplier, tick: u64) -> Responses {
    let mut out = Responses::default();
    let recent = |t0: u64| t0 + 30 * DAY_US >= tick;
    let count = |out: &mut Responses, t0: u64, reply: Option<u64>| {
        if !recent(t0) {
            return;
        }
        match reply {
            Some(at) => {
                let took = at.saturating_sub(t0);
                out.asked += 1;
                out.answered += 1;
                out.wait_us += took;
                out.in_time += u64::from(took <= DAY_US);
            }
            // Not yet late: it is not held against the store while it has time left.
            None if tick > t0 + DAY_US => out.asked += 1,
            None => {}
        }
    };
    let unquoted = |i: &&crate::Inquiry| {
        i.supplier == store.id && i.status != "Ordered" && !i.quotes.contains_key(&store.id)
    };
    let mut talked: BTreeSet<&str> = BTreeSet::new();
    for c in s.conversations.values().filter(|c| c.supplier == store.id) {
        talked.insert(c.buyer.as_str());
        let Some(first) = first_from_buyer(c) else {
            continue;
        };
        let answer = first_answer(c, first);
        count(&mut out, first.tick, answer.map(|m| m.tick));
        let has_inquiry = s
            .inquiries
            .values()
            .filter(unquoted)
            .any(|i| i.buyer == c.buyer);
        if answer.is_none() && !has_inquiry {
            out.waiting.push(Waiting {
                kind: "message",
                conversation: c.id.clone(),
                buyer: c.buyer.clone(),
                product: c.product.clone(),
                text: first.text.clone(),
                since: first.tick,
                ..Waiting::default()
            });
        }
    }
    for i in s.inquiries.values().filter(|i| i.supplier == store.id) {
        // An inquiry with no conversation behind it is answered by its quote.
        if !talked.contains(i.buyer.as_str()) {
            count(&mut out, i.tick, i.quotes.get(&store.id).map(|q| q.tick));
        }
        if unquoted(&i) {
            out.waiting.push(Waiting {
                kind: "inquiry",
                inquiry: i.id.clone(),
                buyer: i.buyer.clone(),
                product: i.product.clone(),
                title: i.title.clone(),
                qty: i.qty,
                unit: i.unit.clone(),
                text: i.text.clone(),
                since: i.tick,
                ..Waiting::default()
            });
        }
    }
    out.waiting.sort_by(|a, b| {
        a.since
            .cmp(&b.since)
            .then_with(|| a.inquiry.cmp(&b.inquiry))
    });
    out
}
/// What a buyer reads of how a store answers: its measured numbers once it has answered
/// anything in the last 30 days, the hours it stated until then.
pub(crate) fn response_words(s: &ShopState, store: &Supplier, tick: u64) -> String {
    let r = responses(s, store, tick);
    match (r.rate(), r.time()) {
        (Some(rate), Some(time)) => format!("Response rate {rate} · Response time {time}"),
        _ if store.response_hours > 0 => format!("Response time ≤{}h", store.response_hours),
        _ => "Response time not stated".to_owned(),
    }
}

// ---- quotations and the requests a store may bid on -----------------------------------
/// One quotation a store gave.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Quotation {
    pub what: String,
    pub buyer: String,
    pub price_cents: u64,
    pub tick: u64,
    /// `Open`, `Taken as an order`, `Lapsed` or `Lost to another store`.
    pub state: &'static str,
    pub inquiry: String,
    pub order: String,
    pub document: String,
    pub conversation: String,
}
pub(crate) fn quotations(s: &ShopState, store: &Supplier, tick: u64) -> Vec<Quotation> {
    let lapsed = |until: u64| until > 0 && tick >= until;
    let order_of = |inquiry: &str| {
        s.orders
            .values()
            .find(|o| !inquiry.is_empty() && o.inquiry == inquiry)
    };
    let mut out = Vec::new();
    let mut in_quotes: BTreeSet<&str> = BTreeSet::new();
    for i in s.inquiries.values() {
        let Some(q) = i.quotes.get(&store.id) else {
            continue;
        };
        if !q.document.is_empty() {
            in_quotes.insert(q.document.as_str());
        }
        let order = order_of(&i.id);
        let state = match order {
            Some(o) if o.supplier == store.id => "Taken as an order",
            Some(_) => "Lost to another store",
            None if i.status == "Ordered" => "Lost to another store",
            None if lapsed(q.valid_until) || i.closed > 0 || lapsed(i.expires) => "Lapsed",
            None => "Open",
        };
        out.push(Quotation {
            what: i.title.clone(),
            buyer: i.buyer.clone(),
            price_cents: q.price_cents,
            tick: q.tick,
            state,
            inquiry: i.id.clone(),
            order: order
                .filter(|o| o.supplier == store.id)
                .map(|o| o.id.clone())
                .unwrap_or_default(),
            document: q.document.clone(),
            conversation: String::new(),
        });
    }
    for d in s.documents.values() {
        if d.kind != "quotation" || d.supplier != store.id || in_quotes.contains(d.id.as_str()) {
            continue;
        }
        let taken = s.orders.get(&d.order).filter(|o| o.supplier == store.id);
        let elsewhere = order_of(&d.inquiry).is_some_and(|o| o.supplier != store.id);
        let state = if taken.is_some() {
            "Taken as an order"
        } else if elsewhere {
            "Lost to another store"
        } else if lapsed(d.valid_until) {
            "Lapsed"
        } else {
            "Open"
        };
        out.push(Quotation {
            what: match d.lines.first() {
                Some(line) if d.lines.len() == 1 => line.title.clone(),
                Some(line) => format!("{} and {} more", line.title, d.lines.len() - 1),
                None => d.id.clone(),
            },
            buyer: d.buyer.clone(),
            price_cents: d.total_cents(),
            tick: d.tick,
            state,
            inquiry: if s.inquiries.contains_key(&d.inquiry) {
                d.inquiry.clone()
            } else {
                String::new()
            },
            order: taken.map(|o| o.id.clone()).unwrap_or_default(),
            document: d.id.clone(),
            conversation: if s.conversations.contains_key(&d.conversation) {
                d.conversation.clone()
            } else {
                String::new()
            },
        });
    }
    out.sort_by(|a, b| b.tick.cmp(&a.tick).then_with(|| a.inquiry.cmp(&b.inquiry)));
    out
}
/// The requests for quotation open to every store that this actor's store may bid on,
/// newest first: the first hours of a request matter most.
pub(crate) fn open_requests<'a>(
    s: &'a ShopState,
    actor: &str,
    tick: u64,
    category: &str,
) -> Vec<&'a crate::Inquiry> {
    let mut v: Vec<&crate::Inquiry> = s
        .inquiries
        .values()
        .filter(|i| {
            i.supplier.is_empty()
                && i.buyer != actor
                && i.status != "Ordered"
                && i.closed == 0
                && (i.expires == 0 || tick < i.expires)
                && (category.is_empty() || i.category == category)
        })
        .collect();
    v.sort_by(|a, b| b.tick.cmp(&a.tick).then_with(|| a.id.cmp(&b.id)));
    v
}
fn request_json(i: &crate::Inquiry, store: &Supplier, tick: u64) -> Value {
    json!({
        "id": i.id, "title": i.title, "qty": i.qty, "unit": i.unit, "category": i.category,
        "destination": i.destination, "tick": i.tick, "age_us": tick.saturating_sub(i.tick),
        "slots_left": RFQ_SLOTS.saturating_sub(i.quotes.len() as u64),
        "quoted": i.quotes.contains_key(&store.id),
    })
}
fn notice_kind(kind: &str) -> &str {
    match kind {
        WARNING => "Warning",
        TAKEDOWN => "Listing removed",
        RESTRICTION => "Account restricted",
        SUSPENSION => "Account suspended",
        other => other,
    }
}
/// What a total of penalty points means for a store.
pub(crate) fn standing(points: u64) -> &'static str {
    match points {
        0 => "In good standing",
        1..NO_STARS_AT => "Points on record",
        NO_STARS_AT..CLOSE_AT => "No star rating is shown",
        _ => "The store is closed",
    }
}
fn notice_json(n: &crate::Notice, tick: u64) -> Value {
    json!({
        "id": n.id, "to": n.actor, "kind": n.kind, "reason": n.reason, "tick": n.tick,
        "listing": n.listing, "points": n.points,
        "counts": n.points > 0 && tick < n.tick + YEAR_US && n.appeal_state != "Upheld",
        "acknowledged": n.acknowledged, "appeal": n.appeal, "appeal_state": n.appeal_state,
        "appeal_until": n.tick + APPEAL_WINDOW,
    })
}
fn funds_json(s: &ShopState, store: &Supplier) -> Value {
    let payouts: Vec<Value> = s
        .orders
        .values()
        .filter(|o| o.supplier == store.id && !o.trade.payout.status.is_empty())
        .map(|o| {
            let p = &o.trade.payout;
            json!({"order": o.id, "amount_cents": p.amount_cents, "fee_cents": p.fee_cents,
                   "tick": p.tick, "reference": p.reference, "status": p.status})
        })
        .collect();
    json!({
        "bank": store.payout, "balance_cents": store.balance_cents,
        "payouts": payouts, "withdrawals": store.withdrawals,
    })
}
fn membership_json(store: &Supplier, tick: u64) -> Value {
    json!({
        "level": store.level(), "badge": store.badge(), "tier": store.membership.tier,
        "since": store.membership.since, "renews": store.membership.renews,
        "audit": store.membership.audit, "audit_at": store.membership.audit_at,
        "verified": store.verified, "quote_quota": store.quote_quota(),
        "quotes_used": store.quotes_used(tick), "showcases": store.showcase_max(),
        "prices_cents": {"gold": GOLD_FEE_CENTS, "gold-plus": GOLD_PLUS_FEE_CENTS},
    })
}
/// What the store's dashboard counts beyond its orders and messages.
pub(crate) fn summary_more(s: &ShopState, store: &Supplier, actor: &str, tick: u64) -> Value {
    let r = responses(s, store, tick);
    let notices = s.store_notices(store);
    json!({
        "awaiting_first_answer": r.waiting.len(),
        "response_rate": r.rate(), "response_time": r.time(),
        "quotations_open": quotations(s, store, tick).iter().filter(|q| q.state == "Open").count(),
        "rfq_open": open_requests(s, actor, tick, "").len(),
        "quote_quota": store.quote_quota(), "quotes_used": store.quotes_used(tick),
        "membership": store.level(),
        "notices": notices.len(),
        "notices_unacknowledged": notices.iter().filter(|n| n.acknowledged == 0).count(),
        "penalty_points": store.points, "closed": store.closed != 0,
        "balance_cents": store.balance_cents,
        "watching": store.watching.len(),
        "monitor_last": s.feed(store, "", "", "", 0).last().map_or(0, |e| e.n),
    })
}

// ---- the hooks ------------------------------------------------------------------------
/// What a `GET` of a page does to the state before the page is drawn (a listing shown
/// counts an impression, one opened a view). Reports whether the state changed.
pub(crate) fn observe(s: &mut ShopState, c: &ServiceContext, parts: &[&str], p: &Params) -> bool {
    let q = |k: &str| p.get(k).map_or("", String::as_str);
    let outside = |s: &ShopState, product: &Product| !s.runs(&c.actor, &product.supplier);
    let (shown, views): (Vec<String>, bool) = match parts {
        ["product-detail", file] => {
            let id = file.strip_suffix(".html").unwrap_or(file);
            match s.products.get(id) {
                Some(product) if product.listed() && outside(s, product) => {
                    (vec![product.id.clone()], true)
                }
                _ => return false,
            }
        }
        ["trade", "search"] => {
            let filter = q("f");
            (
                s.listed(q("SearchText"), q("c"))
                    .into_iter()
                    .filter(|x| match filter {
                        "local" => x.local,
                        "quick" => x.min_order() == 1,
                        _ => true,
                    })
                    .filter(|x| outside(s, x))
                    .map(|x| x.id.clone())
                    .collect(),
                false,
            )
        }
        ["supplier", id] => {
            if s.runs(&c.actor, id) {
                return false;
            }
            (
                s.products
                    .values()
                    .filter(|x| x.supplier == *id && x.listed())
                    .map(|x| x.id.clone())
                    .collect(),
                false,
            )
        }
        _ => return false,
    };
    if shown.is_empty() {
        return false;
    }
    let day = day_key(day_of(c.tick));
    for id in shown {
        let stat = s
            .stats
            .entry(id)
            .or_default()
            .entry(day.clone())
            .or_default();
        if views {
            stat.views += 1;
        } else {
            stat.impressions += 1;
        }
    }
    true
}
/// A `GET` that answers with data (`/api/seller/...`).
pub(crate) fn get(
    s: &ShopState,
    c: &ServiceContext,
    r: &HttpRequest,
    parts: &[&str],
) -> Option<Result<HttpResponse>> {
    let ["api", "seller", what @ ..] = parts else {
        return None;
    };
    if !matches!(
        what,
        ["analytics"]
            | ["inbox"]
            | ["quotations"]
            | ["rfq"]
            | ["store"]
            | ["membership"]
            | ["notices"]
            | ["funds"]
            | ["monitor"]
            | ["products"]
    ) {
        return None;
    }
    let Some(store) = s.store_of(&c.actor) else {
        return Some(web::error(404, "this account runs no store"));
    };
    let q = |k: &str| web::query(r, k).unwrap_or_default();
    let tick = c.tick;
    let answer = match what {
        ["analytics"] => analytics(s, store, tick, period(&q("days")), &q("product")).json(),
        ["inbox"] => {
            let r = responses(s, store, tick);
            json!({
                "response_rate": r.rate(), "response_time": r.time(),
                "first_contacts": r.asked, "answered_within_24h": r.in_time,
                "waiting": r.waiting.iter().map(|w| {
                    let mut v = json!(w);
                    v["waited_us"] = json!(tick.saturating_sub(w.since));
                    v
                }).collect::<Vec<_>>(),
            })
        }
        ["quotations"] => json!(quotations(s, store, tick)),
        ["rfq"] => json!({
            "quota": store.quote_quota(), "used": store.quotes_used(tick),
            "left": store.quote_quota().saturating_sub(store.quotes_used(tick)),
            "requests": open_requests(s, &c.actor, tick, &q("c")).iter()
                .map(|i| request_json(i, store, tick)).collect::<Vec<_>>(),
        }),
        ["store"] => json!({
            "page": store.page, "showcases": store.showcase_max(),
            "badge": store.badge(), "stars": store.star_level(),
        }),
        ["membership"] => membership_json(store, tick),
        ["notices"] => json!({
            "points": store.points, "standing": standing(store.points),
            "closed": store.closed,
            "notices": s.store_notices(store).iter().map(|n| notice_json(n, tick)).collect::<Vec<_>>(),
        }),
        ["funds"] => funds_json(s, store),
        ["monitor"] => {
            let since = q("since").parse::<u64>().unwrap_or(0);
            let events = s.feed(store, &q("store"), &q("kind"), &q("product"), since);
            json!({
                "last": events.last().map_or(since, |e| e.n),
                "watching": store.watching,
                "events": events,
            })
        }
        _ => json!(s
            .products
            .values()
            .filter(|p| p.supplier == store.id)
            .map(|p| {
                let mut v = json!(p);
                v["score"] = json!(score(s, p));
                v
            })
            .collect::<Vec<_>>()),
    };
    Some(HttpResponse::json(200, &answer))
}
/// A `POST` of this module: the record and the page a form goes on to.
pub(crate) fn post(
    s: &mut ShopState,
    c: &ServiceContext,
    _r: &HttpRequest,
    parts: &[&str],
    b: &Value,
    effects: &mut Vec<ServiceEffect>,
) -> Option<crate::wholesale::Posted> {
    let ["api", "seller", what @ ..] = parts else {
        return None;
    };
    let actor = c.actor.as_str();
    let tick = c.tick;
    let text = |k: &str| web::text(b, k);
    let to = |path: &str, pairs: &[(&str, &str)]| -> (String, Params) {
        (
            path.to_owned(),
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        )
    };
    let listing = |p: &Product| to(&format!("/seller/products/{}", p.id), &[]);
    // A closed store reads its notices and takes out its money, and nothing else.
    let closed = s.store_of(actor).is_some_and(|x| x.closed != 0);
    if closed && !matches!(what, ["notices", ..] | ["funds", ..]) {
        return Some(Err("this store is closed".into()));
    }
    Some(match what {
        ["products"] => s
            .create_listing(actor, b, tick)
            .map(|p| (json!(p), listing(&p))),
        ["products", id] => s
            .edit_listing(actor, id, b, tick)
            .map(|p| (json!(p), listing(&p))),
        ["products", id, "variants"] => s
            .set_variant(actor, id, "", false, b, tick)
            .map(|p| (json!(p), listing(&p))),
        ["products", id, "variants", sku] => s
            .set_variant(actor, id, sku, false, b, tick)
            .map(|p| (json!(p), listing(&p))),
        ["products", id, "variants", sku, "remove"] => s
            .set_variant(actor, id, sku, true, b, tick)
            .map(|p| (json!(p), listing(&p))),
        ["store"] => s
            .edit_store_page(actor, b)
            .map(|page| (json!(page), to("/seller/store", &[]))),
        ["store", "showcase"] => s
            .set_showcase(actor, &text("product"), &text("step"))
            .map(|page| (json!(page), to("/seller/store", &[]))),
        ["store", "groups"] => s
            .set_group(actor, &text("name"), &text("product"), &text("step"))
            .map(|page| (json!(page), to("/seller/store", &[]))),
        ["membership"] => s.want_membership(actor, &text("tier")).map(|id| {
            (
                json!({"store": id, "wanted": text("tier"),
                       "pay": format!("/payment/checkout?membership={id}")}),
                to("/payment/checkout", &[("membership", &id)]),
            )
        }),
        ["membership", "audit"] => s
            .request_audit(actor, tick, effects)
            .map(|m| (json!(m), to("/seller/membership", &[]))),
        ["notices", id, "acknowledge"] => s
            .acknowledge_notice(actor, id, tick)
            .map(|n| (json!(n), to("/seller/notices", &[]))),
        ["notices", id, "appeal"] => s
            .appeal_notice(actor, id, &text("text"), tick)
            .map(|n| (json!(n), to("/seller/notices", &[]))),
        ["funds", "bank"] => s
            .set_payout_bank(actor, &text("name"), &text("routing"), &text("number"))
            .map(|bank| (json!(bank), to("/seller/funds", &[]))),
        ["funds", "withdraw"] => s
            .withdraw(actor, tick, effects)
            .map(|w| (json!(w), to("/seller/funds", &[]))),
        ["watching"] => {
            let other = text("store");
            s.set_watching(actor, &other).map(|on| {
                let next = if text("from") == "supplier" {
                    to(&format!("/supplier/{other}"), &[])
                } else {
                    to("/seller/monitor", &[])
                };
                (json!({"store": other, "watching": on}), next)
            })
        }
        _ => return None,
    })
}
/// A payment of this module's arrived (`membership`): the store has the tier the amount
/// buys for a year from now.
pub(crate) fn settled(
    s: &mut ShopState,
    p: &crate::Payment,
    tick: u64,
    effects: &mut Vec<ServiceEffect>,
) {
    let Some(store) = s.suppliers.get_mut(&p.membership) else {
        return;
    };
    let m = &mut store.membership;
    m.tier = if p.amount_cents >= GOLD_PLUS_FEE_CENTS {
        GOLD_PLUS
    } else {
        GOLD
    }
    .to_owned();
    m.since = tick.max(1);
    m.renews = tick + YEAR_US;
    m.wanted.clear();
    effects.push(ServiceEffect::Schedule {
        delay_us: YEAR_US,
        token: format!("store:lapse:{}", p.membership),
        data: Value::Null,
    });
}
/// A timer of this module (`store:lapse:<store>`, `store:audit:<store>`) or the bank's
/// answer to a withdrawal (`store:withdrawn:<store>:<n>`). Returns what to schedule next.
pub(crate) fn on_timer(
    s: &mut ShopState,
    token: &str,
    result: &ServiceEffectResult,
    tick: u64,
) -> Vec<ServiceEffect> {
    let parts: Vec<&str> = token.split(':').collect();
    match parts.as_slice() {
        ["store", "audit", id] => {
            s.upkeep(tick);
            // A check that was just scheduled has its visit ahead of it.
            match s.suppliers.get(*id).map(|x| &x.membership) {
                Some(m) if m.audit == "Scheduled" && m.audit_at > tick => {
                    vec![ServiceEffect::Schedule {
                        delay_us: m.audit_at - tick,
                        token: token.to_owned(),
                        data: Value::Null,
                    }]
                }
                _ => Vec::new(),
            }
        }
        ["store", "withdrawn", id, n] => {
            let (ok, body) = match result {
                ServiceEffectResult::Http { result: Ok(r) } => (
                    (200..300).contains(&r.status),
                    serde_json::from_slice::<Value>(&r.body).unwrap_or(Value::Null),
                ),
                _ => (false, Value::Null),
            };
            let Some(store) = s.suppliers.get_mut(*id) else {
                return Vec::new();
            };
            let found = n
                .parse::<usize>()
                .ok()
                .and_then(|n| store.withdrawals.get_mut(n))
                .filter(|w| w.status == "Sent" && w.reference.is_empty());
            if let Some(w) = found {
                if ok {
                    w.reference = web::text(&body["entry"], "trace");
                } else {
                    // The bank refused the entry: the amount is the store's again.
                    w.status = "Returned".into();
                    store.balance_cents += w.amount_cents;
                }
            }
            Vec::new()
        }
        // `store:lapse:<store>`: the clock's own work, which the caller's `watch` does.
        _ => Vec::new(),
    }
}

// ---- the pages ------------------------------------------------------------------------
const NAV: &[(&str, &str, &str)] = &[
    ("home", "/seller", "Store home"),
    ("products", "/seller/products", "Listings"),
    ("analytics", "/seller/analytics", "Analytics"),
    ("inquiries", "/seller/inquiries", "Inquiry inbox"),
    ("requests", "/seller/requests", "Requests and quotes"),
    ("quotations", "/seller/quotations", "Quotations"),
    ("rfq", "/seller/rfq", "RFQ market"),
    ("store", "/seller/store", "Store page"),
    ("membership", "/seller/membership", "Membership"),
    ("notices", "/seller/notices", "Policy notices"),
    ("funds", "/seller/funds", "Funds"),
    ("monitor", "/seller/monitor", "Monitor"),
];
/// A page of this module, or `None` for a path that is not its.
pub(crate) fn page(view: &WView, parts: &[&str]) -> Option<Result<HttpResponse>> {
    let ["seller", what] = parts else {
        return None;
    };
    if *what == "requests" || !NAV.iter().skip(2).any(|(id, ..)| id == what) {
        return None;
    }
    let Some(store) = view.store else {
        return Some(web::error(404, "this account runs no store"));
    };
    // A closed store still reads its notices and takes out its money.
    if !matches!(*what, "notices" | "funds") {
        if let Some(closed) = view.closure() {
            return Some(closed);
        }
    }
    Some(match *what {
        "analytics" => view.analytics(store),
        "inquiries" => view.inbox(store),
        "quotations" => view.quotations(store),
        "rfq" => view.rfq_market(store),
        "store" => view.store_editor(store),
        "membership" => view.membership(store),
        "notices" => view.notices(store),
        "funds" => view.funds(store),
        _ => view.monitor(store),
    })
}
fn lead(text: impl Into<String>) -> Html {
    el("h1").id("lead").class("lead").text(text)
}
fn cell(id: String, text: impl Into<String>) -> Html {
    span("c n").id(id).text(text)
}
fn head(first: &str, rest: &[&str]) -> Html {
    div("tr head")
        .child(span("c wide").text(first))
        .each(rest.iter(), |t| span("c n").text(*t))
}
fn plural(n: u64, unit: &str) -> String {
    format!("{} {unit}{}", thousands(n), if n == 1 { "" } else { "s" })
}

impl WView<'_> {
    /// The store's own menu, on every page of the store.
    pub(crate) fn store_nav(&self) -> Html {
        el("nav")
            .id("store-nav")
            .class("store-nav")
            .attr("aria-label", "Store")
            .each(NAV.iter(), |(id, url, text)| {
                self.lnk(&format!("sn-{id}"), url, *text)
            })
    }
    /// A page of the store: the account menu, the store's menu, the page.
    pub(crate) fn store_desk(&self, title: &str, mut body: Vec<Html>) -> Result<HttpResponse> {
        body.insert(0, self.store_nav());
        self.desk(title, "seller", body)
    }
    /// What a member of a closed store reads in place of the store's pages.
    pub(crate) fn closure(&self) -> Option<Result<HttpResponse>> {
        let store = self.store.filter(|s| s.closed != 0)?;
        Some(self.desk(
            "Store closed",
            "seller",
            vec![
                lead("Your store is closed"),
                el("p").id("closure").class("status").text(format!(
                    "{} was closed on {} at {} penalty points. Its listings are off sale and \
                     it takes no new orders.",
                    store.name,
                    date(store.closed),
                    store.points
                )),
                el("p").class("sub-lead").text(
                    "You can still read the notices, appeal one within 3 days of its date, \
                     and withdraw what the site holds for the store.",
                ),
                self.lnk("to-notices", "/seller/notices", "Read the policy notices")
                    .class("btn solid"),
                self.lnk("to-funds", "/seller/funds", "Go to the store's funds")
                    .class("btn"),
            ],
        ))
    }
    fn stat_cells(id: &str, t: &Stat) -> Vec<Html> {
        vec![
            cell(format!("{id}-imp"), thousands(t.impressions)),
            cell(format!("{id}-views"), thousands(t.views)),
            cell(format!("{id}-ctr"), percent(t.views, t.impressions)),
            cell(format!("{id}-inq"), thousands(t.inquiries)),
            cell(format!("{id}-inqrate"), percent(t.inquiries, t.views)),
            cell(format!("{id}-orders"), thousands(t.orders)),
            cell(format!("{id}-conv"), percent(t.orders, t.views)),
            cell(format!("{id}-rev"), money(t.revenue_cents)),
        ]
    }
    fn analytics(&self, store: &Supplier) -> Result<HttpResponse> {
        const COLUMNS: &[&str] = &[
            "Impressions",
            "Clicks",
            "CTR",
            "Inquiries",
            "Inquiry rate",
            "Orders",
            "Conversion",
            "Revenue",
        ];
        let days = period(self.q("days"));
        let a = analytics(self.s, store, self.tick, days, self.q("product"));
        let address = |days: u64, product: &str| {
            let days = days.to_string();
            let mut pairs = vec![("days", days.as_str())];
            if !product.is_empty() {
                pairs.push(("product", product));
            }
            href("/seller/analytics", &pairs)
        };
        let chosen = a.daily.as_ref().map_or("", |(p, _)| p.id.as_str());
        let t = &a.totals;
        let fact = |id: &str, name: &str, value: String| {
            span("fact")
                .id(format!("tot-{id}"))
                .text(format!("{name} {value}"))
        };
        let mut body = vec![
            lead("Analytics"),
            el("p").id("period").class("sub-lead").text(format!(
                "{} to {} · the last {} days",
                day_key(a.from),
                day_key(a.to),
                a.days
            )),
            spaced(
                div("tabs").id("days"),
                [7u64, 30, 90].map(|d| {
                    self.lnk(
                        &format!("days-{d}"),
                        &address(d, chosen),
                        format!("Last {d} days"),
                    )
                    .class("tab")
                    .when(d == days, |n| n.class("on"))
                }),
            ),
            spaced(
                div("facts").id("totals"),
                [
                    fact("impressions", "Impressions", thousands(t.impressions)),
                    fact("views", "Clicks", thousands(t.views)),
                    fact("ctr", "Click-through rate", percent(t.views, t.impressions)),
                    fact("inquiries", "Inquiries", thousands(t.inquiries)),
                    fact("inqrate", "Inquiry rate", percent(t.inquiries, t.views)),
                    fact("orders", "Orders", thousands(t.orders)),
                    fact("conv", "Conversion", percent(t.orders, t.views)),
                    fact("revenue", "Revenue", money(t.revenue_cents)),
                ],
            ),
            el("h2").text("By listing"),
            div("table wide-table")
                .id("by-listing")
                .child(head("Listing", COLUMNS))
                .each(a.listings.iter(), |(p, t)| {
                    let id = format!("an-{}", p.id);
                    div("tr")
                        .child(if p.id == chosen {
                            span("c wide").id(format!("{id}-t")).text(p.title.as_str())
                        } else {
                            self.lnk(
                                &format!("{id}-days"),
                                &address(days, &p.id),
                                p.title.as_str(),
                            )
                            .class("c wide")
                        })
                        .children(Self::stat_cells(&id, t))
                }),
        ];
        if let Some((p, rows)) = &a.daily {
            body.push(
                el("h2")
                    .id("daily-title")
                    .text(format!("{}, day by day", p.title)),
            );
            body.push(
                self.lnk("daily-close", &address(days, ""), "Show every listing")
                    .class("btn"),
            );
            body.push(
                div("table wide-table")
                    .id("daily")
                    .child(head("Day", COLUMNS))
                    .each(rows.iter(), |(d, t)| {
                        let key = day_key(*d);
                        let id = format!("day-{key}");
                        div("tr")
                            .child(span("c wide").id(format!("{id}-d")).text(key))
                            .children(Self::stat_cells(&id, t))
                    }),
            );
        }
        body.push(el("h2").text("Non-performing products"));
        if a.idle.is_empty() {
            body.push(el("p").id("np-none").class("empty").text(format!(
                "Every listing on sale was opened or ordered in the last {days} days."
            )));
        } else {
            body.push(el("p").class("fine").text(format!(
                "On sale, and not opened or ordered once in the last {days} days."
            )));
            body.push(el("ul").class("events").each(a.idle.iter(), |p| {
                el("li").child(self.lnk(
                    &format!("np-{}", p.id),
                    &format!("/seller/products/{}", p.id),
                    p.title.as_str(),
                ))
            }));
        }
        body.push(el("h2").id("cmp-title").text(format!(
            "Your store in {}",
            self.category_title(&a.category)
        )));
        match &a.compare {
            None => body.push(
                el("p")
                    .id("cmp-none")
                    .class("empty")
                    .text("No other store lists in this category."),
            ),
            Some((you, average, leader)) => body.push(
                div("table")
                    .id("compare")
                    .child(head("", &["Clicks", "Inquiries", "Orders", "Revenue"]))
                    .each(
                        [
                            ("you", "Your store", you),
                            ("average", "Category average", average),
                            ("leader", "Category leader", leader),
                        ],
                        |(key, name, t)| {
                            let id = format!("cmp-{key}");
                            div("tr")
                                .child(span("c wide").text(name))
                                .child(cell(format!("{id}-views"), thousands(t.views)))
                                .child(cell(format!("{id}-inq"), thousands(t.inquiries)))
                                .child(cell(format!("{id}-orders"), thousands(t.orders)))
                                .child(cell(format!("{id}-rev"), money(t.revenue_cents)))
                        },
                    ),
            ),
        }
        self.store_desk("Analytics", body)
    }
    fn inbox(&self, store: &Supplier) -> Result<HttpResponse> {
        let s = self.s;
        let r = responses(s, store, self.tick);
        let mut body = vec![
            lead("Inquiry inbox"),
            el("p")
                .id("response-rate")
                .class("sub-lead")
                .text(match r.rate() {
                    Some(rate) => format!(
                        "Response rate: {rate} ({} of {} first inquiries and messages of the \
                         last 30 days answered within 24 hours)",
                        r.in_time, r.asked
                    ),
                    None => {
                        "Response rate: no first inquiry or message in the last 30 days".to_owned()
                    }
                }),
            el("p")
                .id("response-time")
                .class("sub-lead")
                .text(match r.time() {
                    Some(time) => format!("Average response time: {time} to the first reply"),
                    None => {
                        "Average response time: nothing answered in the last 30 days".to_owned()
                    }
                }),
            el("h2")
                .id("waiting-n")
                .text(format!("{} waiting for a first answer", r.waiting.len())),
        ];
        if r.waiting.is_empty() {
            body.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("Nothing waits for a first answer."),
            );
        }
        for w in &r.waiting {
            let wait = format!("Waiting {}", waited(self.tick.saturating_sub(w.since)));
            let from = format!("From {} · {}", s.person(&w.buyer), date(w.since));
            body.push(if w.kind == "inquiry" {
                let id = format!("inq-{}", w.inquiry);
                spaced(
                    self.a(&id, &format!("/rfq/{}", w.inquiry)).class("order"),
                    [
                        span("num").id(format!("{id}-t")).text(w.title.as_str()),
                        span("with").id(format!("{id}-from")).text(from),
                        span("qty").id(format!("{id}-qty")).text(format!(
                            "{} {}{}",
                            thousands(w.qty),
                            w.unit,
                            if w.qty == 1 { "" } else { "s" }
                        )),
                        span("status").id(format!("{id}-wait")).text(wait),
                    ],
                )
            } else {
                let id = format!("wait-{}", w.conversation);
                spaced(
                    self.a(
                        &id,
                        &href("/message/messenger.htm", &[("c", w.conversation.as_str())]),
                    )
                    .class("order"),
                    [
                        span("with").id(format!("{id}-from")).text(from),
                        span("num").id(format!("{id}-text")).text(w.text.as_str()),
                        span("status").id(format!("{id}-wait")).text(wait),
                    ],
                )
            });
        }
        self.store_desk("Inquiry inbox", body)
    }
    fn quotations(&self, store: &Supplier) -> Result<HttpResponse> {
        let list = quotations(self.s, store, self.tick);
        let mut body = vec![lead(format!(
            "{} quotation{}",
            list.len(),
            if list.len() == 1 { "" } else { "s" }
        ))];
        if list.is_empty() {
            body.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("This store has given no quotation yet."),
            );
        }
        for (n, q) in list.iter().enumerate() {
            let id = format!("qt-{n}");
            body.push(
                div("quote")
                    .child(span("name").id(format!("{id}-what")).text(q.what.as_str()))
                    .child(span("").id(format!("{id}-buyer")).text(format!(
                        "To {} · {}",
                        self.s.person(&q.buyer),
                        date(q.tick)
                    )))
                    .text(" ")
                    .child(
                        span("price")
                            .id(format!("{id}-price"))
                            .text(money(q.price_cents)),
                    )
                    .text(" ")
                    .child(span("status").id(format!("{id}-state")).text(q.state))
                    .when(!q.inquiry.is_empty(), |d| {
                        d.text(" ").child(self.lnk(
                            &format!("{id}-rfq"),
                            &format!("/rfq/{}", q.inquiry),
                            format!("Request {}", q.inquiry),
                        ))
                    })
                    .when(!q.order.is_empty(), |d| {
                        d.text(" ").child(self.lnk(
                            &format!("{id}-order"),
                            &format!("/order/{}", q.order),
                            format!("Order {}", q.order),
                        ))
                    })
                    .when(self.s.documents.contains_key(&q.document), |d| {
                        d.text(" ").child(self.lnk(
                            &format!("{id}-doc"),
                            &format!("/doc/{}", q.document),
                            format!("Quotation {}", q.document),
                        ))
                    })
                    .when(!q.conversation.is_empty(), |d| {
                        d.text(" ").child(self.lnk(
                            &format!("{id}-chat"),
                            &href("/message/messenger.htm", &[("c", q.conversation.as_str())]),
                            format!("Conversation about {}", q.document),
                        ))
                    }),
            );
        }
        self.store_desk("Quotations", body)
    }
    fn rfq_market(&self, store: &Supplier) -> Result<HttpResponse> {
        let s = self.s;
        let category = self.q("c");
        let all = open_requests(s, self.actor, self.tick, "");
        let list: Vec<&&crate::Inquiry> = all
            .iter()
            .filter(|i| category.is_empty() || i.category == category)
            .collect();
        let (quota, used) = (store.quote_quota(), store.quotes_used(self.tick));
        let filed: BTreeSet<&str> = all
            .iter()
            .map(|i| i.category.as_str())
            .filter(|c| !c.is_empty())
            .collect();
        let mut body = vec![
            lead("RFQ market"),
            el("p").id("quota").class("sub-lead").text(format!(
                "Quotes this month: {used} of {quota} used, {} left ({})",
                quota.saturating_sub(used),
                match store.badge() {
                    "" => "no membership",
                    badge => badge,
                }
            )),
            spaced(
                div("tabs").id("rfq-cats"),
                std::iter::once(
                    self.lnk("rc-all", "/seller/rfq", "All categories")
                        .class("tab")
                        .when(category.is_empty(), |n| n.class("on")),
                )
                .chain(filed.iter().map(|c| {
                    self.lnk(
                        &format!("rc-{c}"),
                        &href("/seller/rfq", &[("c", c)]),
                        self.category_title(c),
                    )
                    .class("tab")
                    .when(*c == category, |n| n.class("on"))
                })),
            ),
        ];
        if list.is_empty() {
            body.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("No request for quotation is open now."),
            );
        }
        for i in list {
            let id = format!("inq-{}", i.id);
            let left = RFQ_SLOTS.saturating_sub(i.quotes.len() as u64);
            body.push(spaced(
                self.a(&id, &format!("/rfq/{}", i.id)).class("order"),
                [
                    span("num").id(format!("{id}-t")).text(i.title.as_str()),
                    span("with").id(format!("{id}-from")).text(format!(
                        "From {} · {}",
                        s.person(&i.buyer),
                        date(i.tick)
                    )),
                    span("qty").id(format!("{id}-qty")).text(format!(
                        "{} {}{}",
                        thousands(i.qty),
                        i.unit,
                        if i.qty == 1 { "" } else { "s" }
                    )),
                    if i.destination.is_empty() {
                        empty()
                    } else {
                        span("with")
                            .id(format!("{id}-dest"))
                            .text(format!("Ship to {}", i.destination))
                    },
                    span("with")
                        .id(format!("{id}-slots"))
                        .text(format!("{left} of {RFQ_SLOTS} quote slots left")),
                    span("with").id(format!("{id}-age")).text(format!(
                        "Posted {} ago",
                        waited(self.tick.saturating_sub(i.tick))
                    )),
                    if i.quotes.contains_key(&store.id) {
                        span("status").id(format!("{id}-mine")).text("You quoted")
                    } else {
                        empty()
                    },
                ],
            ));
        }
        self.store_desk("RFQ market", body)
    }
    fn store_editor(&self, store: &Supplier) -> Result<HttpResponse> {
        let page = &store.page;
        let mine: Vec<&Product> = self
            .s
            .products
            .values()
            .filter(|p| p.supplier == store.id && p.listed())
            .collect();
        let most = store.showcase_max();
        let room = page.showcase.len() < most;
        let title_of = |id: &str| {
            self.s
                .products
                .get(id)
                .map_or_else(|| id.to_owned(), |p| p.title.clone())
        };
        let step = |form_id: String, product: &str, step: &str, text: String| {
            self.act(
                &form_id,
                "/api/seller/store/showcase",
                &[("product", product), ("step", step)],
                &text,
            )
        };
        let mut body = vec![
            lead("Store page"),
            self.lnk(
                "store-public",
                &format!("/supplier/{}", store.id),
                "View the store as buyers see it",
            )
            .class("btn"),
            form("page", "/api/seller/store", "post")
                .class("stack")
                .child(label("page-banner", "Banner line"))
                .child(text_input("page-banner", "banner", &page.banner))
                .child(label("page-intro", "Introduction"))
                .child(text_input("page-intro", "intro", &page.intro))
                .child(button("page-go", "Save store page").class("primary")),
            el("h2").text("Showcase"),
            el("p").id("showcase-n").class("fine").text(format!(
                "{} of {most} showcases used. Showcased listings come first on the store's page.",
                page.showcase.len()
            )),
        ];
        for (n, id) in page.showcase.iter().enumerate() {
            let title = title_of(id);
            body.push(
                div("quote")
                    .child(
                        span("name")
                            .id(format!("sc-{id}"))
                            .text(format!("{}. {title}", n + 1)),
                    )
                    .when(n > 0, |d| {
                        d.child(step(
                            format!("first-{id}"),
                            id,
                            "first",
                            format!("Put {title} first"),
                        ))
                    })
                    .child(step(
                        format!("unshow-{id}"),
                        id,
                        "remove",
                        format!("Remove {title} from the showcase"),
                    )),
            );
        }
        for p in mine.iter().filter(|p| !page.showcase.contains(&p.id)) {
            if room {
                body.push(step(
                    format!("show-{}", p.id),
                    &p.id,
                    "add",
                    format!("Showcase {}", p.title),
                ));
            }
        }
        body.push(el("h2").text("Product groups"));
        if page.groups.is_empty() {
            body.push(
                el("p")
                    .id("groups-empty")
                    .class("empty")
                    .text("This store has no product group yet."),
            );
        }
        for (n, (name, members)) in page.groups.iter().enumerate() {
            body.push(
                div("quote")
                    .child(span("name").id(format!("grp-{n}-name")).text(name.as_str()))
                    .each(members.iter(), |id| {
                        self.act(
                            &format!("ungrp-{n}-{id}"),
                            "/api/seller/store/groups",
                            &[("name", name), ("product", id), ("step", "remove")],
                            &format!("Remove {} from {name}", title_of(id)),
                        )
                    })
                    .child(self.act(
                        &format!("delgrp-{n}"),
                        "/api/seller/store/groups",
                        &[("name", name), ("step", "delete")],
                        &format!("Delete the group {name}"),
                    )),
            );
        }
        body.push(
            form("group", "/api/seller/store/groups", "post")
                .class("stack")
                .child(hidden("step", "add"))
                .child(label("group-name", "Group name"))
                .child(text_input("group-name", "name", ""))
                .child(label("group-product", "Listing to add (its id)"))
                .child(text_input("group-product", "product", ""))
                .child(button("group-go", "Add to group").class("primary")),
        );
        body.push(el("p").id("listing-ids").class("fine").text(format!(
            "Listings on sale: {}",
            mine.iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )));
        self.store_desk("Store page", body)
    }
    fn membership(&self, store: &Supplier) -> Result<HttpResponse> {
        let m = &store.membership;
        let tier = m.tier.as_str();
        let buy = |id: &str, tier: &str, text: &str| {
            self.act(id, "/api/seller/membership", &[("tier", tier)], text)
        };
        let row = |key: &str, price: String, gives: &str| {
            let id = format!("mt-{key}");
            div("tr")
                .child(span("c wide").id(format!("{id}-name")).text(tier_name(key)))
                .child(cell(format!("{id}-price"), price))
                .child(cell(
                    format!("{id}-quota"),
                    format!("{} quotes a month", tier_quota(key)),
                ))
                .child(cell(
                    format!("{id}-showcase"),
                    format!("{} showcases", tier_showcases(key)),
                ))
                .child(span("c wide fine").text(gives))
        };
        let mut body = vec![
            lead("Membership"),
            el("p").id("tier").class("status").text(if tier.is_empty() {
                match store.badge() {
                    "" => "No membership".to_owned(),
                    badge => badge.to_owned(),
                }
            } else {
                format!(
                    "{}, since {}, until {}",
                    store.badge(),
                    date(m.since),
                    date(m.renews)
                )
            }),
            el("p").id("quota").class("sub-lead").text(format!(
                "This store may send {} quotes a month on requests for quotation and showcase \
                 {} listings.",
                store.quote_quota(),
                store.showcase_max()
            )),
            div("table wide-table")
                .id("tiers")
                .child(
                    div("tr")
                        .child(span("c wide").id("mt-none-name").text("No membership"))
                        .child(cell("mt-none-price".into(), "Free"))
                        .child(cell(
                            "mt-none-quota".into(),
                            format!("{} quotes a month", tier_quota("")),
                        ))
                        .child(cell(
                            "mt-none-showcase".into(),
                            format!("{} showcases", tier_showcases("")),
                        ))
                        .child(span("c wide fine").text("List products and answer buyers.")),
                )
                .child(row(
                    GOLD,
                    format!("{} a year", money(GOLD_FEE_CENTS)),
                    "The Gold Supplier badge on the store's page and cards.",
                ))
                .child(row(
                    GOLD_PLUS,
                    format!("{} a year", money(GOLD_PLUS_FEE_CENTS)),
                    "The Gold Supplier Plus badge and twice the quotes.",
                ))
                .child(row(
                    "verified",
                    "With a membership".into(),
                    "The Verified Supplier tag, after an on-site check by a third party.",
                )),
            el("p").id("prices-note").class("fine").text(
                "The prices on this page are invented for this simulation: the real site \
                 does not publish its membership prices.",
            ),
        ];
        if tier.is_empty() {
            body.push(buy("buy-gold", GOLD, "Buy Gold Supplier for a year"));
        }
        if tier != GOLD_PLUS {
            body.push(buy(
                "buy-gold-plus",
                GOLD_PLUS,
                if tier == GOLD {
                    "Upgrade to Gold Supplier Plus for a year"
                } else {
                    "Buy Gold Supplier Plus for a year"
                },
            ));
        }
        body.push(el("h2").text("Verified Supplier"));
        body.push(
            el("p")
                .id("audit")
                .class("sub-lead")
                .text(match m.audit.as_str() {
                    "Requested" => format!(
                        "On-site check requested. It will be scheduled by {}.",
                        date(m.audit_at)
                    ),
                    "Scheduled" => format!("On-site check scheduled for {}.", date(m.audit_at)),
                    "Passed" => format!("On-site check passed on {}.", date(m.audit_at)),
                    "Failed" => {
                        "The on-site check did not pass. The store may ask for another.".to_owned()
                    }
                    _ if store.verified => "This store is a Verified Supplier.".to_owned(),
                    _ if tier.is_empty() => {
                        "A store with a membership may ask for the on-site check.".to_owned()
                    }
                    _ => "A third party visits the factory and checks what the store says \
                          of itself."
                        .to_owned(),
                }),
        );
        if !store.verified
            && !tier.is_empty()
            && !matches!(m.audit.as_str(), "Requested" | "Scheduled")
        {
            body.push(self.act(
                "audit-request",
                "/api/seller/membership/audit",
                &[],
                "Request the on-site check",
            ));
        }
        self.store_desk("Membership", body)
    }
    fn notices(&self, store: &Supplier) -> Result<HttpResponse> {
        let list = self.s.store_notices(store);
        let mut body = vec![
            lead("Policy notices"),
            el("p")
                .id("points")
                .class("status")
                .text(format!("Penalty points: {}", store.points)),
            el("p")
                .id("standing")
                .class("sub-lead")
                .text(standing(store.points)),
            el("ul").class("events").each(
                [
                    "Points count for 12 months from the notice's date.".to_owned(),
                    format!("At {NO_STARS_AT} points the store's star rating is not shown."),
                    format!(
                        "At {CLOSE_AT} points the store is closed and its listings come off sale."
                    ),
                    "A notice can be appealed within 3 days of its date; an appeal that is \
                     upheld removes its points."
                        .to_owned(),
                ]
                .into_iter()
                .enumerate(),
                |(n, text)| el("li").child(span("").id(format!("th-{n}")).text(text)),
            ),
        ];
        if list.is_empty() {
            body.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("The platform has sent this store no notice."),
            );
        }
        for n in list {
            let id = format!("nt-{}", n.id);
            let can_appeal = n.appeal_state.is_empty() && self.tick <= n.tick + APPEAL_WINDOW;
            body.push(
                div("quote")
                    .child(
                        span("name")
                            .id(format!("{id}-kind"))
                            .text(notice_kind(&n.kind)),
                    )
                    .child(span("").id(format!("{id}-reason")).text(n.reason.as_str()))
                    .text(" ")
                    .child(span("fine").id(format!("{id}-when")).text(format!(
                        "{} · to {}{}",
                        stamp(n.tick),
                        self.s.person(&n.actor),
                        if n.listing.is_empty() {
                            String::new()
                        } else {
                            format!(" · listing {}", n.listing)
                        }
                    )))
                    .text(" ")
                    .child(span("price").id(format!("{id}-points")).text(
                        if n.appeal_state == "Upheld" {
                            format!("{} removed", plural(n.points, "point"))
                        } else if n.points > 0 && self.tick >= n.tick + YEAR_US {
                            format!("{} lapsed", plural(n.points, "point"))
                        } else {
                            plural(n.points, "point")
                        },
                    ))
                    .text(" ")
                    .child(
                        span("status")
                            .id(format!("{id}-ack"))
                            .text(if n.acknowledged > 0 {
                                format!("Acknowledged {}", date(n.acknowledged))
                            } else {
                                "Not acknowledged".to_owned()
                            }),
                    )
                    .when(!n.appeal_state.is_empty(), |d| {
                        d.text(" ")
                            .child(span("fine").id(format!("{id}-appeal")).text(format!(
                                "{}: {}",
                                match n.appeal_state.as_str() {
                                    "Upheld" => "Appeal upheld",
                                    "Rejected" => "Appeal rejected, the points stay",
                                    _ => "Appeal submitted, waiting for the platform's answer",
                                },
                                n.appeal
                            )))
                    })
                    .when(n.acknowledged == 0, |d| {
                        d.child(self.act(
                            &format!("ack-{}", n.id),
                            &format!("/api/seller/notices/{}/acknowledge", n.id),
                            &[],
                            &format!("Acknowledge notice {}", n.id),
                        ))
                    })
                    .when(can_appeal, |d| {
                        let field = format!("appeal-{}-text", n.id);
                        d.child(
                            form(
                                &format!("appeal-{}", n.id),
                                format!("/api/seller/notices/{}/appeal", n.id),
                                "post",
                            )
                            .class("stack")
                            .child(label(
                                &field,
                                format!(
                                    "Why notice {} is wrong (until {})",
                                    n.id,
                                    date(n.tick + APPEAL_WINDOW)
                                ),
                            ))
                            .child(text_input(&field, "text", ""))
                            .child(
                                button(
                                    &format!("appeal-{}-go", n.id),
                                    format!("Appeal notice {}", n.id),
                                )
                                .class("primary"),
                            ),
                        )
                    }),
            );
        }
        if store.closed != 0 {
            // A closed store has no menu to its other pages.
            body.insert(
                0,
                el("p").id("closure").class("status").text(format!(
                    "{} was closed on {}.",
                    store.name,
                    date(store.closed)
                )),
            );
            body.push(self.lnk("to-funds", "/seller/funds", "Go to the store's funds"));
            return self.desk("Policy notices", "seller", body);
        }
        self.store_desk("Policy notices", body)
    }
    fn funds(&self, store: &Supplier) -> Result<HttpResponse> {
        let s = self.s;
        let bank = &store.payout;
        let named = !bank.number.is_empty() && !bank.routing.is_empty();
        let mut body = vec![
            lead("Funds"),
            el("p").id("balance").class("status").text(format!(
                "Held for your store: {}",
                money(store.balance_cents)
            )),
        ];
        if store.balance_cents > 0 && named && !s.rails.bank.host.is_empty() {
            body.push(self.act(
                "withdraw",
                "/api/seller/funds/withdraw",
                &[],
                "Withdraw to my bank account",
            ));
        } else {
            body.push(el("p").id("withdraw-note").class("fine").text(
                if store.balance_cents == 0 {
                    "There is nothing to withdraw. An order's payout goes straight to the \
                     bank account below; the site holds it only when no account is named \
                     or the bank refuses it."
                } else if !named {
                    "Name a bank account below to withdraw the balance."
                } else {
                    "Withdrawals cannot be sent now."
                },
            ));
        }
        body.push(el("h2").text("Bank account for payouts"));
        body.push(
            form("bank", "/api/seller/funds/bank", "post")
                .class("stack")
                .child(label("bank-name", "Account holder"))
                .child(text_input("bank-name", "name", &bank.name))
                .child(label("bank-routing", "Routing number (9 digits)"))
                .child(
                    text_input("bank-routing", "routing", &bank.routing)
                        .attr("inputmode", "numeric"),
                )
                .child(label("bank-number", "Account number"))
                .child(
                    text_input("bank-number", "number", &bank.number).attr("inputmode", "numeric"),
                )
                .child(button("bank-go", "Save bank account").class("primary")),
        );
        body.push(el("h2").text("Payouts by order"));
        let paid: Vec<&crate::Order> = s
            .trade_orders(self.actor, true)
            .into_iter()
            .filter(|o| !o.trade.payout.status.is_empty())
            .collect();
        if paid.is_empty() {
            body.push(
                el("p")
                    .id("payouts-empty")
                    .class("empty")
                    .text("No order has been paid out yet."),
            );
        } else {
            body.push(
                div("table wide-table")
                    .id("payouts")
                    .child(head(
                        "Order",
                        &["Amount", "Service fee", "Date", "Reference", "State"],
                    ))
                    .each(paid, |o| {
                        let p = &o.trade.payout;
                        let id = format!("po-{}", o.id);
                        div("tr")
                            .child(
                                self.lnk(
                                    &format!("{id}-order"),
                                    &format!("/order/{}", o.id),
                                    format!("Order {}", o.id),
                                )
                                .class("c wide"),
                            )
                            .child(cell(format!("{id}-amount"), money(p.amount_cents)))
                            .child(cell(format!("{id}-fee"), money(p.fee_cents)))
                            .child(cell(format!("{id}-when"), date(p.tick)))
                            .child(cell(
                                format!("{id}-ref"),
                                if p.reference.is_empty() {
                                    "-"
                                } else {
                                    p.reference.as_str()
                                },
                            ))
                            .child(cell(
                                format!("{id}-state"),
                                if p.status == "Held" {
                                    "Held by the site"
                                } else {
                                    "Sent to the bank"
                                },
                            ))
                    }),
            );
        }
        if !store.withdrawals.is_empty() {
            body.push(el("h2").text("Withdrawals"));
            body.push(
                div("table")
                    .id("withdrawals")
                    .child(head(
                        "Withdrawal",
                        &["Amount", "Date", "Reference", "State"],
                    ))
                    .each(store.withdrawals.iter().enumerate().rev(), |(n, w)| {
                        let id = format!("wd-{n}");
                        div("tr")
                            .child(span("c wide").text(format!("Withdrawal {}", n + 1)))
                            .child(cell(format!("{id}-amount"), money(w.amount_cents)))
                            .child(cell(format!("{id}-when"), date(w.tick)))
                            .child(cell(
                                format!("{id}-ref"),
                                if w.reference.is_empty() {
                                    "-"
                                } else {
                                    w.reference.as_str()
                                },
                            ))
                            .child(cell(
                                format!("{id}-state"),
                                if w.status == "Returned" {
                                    "Returned by the bank"
                                } else {
                                    "Sent to the bank"
                                },
                            ))
                    }),
            );
        }
        if store.closed != 0 {
            // A closed store has no menu to its other pages.
            body.insert(
                0,
                el("p").id("closure").class("status").text(format!(
                    "{} was closed on {}.",
                    store.name,
                    date(store.closed)
                )),
            );
            body.push(self.lnk("to-notices", "/seller/notices", "Read the policy notices"));
            return self.desk("Funds", "seller", body);
        }
        self.store_desk("Funds", body)
    }
    fn feed_row(&self, e: &FeedEvent, link: bool) -> Html {
        let id = format!("ev-{}", e.n);
        let kind = KINDS
            .iter()
            .find(|(k, _)| *k == e.kind)
            .map_or(e.kind.as_str(), |(_, words)| *words);
        div("tr")
            .child(cell(format!("{id}-when"), stamp(e.tick)))
            .child(cell(format!("{id}-store"), self.supplier_name(&e.supplier)))
            .child(if link {
                self.lnk(
                    &format!("{id}-p"),
                    &href("/seller/monitor", &[("product", e.product.as_str())]),
                    e.title.as_str(),
                )
                .class("c wide")
            } else {
                span("c wide").id(format!("{id}-p")).text(e.title.as_str())
            })
            .child(cell(format!("{id}-kind"), kind))
            .child(cell(
                format!("{id}-from"),
                if e.from.is_empty() { "-" } else { &e.from },
            ))
            .child(cell(
                format!("{id}-to"),
                if e.to.is_empty() { "-" } else { &e.to },
            ))
    }
    fn monitor(&self, store: &Supplier) -> Result<HttpResponse> {
        const COLUMNS: &[&str] = &["Store", "Listing", "Change", "From", "To"];
        let s = self.s;
        let feed_head = || {
            div("tr head")
                .child(span("c n").text("Date"))
                .child(span("c n").text(COLUMNS[0]))
                .child(span("c wide").text(COLUMNS[1]))
                .each(COLUMNS[2..].iter(), |t| span("c n").text(*t))
        };
        let product = self.q("product");
        if !product.is_empty() {
            let events = s.feed(store, "", "", product, 0);
            let now = s
                .products
                .get(product)
                .filter(|p| s.feed_stores(store).contains(&p.supplier));
            if now.is_none() && events.is_empty() {
                return web::error(404, "this listing is not in your monitor");
            }
            let title = now
                .map(|p| p.title.clone())
                .or_else(|| events.last().map(|e| e.title.clone()))
                .unwrap_or_default();
            let mut body = vec![
                lead(title),
                el("p").id("mon-now").class("sub-lead").text(match now {
                    Some(p) => format!(
                        "{} · {} · minimum order {} · stock {} · {}",
                        self.supplier_name(&p.supplier),
                        crate::wholesale_view::range(p),
                        thousands(p.min_order()),
                        thousands(p.stock),
                        if p.listed() { "On sale" } else { "Delisted" }
                    ),
                    None => "This listing is no longer on the site.".to_owned(),
                }),
                self.lnk("mon-back", "/seller/monitor", "Back to the whole feed")
                    .class("btn"),
            ];
            if let Some(p) = now.filter(|p| p.listed() || p.supplier == store.id) {
                body.push(
                    self.lnk("mon-open", &Self::product_url(&p.id), "View the listing")
                        .class("btn"),
                );
            }
            body.push(el("h2").id("mon-n").text(format!(
                "{} recorded",
                plural(events.len() as u64, "change")
            )));
            if events.is_empty() {
                body.push(el("p").id("empty").class("empty").text(
                    "Nothing about this listing has changed since the monitor first saw it.",
                ));
            } else {
                body.push(
                    div("table wide-table")
                        .id("feed")
                        .child(feed_head())
                        .each(events.iter().rev().take(200), |e| self.feed_row(e, false)),
                );
            }
            return self.store_desk("Monitor", body);
        }
        let (only, kind) = (self.q("store"), self.q("kind"));
        let events = s.feed(store, only, kind, "", 0);
        let pages = events.len().div_ceil(FEED_PAGE).max(1);
        let at = self.q("pg").parse::<usize>().unwrap_or(1).clamp(1, pages);
        let address = |store: &str, kind: &str, pg: usize| {
            let pg = pg.to_string();
            let mut pairs = Vec::new();
            if !store.is_empty() {
                pairs.push(("store", store));
            }
            if !kind.is_empty() {
                pairs.push(("kind", kind));
            }
            if pg != "1" {
                pairs.push(("pg", pg.as_str()));
            }
            href("/seller/monitor", &pairs)
        };
        let watched: Vec<&Supplier> = store
            .watching
            .iter()
            .filter_map(|id| s.suppliers.get(id))
            .collect();
        let tab = |id: String, url: String, text: String, on: bool| {
            self.lnk(&id, &url, text)
                .class("tab")
                .when(on, |n| n.class("on"))
        };
        let mut body = vec![
            lead("Monitor"),
            el("p").class("sub-lead").text(
                "Every change to your listings and to the listings of the stores you watch: \
                 price, stock, minimum order, title, new, removed, delisted and relisted.",
            ),
            spaced(
                div("tabs").id("mon-stores"),
                [
                    tab(
                        "ms-all".into(),
                        address("", "", 1),
                        "All stores".into(),
                        only.is_empty(),
                    ),
                    tab(
                        "ms-mine".into(),
                        address("mine", "", 1),
                        "My store".into(),
                        only == "mine",
                    ),
                ]
                .into_iter()
                .chain(watched.iter().map(|w| {
                    tab(
                        format!("ms-{}", w.id),
                        address(&w.id, "", 1),
                        w.name.clone(),
                        only == w.id,
                    )
                })),
            ),
            spaced(
                div("tabs").id("mon-kinds"),
                std::iter::once(tab(
                    "mk-all".into(),
                    address(only, "", 1),
                    "Every change".into(),
                    kind.is_empty(),
                ))
                .chain(KINDS.iter().map(|(k, words)| {
                    tab(
                        format!("mk-{k}"),
                        address(only, k, 1),
                        (*words).to_owned(),
                        kind == *k,
                    )
                })),
            ),
            el("p").id("mon-n").class("fine").text(format!(
                "{} · page {at} of {pages}",
                plural(events.len() as u64, "change")
            )),
        ];
        if events.is_empty() {
            body.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("No change recorded yet."),
            );
        } else {
            body.push(
                div("table wide-table").id("feed").child(feed_head()).each(
                    events
                        .iter()
                        .rev()
                        .skip((at - 1) * FEED_PAGE)
                        .take(FEED_PAGE),
                    |e| self.feed_row(e, true),
                ),
            );
        }
        if pages > 1 {
            body.push(
                div("pager")
                    .when(at > 1, |d| {
                        d.child(self.lnk("mon-prev", &address(only, kind, at - 1), "Newer changes"))
                    })
                    .when(at < pages, |d| {
                        d.child(self.lnk("mon-next", &address(only, kind, at + 1), "Older changes"))
                    }),
            );
        }
        body.push(el("h2").text("Stores you watch"));
        body.push(
            el("p")
                .id("watch-n")
                .class("fine")
                .text(format!("Watching {} of {WATCH_MAX} stores.", watched.len())),
        );
        for w in &watched {
            body.push(
                div("quote")
                    .child(
                        self.lnk(
                            &format!("ws-{}", w.id),
                            &format!("/supplier/{}", w.id),
                            w.name.as_str(),
                        )
                        .class("name"),
                    )
                    .child(self.act(
                        &format!("unwatch-{}", w.id),
                        "/api/seller/watching",
                        &[("store", &w.id)],
                        &format!("Stop watching {}", w.name),
                    )),
            );
            body.push(
                div("table wide-table")
                    .child(head("Listing", &["Price", "Min. order", "Stock", "State"]))
                    .each(s.products.values().filter(|p| p.supplier == w.id), |p| {
                        let id = format!("wl-{}", p.id);
                        div("tr")
                            .child(
                                self.lnk(
                                    &format!("{id}-t"),
                                    &href("/seller/monitor", &[("product", p.id.as_str())]),
                                    p.title.as_str(),
                                )
                                .class("c wide"),
                            )
                            .child(cell(format!("{id}-price"), crate::wholesale_view::range(p)))
                            .child(cell(
                                format!("{id}-moq"),
                                format!(
                                    "{} {}",
                                    thousands(p.min_order()),
                                    p.unit_word(p.min_order())
                                ),
                            ))
                            .child(cell(format!("{id}-stock"), thousands(p.stock)))
                            .child(cell(
                                format!("{id}-state"),
                                if p.listed() { "On sale" } else { "Delisted" },
                            ))
                    }),
            );
        }
        body.push(
            form("watch-add", "/api/seller/watching", "post")
                .class("stack")
                .child(label(
                    "watch-store",
                    "Store to watch (its name, or its id: the last part of its page's address)",
                ))
                .child(text_input("watch-store", "store", ""))
                .child(button("watch-add-go", "Watch this store").class("primary")),
        );
        self.store_desk("Monitor", body)
    }
}
