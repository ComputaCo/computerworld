//! What an owner does to an upload after it lands — details, captions, visibility,
//! disputes and appeals — and what the clock does for them: decide disputes, review
//! appeals, count the audience and pay out.
use super::*;

const VISIBILITIES: &[&str] = &["private", "unlisted", "public", "scheduled"];
pub const REASONS: &[(&str, &str)] = &[
    ("license", "I have a license or written permission"),
    ("original", "The content is my original work"),
    ("fair-use", "The use is fair use"),
    ("public-domain", "The content is in the public domain"),
];

fn fnv(parts: &[&str]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in p.bytes().chain(*b"\x1f") {
            h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// An ABA routing number: nine digits whose weighted sum (3, 7, 1) is a multiple of ten.
pub fn routing_ok(routing: &str) -> bool {
    let d: Vec<u32> = routing.chars().filter_map(|c| c.to_digit(10)).collect();
    if d.len() != 9 || routing.trim().len() != 9 {
        return false;
    }
    (3 * (d[0] + d[3] + d[6]) + 7 * (d[1] + d[4] + d[7]) + (d[2] + d[5] + d[8])).is_multiple_of(10)
}

impl Studio {
    pub fn owned(&self, channel: &str, id: &str) -> std::result::Result<&Upload, String> {
        self.uploads
            .get(id)
            .filter(|u| u.channel == channel)
            .ok_or_else(|| format!("there is no video {id} on your channel"))
    }

    /// Title, description, tags, thumbnail, audience and monetization, checked as the
    /// details form checks them. A published video's new words are reviewed again.
    pub fn update_details(
        &mut self,
        state: &mut Value,
        channel: &str,
        id: &str,
        form: &Value,
        tick: u64,
    ) -> std::result::Result<(), String> {
        self.owned(channel, id)?;
        let text = |k: &str| form.get(k).and_then(Value::as_str).map(str::to_owned);
        let mut up = self.uploads.remove(id).expect("checked above");
        let result = (|| {
            if let Some(title) = text("title") {
                let title = title.trim().to_owned();
                if title.is_empty() {
                    return Err("a video needs a title".to_owned());
                }
                if title.chars().count() > 100 {
                    return Err("the title is longer than 100 characters".into());
                }
                if title.contains(['<', '>']) {
                    return Err("the title can't contain < or >".into());
                }
                up.title = title;
            }
            if let Some(d) = text("description") {
                let d = d.replace("\r\n", "\n");
                if d.chars().count() > 5000 {
                    return Err("the description is longer than 5,000 characters".into());
                }
                if d.contains(['<', '>']) {
                    return Err("the description can't contain < or >".into());
                }
                up.description = d.trim().to_owned();
                up.chapters = text::chapters(&up.description, up.duration_ms.div_ceil(1000));
            }
            if let Some(tags) = text("tags") {
                let tags = desk::list(&tags);
                if tags.iter().map(|t| t.chars().count()).sum::<usize>()
                    + tags.len().saturating_sub(1)
                    > 500
                {
                    return Err("the tags are longer than 500 characters in all".into());
                }
                up.tags = tags;
            }
            if let Some(t) = text("thumbnail") {
                if !matches!(t.as_str(), "auto-1" | "auto-2" | "auto-3") {
                    return Err(format!("{t:?} is not one of the suggested thumbnails"));
                }
                up.thumbnail = t;
            }
            if let Some(k) = text("made_for_kids") {
                if !matches!(k.as_str(), "yes" | "no") {
                    return Err("say whether the video is made for kids: yes or no".into());
                }
                up.made_for_kids = k;
            }
            if let Some(m) = text("monetize") {
                up.monetize = matches!(m.as_str(), "on" | "yes" | "true");
            }
            Ok(())
        })();
        if result.is_ok() && up.status == "ready" {
            self.review_guidelines(&mut up, tick);
        }
        if result.is_ok() {
            self.sync_item(state, &up);
        }
        self.uploads.insert(id.to_owned(), up);
        result
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_captions(
        &mut self,
        state: &mut Value,
        channel: &str,
        id: &str,
        lang: &str,
        file: &str,
        actor: &str,
        tick: u64,
    ) -> std::result::Result<usize, String> {
        let duration = self.owned(channel, id)?.duration_ms;
        let lang = match lang.trim() {
            "" => "en".to_owned(),
            l if l.len() <= 8 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => {
                l.to_owned()
            }
            l => return Err(format!("{l:?} is not a language code")),
        };
        let (format, cues) = text::captions(file, duration)?;
        let n = cues.len();
        let mut up = self.uploads.remove(id).expect("checked above");
        up.captions.insert(
            lang.clone(),
            Captions {
                lang,
                format,
                cues,
                by: actor.to_owned(),
                tick,
            },
        );
        if up.status == "ready" {
            self.review_guidelines(&mut up, tick);
        }
        self.sync_item(state, &up);
        self.uploads.insert(id.to_owned(), up);
        Ok(n)
    }

    /// Private, unlisted, public, or scheduled for `at` (`2026-09-18 14:00`).
    pub fn set_visibility(
        &mut self,
        state: &mut Value,
        channel: &str,
        id: &str,
        visibility: &str,
        at: &str,
        ctx: &ServiceContext,
    ) -> std::result::Result<Vec<ServiceEffect>, String> {
        let up = self.owned(channel, id)?;
        if !VISIBILITIES.contains(&visibility) {
            return Err(format!("{visibility:?} is not a visibility"));
        }
        if visibility != "private" {
            if up.status == "failed" {
                return Err("processing failed; upload the video again".into());
            }
            if up.made_for_kids.is_empty() {
                return Err("choose the audience first: is this video made for kids?".into());
            }
            if up.restriction == "removed" {
                return Err("the video was removed for violating the community guidelines".into());
            }
            if up.blocked(self) {
                return Err("a copyright claim blocks this video worldwide".into());
            }
            if up.title.trim().is_empty() {
                return Err("a video needs a title".into());
            }
        }
        let publish_at = if visibility == "scheduled" {
            let t = civil::parse(at)
                .ok_or_else(|| format!("{at:?} is not a date and time like 2026-09-18 14:00"))?;
            if t <= ctx.tick {
                return Err(format!(
                    "{} has already passed; schedule a time in the future",
                    civil::civil(t).stamp()
                ));
            }
            t
        } else {
            0
        };
        let mut up = self.uploads.remove(id).expect("checked above");
        up.visibility = visibility.to_owned();
        up.publish_at = publish_at;
        let mut effects = vec![];
        if visibility == "scheduled" {
            effects.push(schedule(
                publish_at - ctx.tick,
                format!("{TOKEN}publish:{id}"),
            ));
        } else if visibility != "private" {
            effects.extend(self.maybe_publish(state, &mut up, ctx));
        }
        self.sync_item(state, &up);
        self.uploads.insert(id.to_owned(), up);
        Ok(effects)
    }

    pub fn dispute(
        &mut self,
        channel: &str,
        claim: &str,
        reason: &str,
        certificate: &str,
        explanation: &str,
        ctx: &ServiceContext,
    ) -> std::result::Result<Vec<ServiceEffect>, String> {
        let review = self.policy.dispute_review_us;
        let c = self
            .claims
            .get_mut(claim)
            .filter(|c| c.channel == channel)
            .ok_or_else(|| format!("there is no claim {claim} on your videos"))?;
        let appeal = c.status == "reinstated";
        if !(c.status == "active" || appeal) {
            return Err(format!(
                "the claim is {}; it can't be disputed now",
                c.status
            ));
        }
        let mut effects = vec![];
        if appeal {
            let d = c.dispute.as_mut().ok_or("the claim was never disputed")?;
            if d.appealed != 0 {
                return Err("the claim was already appealed".into());
            }
            d.appealed = ctx.tick;
            if !explanation.trim().is_empty() {
                d.explanation = explanation.trim().to_owned();
            }
            c.status = "appealed".into();
            c.history.push(Note {
                tick: ctx.tick,
                text: format!(
                    "{} appealed; the claimant must release the claim or request a takedown.",
                    ctx.actor
                ),
            });
        } else {
            if !REASONS.iter().any(|(r, _)| *r == reason) {
                return Err(format!("{reason:?} is not a reason to dispute"));
            }
            let certificate = certificate.trim();
            if reason == "license" && !certificate.starts_with("http") {
                return Err(
                    "a license dispute needs the license certificate's address (http://…)".into(),
                );
            }
            if explanation.trim().chars().count() < 10 {
                return Err("explain the dispute in a sentence or more".into());
            }
            c.status = "disputed".into();
            c.dispute = Some(Dispute {
                reason: reason.to_owned(),
                certificate: certificate.to_owned(),
                explanation: explanation.trim().to_owned(),
                filed: ctx.tick,
                by: ctx.actor.clone(),
                evidence: Value::Null,
                ..Dispute::default()
            });
            c.history.push(Note {
                tick: ctx.tick,
                text: format!(
                    "{} disputed the claim ({}); {} has until {} to respond.",
                    ctx.actor,
                    reason,
                    c.claimant,
                    civil::civil(ctx.tick + review).stamp()
                ),
            });
            if !certificate.is_empty() {
                effects.push(fetch(certificate, format!("{TOKEN}cert:{claim}")));
            }
        }
        effects.push(schedule(review, format!("{TOKEN}decide:{claim}")));
        Ok(effects)
    }

    pub(super) fn certificate_arrived(&mut self, claim: &str, result: &ServiceEffectResult) {
        let Some(d) = self.claims.get_mut(claim).and_then(|c| c.dispute.as_mut()) else {
            return;
        };
        d.evidence = match result {
            ServiceEffectResult::Http { result: Ok(r) } if r.status < 300 => {
                serde_json::from_slice(&r.body)
                    .unwrap_or_else(|_| json!({"error": "the certificate is not readable"}))
            }
            ServiceEffectResult::Http { result: Ok(r) } => {
                json!({"error": format!("the licensor answered {}", r.status)})
            }
            ServiceEffectResult::Http { result: Err(e) } => json!({"error": e.message}),
            _ => Value::Null,
        };
    }

    /// Whether a fetched certificate licenses this work to this channel today.
    pub fn license_covers(&self, state: &Value, c: &Claim, tick: u64) -> (bool, String) {
        let Some(d) = &c.dispute else {
            return (false, "no dispute".into());
        };
        let e = &d.evidence;
        if let Some(err) = e.get("error").and_then(Value::as_str) {
            return (
                false,
                format!("the certificate could not be checked: {err}"),
            );
        }
        if e.is_null() {
            return (false, "no certificate was provided".into());
        }
        let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        let work = self.works.get(&c.work);
        if s("status") != "valid" {
            return (false, format!("the license is {}", s("status")));
        }
        if work.is_none_or(|w| w.asset != s("asset")) {
            return (
                false,
                format!("the license is for {}, not this work", s("asset_title")),
            );
        }
        let expires = e.get("expires_tick").and_then(Value::as_u64).unwrap_or(0);
        if expires != 0 && expires < tick {
            return (false, "the license has expired".into());
        }
        let channel = state["channels"][&c.channel].clone();
        let mut names = vec![
            c.channel.to_lowercase(),
            cw_service_common::text(&channel, "name").to_lowercase(),
            cw_service_common::text(&channel, "handle").to_lowercase(),
            cw_service_common::text(&channel, "owner").to_lowercase(),
        ];
        names.retain(|n| !n.is_empty());
        let covered: Vec<String> = cw_service_common::strings(e, "channels")
            .into_iter()
            .chain([s("licensee")])
            .map(|n| n.trim().to_lowercase())
            .collect();
        if !covered.iter().any(|n| names.contains(n)) {
            return (
                false,
                format!(
                    "the license was issued to {}, not this channel",
                    s("licensee")
                ),
            );
        }
        let uses = cw_service_common::strings(e, "uses");
        if !uses.iter().any(|u| u == "online-video") {
            return (false, "the license does not cover online video".into());
        }
        (true, format!("license {} covers this use", s("id")))
    }

    pub(super) fn decide(
        &mut self,
        state: &mut Value,
        claim: &str,
        ctx: &ServiceContext,
    ) -> Vec<ServiceEffect> {
        let Some(c) = self.claims.get(claim).cloned() else {
            return vec![];
        };
        let (covers, why) = self.license_covers(state, &c, ctx.tick);
        let original_ok = c
            .dispute
            .as_ref()
            .is_some_and(|d| d.reason == "public-domain" && c.policy == "track");
        let release = covers || original_ok;
        let mut c = c;
        match c.status.as_str() {
            "disputed" => {
                c.status = if release { "released" } else { "reinstated" }.into();
                c.history.push(Note {
                    tick: ctx.tick,
                    text: if release {
                        format!("{} released the claim: {why}.", c.claimant)
                    } else {
                        format!(
                            "{} reinstated the claim: {why}. You may appeal.",
                            c.claimant
                        )
                    },
                });
            }
            "appealed" => {
                if release {
                    c.status = "released".into();
                    c.history.push(Note {
                        tick: ctx.tick,
                        text: format!("{} released the claim on appeal: {why}.", c.claimant),
                    });
                } else {
                    c.status = "taken-down".into();
                    c.history.push(Note {
                        tick: ctx.tick,
                        text: format!(
                            "{} requested a takedown: {why}. The video was removed and the channel has a copyright strike.",
                            c.claimant
                        ),
                    });
                    if let Some(mut up) = self.uploads.remove(&c.upload) {
                        up.restriction = "removed".into();
                        up.restriction_rule = format!("copyright:{}", c.id);
                        self.strike(&up, "copyright", &c.id, ctx.tick);
                        self.uploads.insert(up.id.clone(), up);
                    }
                }
            }
            _ => return vec![],
        }
        if let Some(d) = c.dispute.as_mut() {
            d.decided = ctx.tick;
        }
        let upload = c.upload.clone();
        self.claims.insert(claim.to_owned(), c);
        if let Some(mut up) = self.uploads.remove(&upload) {
            let effects = self.maybe_publish(state, &mut up, ctx);
            self.sync_item(state, &up);
            self.uploads.insert(upload, up);
            return effects;
        }
        vec![]
    }

    /// An appeal against a guideline action, reviewed on the clock.
    pub fn appeal(
        &mut self,
        channel: &str,
        id: &str,
        explanation: &str,
        ctx: &ServiceContext,
    ) -> std::result::Result<Vec<ServiceEffect>, String> {
        let up = self.owned(channel, id)?;
        if up.restriction.is_empty() || up.restriction_rule.starts_with("copyright:") {
            return Err("there is no guideline action on this video to appeal".into());
        }
        if explanation.trim().chars().count() < 10 {
            return Err("explain the appeal in a sentence or more".into());
        }
        let rule = up.restriction_rule.clone();
        if let Some(s) = self
            .strikes
            .values_mut()
            .find(|s| s.upload == id && s.rule == rule && s.decided == 0)
        {
            if s.appealed != 0 {
                return Err("this decision was already appealed".into());
            }
            s.appealed = ctx.tick;
            s.appeal = explanation.trim().to_owned();
            s.status = "appealed".into();
        } else {
            // An age restriction or limited ads is not a strike; the appeal is kept as one
            // that never counted.
            self.next_strike = self.next_strike.max(1);
            let sid = format!("strike-{}", self.next_strike);
            self.next_strike += 1;
            self.strikes.insert(
                sid.clone(),
                Strike {
                    id: sid,
                    channel: channel.to_owned(),
                    upload: id.to_owned(),
                    kind: "review".into(),
                    rule,
                    status: "appealed".into(),
                    issued: ctx.tick,
                    appeal: explanation.trim().to_owned(),
                    appealed: ctx.tick,
                    ..Strike::default()
                },
            );
        }
        Ok(vec![schedule(
            self.policy.appeal_review_us,
            format!("{TOKEN}appeal:{id}"),
        )])
    }

    pub(super) fn appeal_reviewed(
        &mut self,
        state: &mut Value,
        id: &str,
        ctx: &ServiceContext,
    ) -> Vec<ServiceEffect> {
        let Some(mut up) = self.uploads.remove(id) else {
            return vec![];
        };
        let rule = self
            .rules
            .iter()
            .find(|r| r.id == up.restriction_rule)
            .cloned();
        let strike = self
            .strikes
            .values()
            .find(|s| s.upload == id && s.status == "appealed")
            .map(|s| s.id.clone());
        let appeal_text = strike
            .as_ref()
            .and_then(|s| self.strikes.get(s))
            .map(|s| s.appeal.clone())
            .unwrap_or_default();
        let hay = format!("{}\n{}", up.searchable(), appeal_text);
        let granted = rule
            .as_ref()
            .is_some_and(|r| r.context.iter().any(|c| text::has_phrase(&hay, c)));
        if let Some(s) = strike.and_then(|s| self.strikes.get_mut(&s)) {
            s.decided = ctx.tick;
            s.status = if granted { "overturned" } else { "upheld" }.into();
        }
        let mut effects = vec![];
        if granted {
            up.restriction.clear();
            up.restriction_rule.clear();
            effects.extend(self.maybe_publish(state, &mut up, ctx));
        }
        self.sync_item(state, &up);
        self.uploads.insert(id.to_owned(), up);
        effects
    }

    pub fn payment_settings(
        &mut self,
        channel: &str,
        form: &Value,
    ) -> std::result::Result<(), String> {
        let t = |k: &str| cw_service_common::text(form, k).trim().to_owned();
        let (payee, bank, routing, account) =
            (t("payee"), t("bank_name"), t("routing"), t("account"));
        if payee.is_empty() || bank.is_empty() {
            return Err("the payee's legal name and the bank's name are required".into());
        }
        if !routing_ok(&routing) {
            return Err(format!("{routing:?} is not a valid ABA routing number"));
        }
        if !(4..=17).contains(&account.len()) || !account.chars().all(|c| c.is_ascii_digit()) {
            return Err("the account number is 4 to 17 digits".into());
        }
        let p = self.partner(channel);
        p.payee = payee;
        p.bank_name = bank;
        p.routing = routing;
        p.account = account;
        Ok(())
    }

    /// The daily timer: count every whole day since the last count, close months and pay.
    pub(super) fn rollup(&mut self, state: &mut Value, ctx: &ServiceContext) -> Vec<ServiceEffect> {
        let today = ctx.tick / DAY_US;
        let mut effects = vec![];
        while self.rollup_day < today {
            let d = self.rollup_day;
            self.count_day(state, d, ctx);
            self.rollup_day += 1;
            let before = civil::civil(d * DAY_US);
            let after = civil::civil((d + 1) * DAY_US);
            if before.month_key() != after.month_key() {
                let key = before.month_key();
                for p in self.partners.values_mut() {
                    if let Some(m) = p.months.get_mut(&key) {
                        if !m.finalized {
                            m.finalized = true;
                            p.balance_cents += m.estimated_cents;
                        }
                    }
                }
            }
            if after.day == self.policy.payout_day {
                effects.extend(self.pay(ctx));
            }
        }
        effects.push(schedule(
            (today + 1) * DAY_US - ctx.tick,
            format!("{TOKEN}day"),
        ));
        effects
    }

    fn count_day(&mut self, state: &mut Value, d: u64, ctx: &ServiceContext) {
        let start = d * DAY_US;
        let end = start + DAY_US;
        let label = {
            let c = civil::civil(start);
            format!("{:04}-{:02}-{:02}", c.year, c.month, c.day)
        };
        let month = civil::civil(start).month_key();
        let ids: Vec<String> = self.uploads.keys().cloned().collect();
        let seed = ctx.seed.to_string();
        for id in ids {
            let up = &self.uploads[&id];
            if up.published_at == 0 || up.published_at >= end {
                continue;
            }
            if state["items"].get(&id).is_none() {
                continue;
            }
            let subs = state["channels"][&up.channel]["subscribers"]
                .as_u64()
                .unwrap_or(0);
            let age = d.saturating_sub(up.published_at / DAY_US);
            let h = fnv(&[&ctx.instance, &seed, &id, &d.to_string()]);
            let base = subs * self.policy.reach_bps / 10_000 + 20;
            let mut views = base * 8 / (8 + 3 * age) * (80 + h % 41) / 100;
            if up.published_at > start {
                views = views * (end - up.published_at) / DAY_US;
            }
            if up.visibility == "unlisted" {
                views /= 20;
            }
            if up.restriction == "age" {
                views = views * 6 / 10;
            }
            let retention = 3_500
                + (h >> 8) % 2_000
                + if up.chapters.is_empty() { 0 } else { 600 }
                + if up.captions.is_empty() { 0 } else { 300 };
            let watch_ms = views * up.duration_ms * retention / 10_000;
            let ads = up.ads(self);
            let cpm = match ads {
                "on" | "claimed" if up.made_for_kids == "yes" => self.policy.kids_cpm_cents,
                "on" | "claimed" => self.policy.cpm_cents,
                "limited" => self.policy.cpm_cents / 4,
                _ => 0,
            };
            let monetized = if cpm == 0 {
                0
            } else {
                views * self.policy.fill_bps / 10_000
            };
            let gross = monetized * cpm / 1000;
            let share = gross * self.policy.creator_share_bps / 10_000;
            let (creator, claimant) = if ads == "claimed" {
                (0, share)
            } else {
                (share, 0)
            };
            let channel = up.channel.clone();
            let up = self.uploads.get_mut(&id).expect("listed above");
            up.stats.views += views;
            up.stats.watch_ms += watch_ms;
            up.stats.monetized += monetized;
            up.stats.gross_cents += gross;
            up.stats.creator_cents += creator;
            up.stats.claimant_cents += claimant;
            let day = up.stats.days.entry(label.clone()).or_default();
            day.views += views;
            day.watch_ms += watch_ms;
            day.gross_cents += gross;
            day.creator_cents += creator;
            if let Some(v) = state["items"][&id].get_mut("views") {
                *v = json!(v.as_u64().unwrap_or(0) + views);
            }
            if creator > 0 {
                self.partner(&channel)
                    .months
                    .entry(month.clone())
                    .or_default()
                    .estimated_cents += creator;
            }
        }
    }

    pub(super) fn pay(&mut self, ctx: &ServiceContext) -> Vec<ServiceEffect> {
        let threshold = self.policy.threshold_cents;
        let due: Vec<String> = self
            .partners
            .values()
            .filter(|p| p.balance_cents >= threshold && routing_ok(&p.routing))
            .map(|p| p.channel.clone())
            .collect();
        let mut effects = vec![];
        for channel in due {
            self.next_payout = self.next_payout.max(1);
            let id = format!("pay-{}", self.next_payout);
            self.next_payout += 1;
            let p = self.partners.get_mut(&channel).expect("listed above");
            let amount = p.balance_cents;
            p.balance_cents = 0;
            let period: Vec<String> = p
                .months
                .iter()
                .filter(|(_, m)| m.finalized && m.estimated_cents > 0)
                .map(|(k, _)| k.clone())
                .collect();
            let trace = format!(
                "{}{:07}",
                &p.routing[..8.min(p.routing.len())],
                fnv(&[&ctx.instance, &id]) % 10_000_000
            );
            let mut payout = Payout {
                id: id.clone(),
                channel: channel.clone(),
                amount_cents: amount,
                period,
                payee: p.payee.clone(),
                routing: p.routing.clone(),
                account: p.account.clone(),
                created: ctx.tick,
                status: "issued".into(),
                trace: trace.clone(),
                note: String::new(),
            };
            if !self.policy.payout_url.is_empty() {
                let body = json!({
                    // The bank's ACH origination fields: a PPD credit from the
                    // platform's account to the creator's.
                    "account": self.policy.payout_account,
                    "direction": "credit",
                    "routing": payout.routing,
                    "account_number": payout.account,
                    "name": payout.payee,
                    "amount_cents": amount,
                    "description": "PAYOUT",
                    "memo": format!("{} payment {}", self.policy.payer, id),
                    "originator": self.policy.payer,
                    "sec": "PPD",
                    "trace": trace,
                });
                let mut request = HttpRequest::get(&self.policy.payout_url);
                request.method = "POST".into();
                request
                    .headers
                    .insert("content-type".into(), "application/json".into());
                request.body = serde_json::to_vec(&body).unwrap_or_default();
                // The platform pays as itself, under its origination agreement with
                // its bank, whoever's visit brought the payout day round.
                effects.push(ServiceEffect::HttpAsService {
                    request,
                    reply_token: format!("{TOKEN}payout:{id}"),
                });
                payout.status = "sent".into();
            }
            self.payouts.insert(id, payout);
        }
        effects
    }

    pub(super) fn payout_answered(&mut self, id: &str, result: &ServiceEffectResult) {
        let Some(p) = self.payouts.get_mut(id) else {
            return;
        };
        let (ok, note) = match result {
            ServiceEffectResult::Http { result: Ok(r) } if r.status < 300 => (
                true,
                serde_json::from_slice::<Value>(&r.body)
                    .ok()
                    .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_owned))
                    .map(|id| format!("accepted by the bank as {id}"))
                    .unwrap_or_else(|| "accepted by the bank".into()),
            ),
            ServiceEffectResult::Http { result: Ok(r) } => (
                false,
                serde_json::from_slice::<Value>(&r.body)
                    .ok()
                    .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
                    .unwrap_or_else(|| format!("the bank answered {}", r.status)),
            ),
            ServiceEffectResult::Http { result: Err(e) } => (false, e.message.clone()),
            _ => return,
        };
        p.status = if ok { "paid" } else { "returned" }.into();
        p.note = note;
        if !ok {
            let (channel, amount) = (p.channel.clone(), p.amount_cents);
            self.partner(&channel).balance_cents += amount;
        }
    }
}
