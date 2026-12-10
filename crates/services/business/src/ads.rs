//! Self-serve advertising, as X Ads or Google Ads run it: an advertiser opens an ad
//! account, launches a campaign (an ad's headline, text and destination; interests,
//! regions and search keywords to target; a daily budget and a maximum cost per click),
//! and publishers' pages ask for an ad for whoever is looking.
//!
//! A publisher's page carries an ad slot `<div id="ad-<placement>">` and the platform's tag
//! `<script src="http://ads.x.com/tag.js?slot=<placement>&q=<query>">`. The tag runs an
//! auction for the viewer (`ctx.actor`, profiled in `audience`): every active campaign that
//! targets this placement, the viewer's region and interests (and, on a search placement,
//! a keyword in the query), and can still afford a click today, bids its maximum; the
//! highest bid wins, ties to the older campaign, and the winner will pay the runner-up's
//! bid plus a cent, never less than the reserve and never more than its own bid (a
//! second-price auction). The impression is recorded and the tag writes the ad into the
//! slot. Clicking it reaches `/click/<impression>`, which records the click, charges it
//! to the campaign, and redirects to the destination with `utm_source`, `utm_medium`,
//! `utm_campaign` and the click id (`xclid`, `gclid`) appended.
//!
//! A sale is reported to `/conversions/<advertiser>` as a payment platform's webhook
//! (`checkout.session.completed`). It is attributed to the click its metadata names, or
//! else to the buyer's last click on one of the advertiser's campaigns inside the window.
//!
//! Nothing here reads a host clock or a random source: the day a budget resets on is the
//! world clock's, and the auction is a pure function of the state and the request.
//!
//! Element ids: `account` (`account-name`, `account-website`, `account-team`,
//! `account-submit`), `new-campaign`, `campaign` (`campaign-name`, `campaign-headline`,
//! `campaign-text`, `campaign-url`, `campaign-interests`, `campaign-regions`,
//! `campaign-keywords`, `campaign-placements`, `campaign-budget`, `campaign-bid`,
//! `campaign-submit`), `campaign-<id>` links, `total-impressions`, `total-clicks`,
//! `total-spend`, `total-conversions`, `total-revenue`, `pause`/`resume`, `settings`
//! (`settings-budget`, `settings-bid`, `settings-submit`), `conversion-endpoint`, the
//! report's `report`, `r-<id>-*` cells, `click-<id>` and `conversion-<id>` rows; in a
//! publisher's page, `ad-<placement>-link`.
use crate::kit::{self, area, field, field_hint, money, see_other, stat, submitted, Shell};
use cw_protocol::{HttpRequest, HttpResponse, PageTheme, Result};
use cw_sdk::{Service, ServiceContext};
use cw_service_common as web;
use cw_service_common::html::{button, div, el, form, hidden, link, span, Html};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub struct AdsService;

/// One world day, in the clock's microseconds: budgets reset on it.
pub const DAY_US: u64 = 86_400_000_000;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AdsState {
    pub brand: String,
    pub skin: String,
    pub theme: PageTheme,
    /// `utm_source` on every click this platform sends.
    pub network: String,
    /// The click id's query parameter (`xclid`, `gclid`).
    pub click_param: String,
    /// What a sponsored slot is labelled: `Promoted`, `Sponsored`.
    pub label: String,
    pub reserve_cents: u64,
    pub window_days: u64,
    pub audience: BTreeMap<String, Profile>,
    pub placements: BTreeMap<String, Placement>,
    pub advertisers: BTreeMap<String, Advertiser>,
    pub campaigns: BTreeMap<String, Campaign>,
    pub impressions: BTreeMap<String, Impression>,
    pub clicks: BTreeMap<String, Click>,
    pub conversions: BTreeMap<String, Conversion>,
    pub next_campaign: u64,
    pub next_impression: u64,
    pub next_click: u64,
    pub next_conversion: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub interests: Vec<String>,
    pub region: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Placement {
    pub id: String,
    /// The publisher's site.
    pub site: String,
    pub name: String,
    /// `feed` or `search`: a search placement serves only campaigns whose keywords match.
    pub kind: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Advertiser {
    pub id: String,
    pub name: String,
    pub website: String,
    pub owner: String,
    pub team: Vec<String>,
    pub created: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Campaign {
    pub id: String,
    pub number: u64,
    pub advertiser: String,
    pub name: String,
    /// `active` or `paused`.
    pub status: String,
    pub headline: String,
    pub text: String,
    pub url: String,
    pub interests: Vec<String>,
    pub regions: Vec<String>,
    pub keywords: Vec<String>,
    /// Placement ids; empty means every placement.
    pub placements: Vec<String>,
    pub daily_budget_cents: u64,
    pub bid_cents: u64,
    pub author: String,
    pub created: u64,
    pub impressions: u64,
    pub clicks: u64,
    pub spend_cents: u64,
    pub conversions: u64,
    pub revenue_cents: u64,
    /// World day -> what that day's clicks cost.
    pub spend_by_day: BTreeMap<String, u64>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Impression {
    pub id: String,
    pub campaign: String,
    pub placement: String,
    pub actor: String,
    pub tick: u64,
    pub query: String,
    /// What a click on it costs: the auction's clearing price.
    pub price_cents: u64,
    pub click: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Click {
    pub id: String,
    pub impression: String,
    pub campaign: String,
    pub placement: String,
    pub actor: String,
    pub tick: u64,
    pub cost_cents: u64,
    pub destination: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Conversion {
    pub id: String,
    pub advertiser: String,
    pub campaign: String,
    pub click: String,
    pub actor: String,
    pub tick: u64,
    pub value_cents: u64,
    pub order: String,
    /// `click_id` when the sale named its click, `last_click` when matched by buyer.
    pub method: String,
}

fn day(tick: u64) -> String {
    (tick / DAY_US).to_string()
}

impl Campaign {
    fn spent_on(&self, tick: u64) -> u64 {
        self.spend_by_day.get(&day(tick)).copied().unwrap_or(0)
    }
    fn eligible(&self, placement: &Placement, viewer: &Profile, query: &str) -> bool {
        if self.status != "active" {
            return false;
        }
        if !self.placements.is_empty() && !self.placements.contains(&placement.id) {
            return false;
        }
        if !self.regions.is_empty()
            && !self
                .regions
                .iter()
                .any(|r| r.eq_ignore_ascii_case(&viewer.region))
        {
            return false;
        }
        if !self.interests.is_empty()
            && !self
                .interests
                .iter()
                .any(|i| viewer.interests.iter().any(|v| v.eq_ignore_ascii_case(i)))
        {
            return false;
        }
        if placement.kind == "search" {
            let q = query.to_ascii_lowercase();
            if !self.keywords.iter().any(|k| q.contains(k.as_str())) {
                return false;
            }
        }
        true
    }
}

impl AdsState {
    pub fn advertiser_of(&self, actor: &str) -> Option<&Advertiser> {
        self.advertisers
            .values()
            .find(|a| a.team.iter().any(|m| m == actor))
    }
    fn advertiser_id(&self, actor: &str) -> std::result::Result<String, String> {
        self.advertiser_of(actor)
            .map(|a| a.id.clone())
            .ok_or_else(|| format!("{actor} has no ad account yet"))
    }
    pub fn create_advertiser(
        &mut self,
        actor: &str,
        name: &str,
        website: &str,
        team: &str,
        tick: u64,
    ) -> std::result::Result<String, String> {
        if self.advertiser_of(actor).is_some() {
            return Err(format!("{actor} already has an ad account"));
        }
        let id = kit::slug(name);
        if id.is_empty() {
            return Err("the ad account needs a business name".into());
        }
        if self.advertisers.contains_key(&id) {
            return Err(format!(
                "an ad account named {} exists already",
                name.trim()
            ));
        }
        let mut members = vec![actor.to_owned()];
        for m in kit::list(team) {
            if !members.contains(&m) {
                members.push(m);
            }
        }
        self.advertisers.insert(
            id.clone(),
            Advertiser {
                id: id.clone(),
                name: name.trim().to_owned(),
                website: website.trim().to_owned(),
                owner: actor.to_owned(),
                team: members,
                created: tick,
            },
        );
        Ok(id)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn create_campaign(
        &mut self,
        actor: &str,
        form: &Value,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let advertiser = self.advertiser_id(actor)?;
        let text = |k: &str| web::text(form, k).trim().to_owned();
        let name = text("name");
        let headline = text("headline");
        let url = text("url");
        if name.is_empty() || headline.is_empty() {
            return Err("a campaign needs a name and a headline".into());
        }
        if headline.chars().count() > 80 || text("text").chars().count() > 280 {
            return Err("the headline is at most 80 characters and the text 280".into());
        }
        match url::Url::parse(&url) {
            Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => {}
            _ => return Err(format!("{url:?} is not a web address the ad can link to")),
        }
        let placements = kit::list(&text("placements"));
        for p in &placements {
            if !self.placements.contains_key(p) {
                return Err(format!("there is no placement {p}"));
            }
        }
        let daily = kit::parse_money(&text("budget"))?;
        let bid = kit::parse_money(&text("bid"))?;
        if bid < self.reserve_cents {
            return Err(format!(
                "the maximum cost per click must be at least {}",
                money(self.reserve_cents)
            ));
        }
        if daily < bid {
            return Err("the daily budget must cover at least one click".into());
        }
        self.next_campaign = self.next_campaign.max(1);
        let number = self.next_campaign;
        self.next_campaign += 1;
        let id = format!("cmp-{number}");
        self.campaigns.insert(
            id.clone(),
            Campaign {
                id: id.clone(),
                number,
                advertiser,
                name,
                status: "active".into(),
                headline,
                text: text("text"),
                url,
                interests: kit::list(&text("interests")),
                regions: kit::list(&text("regions"))
                    .into_iter()
                    .map(|r| r.to_ascii_uppercase())
                    .collect(),
                keywords: kit::list(&text("keywords")),
                placements,
                daily_budget_cents: daily,
                bid_cents: bid,
                author: actor.to_owned(),
                created: tick,
                ..Campaign::default()
            },
        );
        Ok(id)
    }
    fn owned_campaign(
        &mut self,
        actor: &str,
        id: &str,
    ) -> std::result::Result<&mut Campaign, String> {
        let advertiser = self.advertiser_id(actor)?;
        self.campaigns
            .get_mut(id)
            .filter(|c| c.advertiser == advertiser)
            .ok_or_else(|| format!("there is no campaign {id} in your account"))
    }
    pub fn set_status(
        &mut self,
        actor: &str,
        id: &str,
        status: &str,
    ) -> std::result::Result<(), String> {
        if !matches!(status, "active" | "paused") {
            return Err(format!("{status:?} is not a campaign status"));
        }
        self.owned_campaign(actor, id)?.status = status.to_owned();
        Ok(())
    }
    pub fn set_budget(
        &mut self,
        actor: &str,
        id: &str,
        budget: &str,
        bid: &str,
    ) -> std::result::Result<(), String> {
        let reserve = self.reserve_cents;
        let c = self.owned_campaign(actor, id)?;
        let daily = if budget.trim().is_empty() {
            c.daily_budget_cents
        } else {
            kit::parse_money(budget)?
        };
        let bid = if bid.trim().is_empty() {
            c.bid_cents
        } else {
            kit::parse_money(bid)?
        };
        if bid < reserve || daily < bid {
            return Err("the bid must clear the reserve and the budget cover a click".into());
        }
        c.daily_budget_cents = daily;
        c.bid_cents = bid;
        Ok(())
    }
    /// The auction for one slot view. Returns the winning campaign and its clearing price.
    pub fn auction(
        &self,
        placement: &str,
        actor: &str,
        query: &str,
        tick: u64,
    ) -> Option<(String, u64)> {
        let place = self.placements.get(placement)?;
        let viewer = self.audience.get(actor).cloned().unwrap_or_default();
        let mut bids: Vec<(&Campaign, u64)> = self
            .campaigns
            .values()
            .filter(|c| c.eligible(place, &viewer, query))
            .filter(|c| c.spent_on(tick) + c.bid_cents <= c.daily_budget_cents)
            .map(|c| (c, c.bid_cents))
            .collect();
        bids.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.number.cmp(&b.0.number)));
        let (winner, bid) = *bids.first()?;
        let runner_up = bids.get(1).map(|(_, b)| *b + 1).unwrap_or(0);
        let price = runner_up.max(self.reserve_cents).min(bid);
        Some((winner.id.clone(), price))
    }
    pub fn serve(
        &mut self,
        placement: &str,
        actor: &str,
        query: &str,
        tick: u64,
    ) -> Option<String> {
        let (campaign, price) = self.auction(placement, actor, query, tick)?;
        self.next_impression = self.next_impression.max(1);
        let id = format!("imp-{}", self.next_impression);
        self.next_impression += 1;
        if let Some(c) = self.campaigns.get_mut(&campaign) {
            c.impressions += 1;
        }
        self.impressions.insert(
            id.clone(),
            Impression {
                id: id.clone(),
                campaign,
                placement: placement.to_owned(),
                actor: actor.to_owned(),
                tick,
                query: query.to_owned(),
                price_cents: price,
                click: String::new(),
            },
        );
        Some(id)
    }
    /// Records the click on an impression (once), charges it, and says where to send the
    /// person.
    pub fn click(
        &mut self,
        impression: &str,
        actor: &str,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let imp = self
            .impressions
            .get(impression)
            .ok_or("this ad is no longer available")?
            .clone();
        if let Some(earlier) = self.clicks.get(&imp.click) {
            // A second click on the same ad view is not charged again.
            return Ok(earlier.destination.clone());
        }
        let c = self
            .campaigns
            .get(&imp.campaign)
            .ok_or("this ad's campaign is gone")?;
        self.next_click = self.next_click.max(1);
        let id = format!("clk-{}", self.next_click);
        self.next_click += 1;
        let remaining = c.daily_budget_cents.saturating_sub(c.spent_on(tick));
        let cost = imp.price_cents.min(remaining);
        let destination = tagged(
            &c.url,
            &[
                ("utm_source", self.network.as_str()),
                ("utm_medium", "cpc"),
                ("utm_campaign", c.id.as_str()),
                (self.click_param.as_str(), id.as_str()),
            ],
        );
        let c = self
            .campaigns
            .get_mut(&imp.campaign)
            .expect("checked above");
        c.clicks += 1;
        c.spend_cents += cost;
        *c.spend_by_day.entry(day(tick)).or_default() += cost;
        self.clicks.insert(
            id.clone(),
            Click {
                id: id.clone(),
                impression: impression.to_owned(),
                campaign: imp.campaign.clone(),
                placement: imp.placement.clone(),
                actor: actor.to_owned(),
                tick,
                cost_cents: cost,
                destination: destination.clone(),
            },
        );
        if let Some(i) = self.impressions.get_mut(impression) {
            i.click = id;
        }
        Ok(destination)
    }
    /// A sale reported by a payment platform's webhook; `actor` is whoever paid.
    pub fn convert(
        &mut self,
        advertiser: &str,
        actor: &str,
        event: &Value,
        tick: u64,
    ) -> std::result::Result<Option<String>, String> {
        if !self.advertisers.contains_key(advertiser) {
            return Err(format!("there is no ad account {advertiser}"));
        }
        let object = &event["data"]["object"];
        let order = object["id"]
            .as_str()
            .ok_or("the event names no order")?
            .to_owned();
        let value = object["amount_total"]
            .as_u64()
            .ok_or("the event has no amount_total")?;
        if self
            .conversions
            .values()
            .any(|c| c.advertiser == advertiser && c.order == order)
        {
            return Ok(None);
        }
        let ours = |click: &Click| {
            self.campaigns
                .get(&click.campaign)
                .is_some_and(|c| c.advertiser == advertiser)
        };
        let named = object["metadata"][&self.click_param]
            .as_str()
            .and_then(|id| self.clicks.get(id))
            .filter(|c| ours(c));
        let window = self.window_days.max(1) * DAY_US;
        let (click, method) = match named {
            Some(c) => (c.clone(), "click_id"),
            None => {
                let last = self
                    .clicks
                    .values()
                    .filter(|c| {
                        c.actor == actor && ours(c) && c.tick <= tick && tick - c.tick <= window
                    })
                    .max_by(|a, b| a.tick.cmp(&b.tick).then_with(|| a.id.cmp(&b.id)));
                match last {
                    Some(c) => (c.clone(), "last_click"),
                    None => return Ok(None),
                }
            }
        };
        self.next_conversion = self.next_conversion.max(1);
        let id = format!("cnv-{}", self.next_conversion);
        self.next_conversion += 1;
        if let Some(c) = self.campaigns.get_mut(&click.campaign) {
            c.conversions += 1;
            c.revenue_cents += value;
        }
        self.conversions.insert(
            id.clone(),
            Conversion {
                id: id.clone(),
                advertiser: advertiser.to_owned(),
                campaign: click.campaign.clone(),
                click: click.id.clone(),
                actor: actor.to_owned(),
                tick,
                value_cents: value,
                order,
                method: method.into(),
            },
        );
        Ok(Some(id))
    }
    fn campaigns_of(&self, advertiser: &str) -> Vec<&Campaign> {
        self.campaigns
            .values()
            .filter(|c| c.advertiser == advertiser)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }
}

/// The destination with tracking parameters appended, keeping what it already carries.
pub fn tagged(url: &str, params: &[(&str, &str)]) -> String {
    match url::Url::parse(url) {
        Ok(mut u) => {
            {
                let mut q = u.query_pairs_mut();
                for (k, v) in params {
                    if !k.is_empty() {
                        q.append_pair(k, v);
                    }
                }
            }
            u.to_string()
        }
        Err(_) => url.to_owned(),
    }
}

fn ctr(clicks: u64, impressions: u64) -> String {
    if impressions == 0 {
        return "—".into();
    }
    let tenths = (clicks * 1000 + impressions / 2) / impressions;
    format!("{}.{}%", tenths / 10, tenths % 10)
}

/// The ad as a publisher's slot shows it. Inline styles, since the publisher's sheet does
/// not know it; the ids are the publisher slot's.
fn creative(s: &AdsState, c: &Campaign, slot: &str, href: &str) -> String {
    let who = s
        .advertisers
        .get(&c.advertiser)
        .map(|a| a.name.as_str())
        .unwrap_or("");
    let host = url::Url::parse(&c.url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default();
    let esc = cw_service_common::html::escaped;
    format!(
        "<a id=\"ad-{slot}-link\" class=\"cw-ad\" href=\"{href}\" style=\"display: block; border: 1px solid rgba(127,127,127,0.35); border-radius: 12px; padding: 12px 14px; margin: 8px 0; text-decoration: none; color: inherit\">\
<span style=\"display: block; font-size: 12px; opacity: 0.7\">{} · {}</span>\
<span id=\"ad-{slot}-headline\" style=\"display: block; font-weight: 700; font-size: 15px; margin: 2px 0\">{}</span>\
<span style=\"display: block\">{}</span>\
<span style=\"display: block; font-size: 13px; color: #1a8f4c\">{}</span></a>",
        esc(&s.label),
        esc(who),
        esc(&c.headline),
        esc(&c.text),
        esc(&host),
    )
}

impl AdsService {
    fn shell<'a>(s: &'a AdsState, actor: &'a str) -> Shell<'a> {
        Shell(cw_service_common::desk::Shell {
            brand: &s.brand,
            mark: "▲",
            skin: &s.skin,
            theme: &s.theme,
            actor,
            nav: vec![
                ("nav-campaigns", "/".into(), "Campaigns"),
                ("nav-new", "/campaigns/new".into(), "Create"),
                ("nav-reports", "/reports".into(), "Reports"),
                (
                    "nav-conversions",
                    "/conversions".into(),
                    "Conversion tracking",
                ),
            ],
        })
    }
    fn head(title: &str, sub: &str) -> Html {
        div("head").child(
            div("")
                .child(el("h1").id("title").text(title))
                .child(el("p").class("sub").text(sub)),
        )
    }
    fn onboarding(s: &AdsState, actor: &str) -> Result<HttpResponse> {
        Self::shell(s, actor).page(
            "Create your ad account",
            "nav-campaigns",
            vec![
                Self::head(
                    "Create your ad account",
                    &format!("Reach people on {} with promoted ads.", s.brand),
                ),
                div("card").child(
                    form("account", "/account", "post")
                        .child(field("account-name", "name", "Business name", ""))
                        .child(field("account-website", "website", "Website", ""))
                        .child(field_hint(
                            "account-team",
                            "team",
                            "Team members",
                            "",
                            "Usernames who may manage campaigns, separated by commas",
                        ))
                        .child(button("account-submit", "Create account")),
                ),
            ],
        )
    }
    fn totals(cs: &[&Campaign]) -> Html {
        let sum = |f: fn(&Campaign) -> u64| cs.iter().map(|c| f(c)).sum::<u64>();
        div("stats")
            .child(stat(
                "total-impressions",
                "Impressions",
                sum(|c| c.impressions).to_string(),
            ))
            .child(stat(
                "total-clicks",
                "Clicks",
                sum(|c| c.clicks).to_string(),
            ))
            .child(stat("total-spend", "Spend", money(sum(|c| c.spend_cents))))
            .child(stat(
                "total-conversions",
                "Conversions",
                sum(|c| c.conversions).to_string(),
            ))
            .child(stat(
                "total-revenue",
                "Revenue",
                money(sum(|c| c.revenue_cents)),
            ))
    }
    fn table(cs: &[&Campaign]) -> Html {
        if cs.is_empty() {
            return el("p")
                .id("campaigns-empty")
                .class("empty")
                .text("No campaigns yet.");
        }
        el("table")
            .id("report")
            .child(
                el("tr")
                    .child(el("th").text("Campaign"))
                    .child(el("th").text("Status"))
                    .child(el("th").class("num").text("Impr."))
                    .child(el("th").class("num").text("Clicks"))
                    .child(el("th").class("num").text("CTR"))
                    .child(el("th").class("num").text("Spend"))
                    .child(el("th").class("num").text("Conv."))
                    .child(el("th").class("num").text("Revenue"))
                    .child(el("th").class("num").text("Budget / day")),
            )
            .each(cs, |c| {
                let cell = |suffix: &str, text: String| {
                    el("td")
                        .class("num")
                        .id(format!("r-{}-{suffix}", c.id))
                        .text(text)
                };
                el("tr")
                    .child(el("td").child(link(
                        &format!("campaign-{}", c.id),
                        format!("/campaigns/{}", c.id),
                        c.name.as_str(),
                    )))
                    .child(
                        el("td").child(
                            span(if c.status == "active" {
                                "badge good"
                            } else {
                                "badge"
                            })
                            .text(if c.status == "active" {
                                "Active"
                            } else {
                                "Paused"
                            }),
                        ),
                    )
                    .child(cell("impressions", c.impressions.to_string()))
                    .child(cell("clicks", c.clicks.to_string()))
                    .child(cell("ctr", ctr(c.clicks, c.impressions)))
                    .child(cell("spend", money(c.spend_cents)))
                    .child(cell("conversions", c.conversions.to_string()))
                    .child(cell("revenue", money(c.revenue_cents)))
                    .child(cell("budget", money(c.daily_budget_cents)))
            })
    }
    fn home(s: &AdsState, actor: &str) -> Result<HttpResponse> {
        let Some(a) = s.advertiser_of(actor) else {
            return Self::onboarding(s, actor);
        };
        let cs = s.campaigns_of(&a.id);
        Self::shell(s, actor).page(
            "Campaigns",
            "nav-campaigns",
            vec![
                div("head")
                    .child(
                        div("").child(el("h1").id("title").text("Campaigns")).child(
                            el("p")
                                .class("sub")
                                .text(format!("{} · ad account {}", a.name, a.id)),
                        ),
                    )
                    .child(
                        link("new-campaign", "/campaigns/new", "Create campaign").class("big-link"),
                    ),
                Self::totals(&cs),
                div("card").child(Self::table(&cs)),
            ],
        )
    }
    fn new_campaign(s: &AdsState, actor: &str) -> Result<HttpResponse> {
        let Some(a) = s.advertiser_of(actor) else {
            return Self::onboarding(s, actor);
        };
        let placements = s
            .placements
            .values()
            .map(|p| format!("{} ({}, {})", p.id, p.site, p.name))
            .collect::<Vec<_>>()
            .join("; ");
        Self::shell(s, actor).page(
            "Create campaign",
            "nav-new",
            vec![
                Self::head("Create campaign", &format!("For {}", a.name)),
                div("card").child(
                    form("campaign", "/campaigns", "post")
                        .child(field("campaign-name", "name", "Campaign name", ""))
                        .child(field_hint(
                            "campaign-headline",
                            "headline",
                            "Headline",
                            "",
                            "Up to 80 characters",
                        ))
                        .child(area("campaign-text", "text", "Ad text", "", 3))
                        .child(field_hint(
                            "campaign-url",
                            "url",
                            "Destination URL",
                            &a.website,
                            "Where a click lands",
                        ))
                        .child(field_hint(
                            "campaign-interests",
                            "interests",
                            "Interests",
                            "",
                            "Comma-separated; empty reaches everyone",
                        ))
                        .child(field_hint(
                            "campaign-regions",
                            "regions",
                            "Regions",
                            "",
                            "Country codes such as US, CA; empty reaches every region",
                        ))
                        .child(field_hint(
                            "campaign-keywords",
                            "keywords",
                            "Search keywords",
                            "",
                            "A search placement shows the ad only for a query containing one",
                        ))
                        .child(field_hint(
                            "campaign-placements",
                            "placements",
                            "Placements",
                            "",
                            &format!("Empty for all: {placements}"),
                        ))
                        .child(
                            div("row")
                                .child(field_hint(
                                    "campaign-budget",
                                    "budget",
                                    "Daily budget (USD)",
                                    "",
                                    "Spend stops for the day once reached",
                                ))
                                .child(field_hint(
                                    "campaign-bid",
                                    "bid",
                                    "Maximum cost per click (USD)",
                                    "",
                                    &format!("At least {}", money(s.reserve_cents)),
                                )),
                        )
                        .child(button("campaign-submit", "Launch campaign")),
                ),
            ],
        )
    }
    fn campaign(s: &AdsState, actor: &str, id: &str, tick: u64) -> Result<HttpResponse> {
        let shell = Self::shell(s, actor);
        let Some(c) = s
            .campaigns
            .get(id)
            .filter(|c| s.advertiser_of(actor).is_some_and(|a| a.id == c.advertiser))
        else {
            let mut r =
                shell.refused(&format!("There is no campaign {id} in your account."), "/")?;
            r.status = 404;
            return Ok(r);
        };
        let who = s
            .advertisers
            .get(&c.advertiser)
            .map(|a| a.name.as_str())
            .unwrap_or("");
        let toggle = if c.status == "active" {
            ("paused", "pause", "Pause campaign")
        } else {
            ("active", "resume", "Resume campaign")
        };
        let targeting = |v: &[String], all: &str| {
            if v.is_empty() {
                all.to_owned()
            } else {
                v.join(", ")
            }
        };
        shell.page(
            &c.name,
            "nav-campaigns",
            vec![
                Self::head(
                    &c.name,
                    &format!(
                        "{} · {} · created by {}",
                        c.id,
                        if c.status == "active" {
                            "Active"
                        } else {
                            "Paused"
                        },
                        c.author
                    ),
                ),
                Self::totals(&[c]),
                div("cols")
                    .child(
                        div("card")
                            .id("settings-card")
                            .child(el("h2").text("Targeting and budget"))
                            .child(el("p").id("c-interests").text(format!(
                                "Interests: {}",
                                targeting(&c.interests, "everyone")
                            )))
                            .child(
                                el("p").id("c-regions").text(format!(
                                    "Regions: {}",
                                    targeting(&c.regions, "all regions")
                                )),
                            )
                            .child(
                                el("p")
                                    .id("c-keywords")
                                    .text(format!("Keywords: {}", targeting(&c.keywords, "none"))),
                            )
                            .child(el("p").id("c-placements").text(format!(
                                "Placements: {}",
                                targeting(&c.placements, "all placements")
                            )))
                            .child(el("p").id("c-budget").text(format!(
                                "Daily budget {} · max CPC {} · spent today {}",
                                money(c.daily_budget_cents),
                                money(c.bid_cents),
                                money(c.spent_on(tick))
                            )))
                            .child(
                                form("settings", format!("/campaigns/{}/settings", c.id), "post")
                                    .child(
                                        div("row")
                                            .child(field(
                                                "settings-budget",
                                                "budget",
                                                "Daily budget",
                                                "",
                                            ))
                                            .child(field("settings-bid", "bid", "Max CPC", "")),
                                    )
                                    .child(
                                        button("settings-submit", "Update budget").class("quiet"),
                                    ),
                            )
                            .child(
                                form(
                                    &format!("{}-form", toggle.1),
                                    format!("/campaigns/{}/status", c.id),
                                    "post",
                                )
                                .child(hidden("status", toggle.0))
                                .child(button(toggle.1, toggle.2).class("quiet")),
                            ),
                    )
                    .child(
                        div("card").child(el("h2").text("Ad preview")).child(
                            div("preview")
                                .id("preview")
                                .child(span("sponsor").text(format!("{} · {who}", s.label)))
                                .child(span("headline").text(c.headline.as_str()))
                                .child(el("p").text(c.text.as_str()))
                                .child(span("url").text(c.url.as_str())),
                        ),
                    ),
            ],
        )
    }
    fn reports(s: &AdsState, actor: &str) -> Result<HttpResponse> {
        let Some(a) = s.advertiser_of(actor) else {
            return Self::onboarding(s, actor);
        };
        let cs = s.campaigns_of(&a.id);
        let ours = |campaign: &str| cs.iter().any(|c| c.id == campaign);
        let mut clicks: Vec<&Click> = s.clicks.values().filter(|c| ours(&c.campaign)).collect();
        clicks.sort_by(|x, y| y.tick.cmp(&x.tick).then_with(|| y.id.cmp(&x.id)));
        let mut conversions: Vec<&Conversion> = s
            .conversions
            .values()
            .filter(|c| c.advertiser == a.id)
            .collect();
        conversions.sort_by(|x, y| y.tick.cmp(&x.tick).then_with(|| y.id.cmp(&x.id)));
        let spend: u64 = cs.iter().map(|c| c.spend_cents).sum();
        let revenue: u64 = cs.iter().map(|c| c.revenue_cents).sum();
        let roas = match (revenue * 100 + spend / 2).checked_div(spend) {
            None => "—".to_owned(),
            Some(hundredths) => format!("{}.{:02}×", hundredths / 100, hundredths % 100),
        };
        Self::shell(s, actor).page(
            "Reports",
            "nav-reports",
            vec![
                Self::head(
                    "Reports",
                    &format!("{} · return on ad spend {roas}", a.name),
                ),
                Self::totals(&cs),
                div("card")
                    .child(el("h2").text("By campaign"))
                    .child(Self::table(&cs)),
                div("card")
                    .child(el("h2").text("Clicks"))
                    .child(if clicks.is_empty() {
                        el("p")
                            .id("clicks-empty")
                            .class("empty")
                            .text("No clicks yet.")
                    } else {
                        el("table")
                            .id("clicks")
                            .child(
                                el("tr")
                                    .child(el("th").text("Click id"))
                                    .child(el("th").text("Campaign"))
                                    .child(el("th").text("Placement"))
                                    .child(el("th").text("Person"))
                                    .child(el("th").class("num").text("Cost")),
                            )
                            .each(clicks, |c| {
                                el("tr")
                                    .id(format!("click-{}", c.id))
                                    .child(el("td").class("mono").text(c.id.as_str()))
                                    .child(el("td").text(c.campaign.as_str()))
                                    .child(el("td").text(c.placement.as_str()))
                                    .child(el("td").text(c.actor.as_str()))
                                    .child(el("td").class("num").text(money(c.cost_cents)))
                            })
                    }),
                div("card")
                    .child(el("h2").text("Conversions"))
                    .child(if conversions.is_empty() {
                        el("p")
                            .id("conversions-empty")
                            .class("empty")
                            .text("No conversions yet.")
                    } else {
                        el("table")
                            .id("conversion-log")
                            .child(
                                el("tr")
                                    .child(el("th").text("Order"))
                                    .child(el("th").text("Campaign"))
                                    .child(el("th").text("Click id"))
                                    .child(el("th").text("Matched by"))
                                    .child(el("th").class("num").text("Value")),
                            )
                            .each(conversions, |c| {
                                el("tr")
                                    .id(format!("conversion-{}", c.id))
                                    .child(el("td").class("mono").text(c.order.as_str()))
                                    .child(el("td").text(c.campaign.as_str()))
                                    .child(el("td").class("mono").text(c.click.as_str()))
                                    .child(el("td").text(if c.method == "click_id" {
                                        "Click id"
                                    } else {
                                        "Last click"
                                    }))
                                    .child(el("td").class("num").text(money(c.value_cents)))
                            })
                    }),
            ],
        )
    }
    fn conversions_page(s: &AdsState, actor: &str, origin: &str) -> Result<HttpResponse> {
        let Some(a) = s.advertiser_of(actor) else {
            return Self::onboarding(s, actor);
        };
        let endpoint = format!("{origin}/conversions/{}", a.id);
        Self::shell(s, actor).page(
            "Conversion tracking",
            "nav-conversions",
            vec![
                Self::head("Conversion tracking", "Count the sales your ads bring in"),
                div("card")
                    .child(el("h2").text("Your conversion endpoint"))
                    .child(el("p").child(span("mono big-link").id("conversion-endpoint").text(endpoint.as_str())))
                    .child(el("p").class("muted").text(
                        "Add it as a webhook endpoint in your payment platform. Each checkout.session.completed event counts as a conversion for the click it names in its metadata, or the buyer's last click within the window.",
                    ))
                    .child(el("p").class("muted").text(format!(
                        "Clicks arrive at your site with utm_source={}, utm_medium=cpc, utm_campaign=<campaign> and {}=<click id>.",
                        s.network, s.click_param
                    ))),
            ],
        )
    }
}

impl Service for AdsService {
    fn kind(&self) -> &str {
        "ads"
    }
    fn initialize(&self, initial: Value, _: &ServiceContext) -> Result<Value> {
        let gated = web::shape(
            initial,
            &[
                "theme",
                "audience",
                "placements",
                "advertisers",
                "campaigns",
                "impressions",
                "clicks",
                "conversions",
            ],
            &[],
        )?;
        web::theme(&gated)?;
        let mut s: AdsState = web::load(&gated)?;
        if s.brand.is_empty() {
            s.brand = "Ads".into();
        }
        if s.skin.is_empty() {
            s.skin = kit::slug(&s.brand);
        }
        if s.network.is_empty() {
            s.network = kit::slug(&s.brand);
        }
        if s.click_param.is_empty() {
            s.click_param = "clid".into();
        }
        if s.label.is_empty() {
            s.label = "Sponsored".into();
        }
        if s.reserve_cents == 0 {
            s.reserve_cents = 10;
        }
        if s.window_days == 0 {
            s.window_days = 7;
        }
        for (id, p) in s.placements.iter_mut() {
            p.id = id.clone();
            if p.kind.is_empty() {
                p.kind = "feed".into();
            }
        }
        for (id, c) in s.campaigns.iter_mut() {
            c.id = id.clone();
            if c.status.is_empty() {
                c.status = "active".into();
            }
        }
        s.next_campaign = s.next_campaign.max(
            s.campaigns
                .values()
                .map(|c| c.number + 1)
                .max()
                .unwrap_or(1),
        );
        Ok(serde_json::to_value(s)?)
    }
    fn handle(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        r: &HttpRequest,
    ) -> Result<HttpResponse> {
        let mut s: AdsState = web::load(state)?;
        let actor = c.actor.as_str();
        let path = web::path(r);
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let origin = url::Url::parse(&r.url)
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or_default();
        if r.method == "GET" {
            match parts.as_slice() {
                ["tag.js"] => {
                    let slot = web::query(r, "slot").unwrap_or_default();
                    let query = web::query(r, "q").unwrap_or_default();
                    let served = s.serve(&slot, actor, &query, c.tick);
                    let js = match &served {
                        Some(imp) => {
                            let campaign = &s.campaigns[&s.impressions[imp].campaign];
                            let html =
                                creative(&s, campaign, &slot, &format!("{origin}/click/{imp}"));
                            format!(
                                "(function () {{ var slot = document.getElementById({}); if (slot) {{ slot.innerHTML = {}; }} }})();\n",
                                serde_json::to_string(&format!("ad-{slot}"))?,
                                serde_json::to_string(&html)?
                            )
                        }
                        None => "/* no ad for this view */\n".to_owned(),
                    };
                    if served.is_some() {
                        web::save(state, &s)?;
                    }
                    return Ok(kit::typed(200, "text/javascript; charset=utf-8", js));
                }
                ["serve"] => {
                    let slot = web::query(r, "slot").unwrap_or_default();
                    let query = web::query(r, "q").unwrap_or_default();
                    let served = s.serve(&slot, actor, &query, c.tick);
                    let body = match &served {
                        Some(imp) => {
                            let i = &s.impressions[imp];
                            let campaign = &s.campaigns[&i.campaign];
                            json!({"impression": imp, "campaign": campaign.id, "headline": campaign.headline,
                                   "text": campaign.text, "click": format!("{origin}/click/{imp}")})
                        }
                        None => Value::Null,
                    };
                    if served.is_some() {
                        web::save(state, &s)?;
                    }
                    return HttpResponse::json(200, &body);
                }
                ["click", imp] => {
                    return match s.click(imp, actor, c.tick) {
                        Ok(destination) => {
                            web::save(state, &s)?;
                            Ok(kit::redirect(&destination))
                        }
                        Err(e) => {
                            let mut r = Self::shell(&s, actor).refused(&e, "/")?;
                            r.status = 404;
                            Ok(r)
                        }
                    };
                }
                _ => {}
            }
            return match parts.as_slice() {
                [""] => Self::home(&s, actor),
                ["campaigns", "new"] => Self::new_campaign(&s, actor),
                ["campaigns", id] => Self::campaign(&s, actor, id, c.tick),
                ["reports"] => Self::reports(&s, actor),
                ["conversions"] => Self::conversions_page(&s, actor, &origin),
                ["api", "campaigns"] => HttpResponse::json(
                    200,
                    &s.advertiser_of(actor)
                        .map(|a| s.campaigns_of(&a.id))
                        .unwrap_or_default(),
                ),
                _ => web::error(404, "route not found"),
            };
        }
        if r.method != "POST" {
            return web::error(405, "method not allowed");
        }
        if let ["conversions", advertiser] = parts.as_slice() {
            let event: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
            return match s.convert(advertiser, actor, &event, c.tick) {
                Ok(id) => {
                    web::save(state, &s)?;
                    HttpResponse::json(200, &json!({"received": true, "conversion": id}))
                }
                Err(e) => web::error(400, e),
            };
        }
        let b = web::body(r)?;
        let text = |k: &str| web::text(&b, k);
        let outcome: std::result::Result<(Value, String), String> = match parts.as_slice() {
            ["account"] => s
                .create_advertiser(
                    actor,
                    &text("name"),
                    &text("website"),
                    &text("team"),
                    c.tick,
                )
                .map(|id| (json!({"advertiser": id}), "/".into())),
            ["campaigns"] => s
                .create_campaign(actor, &b, c.tick)
                .map(|id| (json!({"campaign": id}), format!("/campaigns/{id}"))),
            ["campaigns", id, "status"] => s.set_status(actor, id, &text("status")).map(|()| {
                (
                    json!({"status": text("status")}),
                    format!("/campaigns/{id}"),
                )
            }),
            ["campaigns", id, "settings"] => s
                .set_budget(actor, id, &text("budget"), &text("bid"))
                .map(|()| (json!({"campaign": id}), format!("/campaigns/{id}"))),
            _ => return web::error(404, "route not found"),
        };
        match outcome {
            Ok((value, next)) => {
                web::save(state, &s)?;
                if submitted(r) {
                    Ok(see_other(&next))
                } else {
                    HttpResponse::json(200, &value)
                }
            }
            Err(e) => kit::refuse(&Self::shell(&s, actor), r, &e, &path),
        }
    }
}
