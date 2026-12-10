//! The wholesale marketplace's account pages ("My Alibaba") and a store's own pages. Every
//! one of them carries the account menu, `side`: `side-dashboard`, `side-messages`,
//! `side-orders` (`side-all-orders`, `side-refunds`, `side-reviews`, `side-coupons`,
//! `side-tax`), `side-payment` (`side-transactions`, `side-chargebacks`, `side-terms`), `side-rfq`, `side-saved`,
//! `side-logistics`, `side-dropshipping`, `side-more`, `side-settings`, `side-seller`.
//!
//! The messenger: `inbox-group`, `inbox-actions`, `inbox-search` (`inbox-q`), `inbox-all`,
//! `inbox-unread`, `inbox-filter`, `read-all`, `conv-<id>` (a button: unread count, name,
//! date, company, last line), `chat-who`, `chat-co`, `chat-profile`, `msg-<id>` (`-from`,
//! `-text`, `-state`, `-translate`, `-tr`, `recall-<id>`), `notice`,
//! `compose`/`compose-text`/`compose-go`, `ai-banner`, `ai-start`; a thread's files, cards,
//! replies, marks, panels and group are `wholesale_chat.rs`'s, which lists their ids. Orders:
//! `st-all|unpaid|to-ship|to-receive|in-dispute|completed`, `o-<id>` (`-id`, `-t`, `-s`, `-step`,
//! `-p`, `-with`, and `-kind` on a sample or a dropshipping order), `start`; one order's
//! `lead`, `status`, `meta`, `it-0` (`-n`, `-q`, `-p`), `total`, `protect`, `ev-<n>` and
//! everything else on its page: see `wholesale_trade/view.rs`, which also draws the refunds,
//! reviews, logistics and inspection pages and lists their ids. Requests for quotation,
//! quotes and dropshipping are in `wholesale_source_view.rs`, which lists their ids.
//! Coupons: `cp-coupons`, `cp-credit`, `cp-available`,
//! `cp-used`, `cp-expired`, `coupon-<id>`, `collect-<id>`. Transactions: `tx-all`,
//! `tx-payment`, `tx-refund`, `tx-<n>` (`-when`, `-ref`, `-payee`, `-method`, `-amount`).
//! Payment terms: `terms-limit`, `terms-owed`, `owed-<order>` (`repay-<order>`).
//! More services: `more-terms`, `more-inspection`.
//! Settings: `settings` (`set-name`, `set-company`, `set-country`,
//! `set-postcode`, `set-email`, `set-method`). Tax: `tax` (`tax-id`), `tax-status`.
//! A store (its other pages are in `wholesale_store.rs`): `store-level`,
//! `kpi-listings|unread|inquiries|to-ship|disputes|reviews|quotations|rfq|notices|points|watching|funds`
//! (`-n`), `seller-orders|analytics|page|membership|history|profile`, `li-<id>` (`-t`,
//! `-price`, `-moq`, `-stock`, `-score`, `-state`, `-edit`), `li-new`, `score`, `tip-<n>`,
//! `edit` (`edit-title`, `edit-category`, `edit-keywords`, `edit-description`, `edit-unit`,
//! `edit-moq`, `edit-price`, `edit-qty2`, `edit-price2`, `edit-qty3`, `edit-price3`,
//! `edit-stock` when the listing has no variant, `edit-lead`, `edit-sample-price`,
//! `edit-sample-max`), `delist`, `relist`, `variants-n`, `var-<variant>` (`-name`, `-extra`,
//! `-stock`), `unvar-<variant>`, `addvar` (`addvar-name`, `addvar-extra`, `addvar-stock`),
//! `to-monitor`, `to-analytics`, `hist-<n>`, `new` (the same fields as `edit`, as `new-…`),
//! `open` (`open-name`, `open-location`), `answer-<product>-<review>`.
use crate::view::count;
use crate::wholesale::{
    date, listing_history, stamp, summary, ChatMessage, Conversation, CLOSED, COMPLETED, STATUSES,
};
use crate::wholesale_store::{plain, score};
use crate::wholesale_view::{range, spaced, thousands, WView};
use crate::{money, Order, Product};
use cw_protocol::{HttpResponse, Result};
use cw_service_common as web;
use cw_service_common::html::{
    button, div, el, empty, form, fragment, hidden, href, label, span, text, text_input, Html,
};

const MESSENGER: &str = "/message/messenger.htm";
const ORDERS: &str = "/order/list.htm";
const REVIEWS: &str = "/review/reviewList.htm";
const COUPONS: &str = "/coupon/buyer_coupon_list.htm";
const TRANSACTIONS: &str = "/buyer/wallet/transactionLocalization.html";
const LOGISTICS: &str = "/buyer/luyou/blg/buyer_market_list.htm";
const DROPSHIPPING: &str = "/buyer/dropshipping/products";
const MORE: &str = "/luyou/oa/supplement.htm";

pub(crate) fn status_slug(status: &str) -> &'static str {
    STATUSES
        .iter()
        .find(|(_, _, held)| held.contains(&status))
        .map_or("other", |(slug, ..)| slug)
}

impl WView<'_> {
    /// An account page: the account menu beside the page's own content.
    pub(crate) fn desk(
        &self,
        title: &str,
        page_class: &str,
        body: Vec<Html>,
    ) -> Result<HttpResponse> {
        let item = |id: &str, url: &str, text: &str| self.lnk(id, url, text).class("item");
        let sub = |id: &str, url: &str, text: &str| self.lnk(id, url, text).class("item sub");
        let side = el("nav")
            .id("side")
            .class("side")
            .attr("aria-label", "My Alibaba")
            .child(item("side-dashboard", "/account", "Dashboard"))
            .child(item("side-messages", MESSENGER, "Messages"))
            .child(item("side-orders", ORDERS, "Orders"))
            .child(sub(
                "side-all-orders",
                "/order/list.htm?status=all",
                "All orders",
            ))
            .child(sub(
                "side-refunds",
                "/refund/list.htm",
                "Refunds & after-sales",
            ))
            .child(sub("side-reviews", REVIEWS, "Reviews"))
            .child(sub("side-coupons", COUPONS, "Coupons & credit"))
            .child(sub("side-tax", "/tax", "Tax information"))
            .child(item(
                "side-payment",
                "/buyer/wallet/transactionLocalization.html?show=overview",
                "Payment",
            ))
            .child(sub("side-transactions", TRANSACTIONS, "All transactions"))
            .child(sub("side-chargebacks", "/chargebacks", "Chargebacks"))
            .child(sub(
                "side-terms",
                "/payment/terms",
                "Pay Later for Business",
            ))
            .child(item("side-rfq", "/rfq/list.htm", "Requests for quotation"))
            .child(item("side-saved", "/favorites", "Saved & history"))
            .child(item("side-logistics", LOGISTICS, "Logistics services"))
            .child(item("side-dropshipping", DROPSHIPPING, "Dropshipping"))
            .child(item("side-more", MORE, "More services"))
            .child(item(
                "side-settings",
                "/account/settings",
                "Account settings",
            ))
            .child(if self.store.is_some() {
                item("side-seller", "/seller", "Explore seller site")
            } else {
                item("side-seller", "/seller/start", "Explore seller site")
            });
        let _ = page_class;
        self.document(
            title,
            "desk",
            "",
            vec![div("desk")
                .child(side)
                .child(div("desk-main").children(body))],
        )
    }
    /// A row of tabs; `on` is the one this page is.
    pub(crate) fn tabs(&self, id: &str, items: &[(String, String, String)], on: &str) -> Html {
        div("tabs")
            .id(id)
            .attr("role", "tablist")
            .each(items.iter(), |(tab_id, url, text)| {
                self.lnk(tab_id, url, text.as_str())
                    .class("tab")
                    .attr("role", "tab")
                    .attr("aria-selected", if tab_id == on { "true" } else { "false" })
                    .when(tab_id == on, |t| t.class("on"))
            })
    }
    pub(crate) fn events(lines: &[crate::OrderEvent], names: impl Fn(&str) -> String) -> Html {
        el("ol")
            .class("events")
            .each(lines.iter().enumerate(), |(n, e)| {
                // The id is on a span: a list item's own entry carries its bullet.
                el("li").child(span("").id(format!("ev-{n}")).text(format!(
                    "{} · {} · {}",
                    stamp(e.tick),
                    e.what,
                    names(&e.by)
                )))
            })
    }

    // ---- saved, history, the dashboard, settings ----------------------------------
    pub(crate) fn saved(&self) -> Result<HttpResponse> {
        let s = self.s;
        let pick = |ids: Option<&Vec<String>>| -> Vec<&Product> {
            ids.into_iter()
                .flatten()
                .filter_map(|id| s.listing_for(self.actor, id))
                .collect()
        };
        let products = pick(s.favorites.get(self.actor));
        let history = pick(s.viewed.get(self.actor));
        let suppliers: Vec<_> = s
            .followed
            .get(self.actor)
            .into_iter()
            .flatten()
            .filter_map(|id| s.suppliers.get(id))
            .collect();
        let suppliers_only = self.q("show") == "suppliers";
        let here_url = if suppliers_only {
            "/favorites?show=suppliers"
        } else {
            "/favorites"
        };
        let page_url = |pg: &str| href(here_url, &[("pg", pg)]);
        let mut body = vec![el("h1").id("lead").class("lead").text(format!(
            "{} · {}",
            count(products.len(), "favorite product"),
            count(suppliers.len(), "favorite supplier")
        ))];
        if !products.is_empty() && !suppliers_only {
            body.push(self.grid("favs", products, "p"));
        }
        body.extend(
            suppliers
                .into_iter()
                .map(|x| self.supplier_card(x, &page_url)),
        );
        if !suppliers_only {
            body.push(el("h2").class("lead").text("History"));
            if history.is_empty() {
                body.push(
                    el("p")
                        .id("history-empty")
                        .class("empty")
                        .text("Listings you open are kept here."),
                );
            } else {
                body.push(self.grid("history", history, "h"));
            }
        }
        self.desk("Saved & history", "saved", body)
    }
    fn kpi(&self, id: &str, url: &str, n: u64, text: &str) -> Html {
        self.a(&format!("kpi-{id}"), url)
            .class("kpi")
            .child(span("n").id(format!("kpi-{id}-n")).text(n.to_string()))
            .text(" ")
            .child(span("l").text(text))
    }
    pub(crate) fn account(&self) -> Result<HttpResponse> {
        let s = self.s;
        let orders = s.trade_orders(self.actor, false);
        let open = orders
            .iter()
            .filter(|o| o.status != COMPLETED && o.status != CLOSED)
            .count();
        let saved = s.favorites.get(self.actor).map_or(0, Vec::len)
            + s.followed.get(self.actor).map_or(0, Vec::len);
        let coupons = s
            .wallet(self.actor, self.tick)
            .iter()
            .filter(|(_, state)| *state == "available")
            .count();
        self.desk(
            "Dashboard",
            "account",
            vec![
                el("h1")
                    .id("lead")
                    .class("lead")
                    .text(format!("Welcome back, {}", s.person(self.actor))),
                div("kpis")
                    .child(self.kpi(
                        "unread",
                        "/message/messenger.htm?filter=unread",
                        s.unread_total(self.actor) as u64,
                        "Unread messages",
                    ))
                    .child(self.kpi(
                        "orders",
                        "/order/list.htm?f=open",
                        open as u64,
                        "Open orders",
                    ))
                    .child(self.kpi(
                        "review",
                        "/review/reviewList.htm?f=todo",
                        s.to_review(self.actor, self.tick).len() as u64,
                        "Orders to review",
                    ))
                    .child(self.kpi(
                        "rfq",
                        "/rfq/list.htm?f=mine",
                        s.inquiries_of(self.actor, false).len() as u64,
                        "Requests for quotation",
                    ))
                    .child(self.kpi("saved", "/favorites?f=saved", saved as u64, "Saved"))
                    .child(self.kpi(
                        "coupons",
                        "/coupon/buyer_coupon_list.htm?f=mine",
                        coupons as u64,
                        "Coupons to use",
                    ))
                    .child(self.kpi(
                        "owed",
                        "/payment/terms?f=owed",
                        s.owed(self.actor) / 100,
                        "Dollars owed on payment terms",
                    ))
                    .child(self.kpi(
                        "freight",
                        "/buyer/luyou/blg/buyer_market_list.htm?f=mine",
                        s.freight_of(self.actor).len() as u64,
                        "Freight orders",
                    )),
            ],
        )
    }
    pub(crate) fn settings(&self) -> Result<HttpResponse> {
        let a = self.s.accounts.get(self.actor).cloned().unwrap_or_default();
        let field = |id: &str, name: &str, text: &str, value: &str| {
            [label(id, text), text_input(id, name, value)]
        };
        self.desk(
            "Account settings",
            "settings",
            vec![
                el("h1").id("lead").class("lead").text("Account settings"),
                el("p")
                    .class("sub-lead")
                    .text("A field left empty keeps what it holds."),
                form("settings", "/api/account", "post")
                    .class("stack")
                    .children(field("set-name", "name", "Name", &a.name))
                    .children(field("set-company", "company", "Company", &a.company))
                    .children(field(
                        "set-country",
                        "country",
                        "Country or region",
                        &a.country,
                    ))
                    .children(field(
                        "set-postcode",
                        "postcode",
                        "Deliver to (postal code)",
                        &a.postcode,
                    ))
                    .children(field("set-email", "email", "Email", &a.email))
                    .children(field(
                        "set-method",
                        "payment_method",
                        "Payment method (a label, never a card number)",
                        &a.payment_method,
                    ))
                    .child(button("settings-go", "Save").class("primary")),
            ],
        )
    }
    pub(crate) fn tax(&self) -> Result<HttpResponse> {
        let a = self.s.accounts.get(self.actor).cloned().unwrap_or_default();
        self.desk(
            "Tax information",
            "tax",
            vec![
                el("h1").id("lead").class("lead").text("Tax information"),
                el("p")
                    .id("tax-status")
                    .class("status")
                    .text(if a.tax_status.is_empty() {
                        "No exemption on file".to_owned()
                    } else {
                        format!("{}: certificate {}", a.tax_status, a.tax_id)
                    }),
                form("tax", "/api/account", "post")
                    .class("stack")
                    .child(hidden("next", "tax"))
                    .child(label("tax-id", "Exemption certificate number"))
                    .child(text_input("tax-id", "tax_id", ""))
                    .child(button("tax-go", "Apply").class("primary")),
                self.lnk("tax-rules", "/info/tax-exemption", "How the program works"),
            ],
        )
    }

    // ---- the messenger ------------------------------------------------------------
    /// Who the actor is talking to in a conversation: the supplier's name for the buyer,
    /// the buyer's for the store.
    /// A group chat is known by its name, or by its people when it has none.
    pub(crate) fn other(&self, c: &Conversation, side: &str) -> (String, String) {
        let supplier = self.s.suppliers.get(&c.supplier);
        if !c.members.is_empty() {
            let people = self.chat_people(c).join(", ");
            return if c.title.is_empty() {
                (people, "Group chat".to_owned())
            } else {
                (c.title.clone(), people)
            };
        }
        if side == "buyer" {
            let company = supplier.map_or_else(|| c.supplier.clone(), |x| x.name.clone());
            let contact = supplier
                .map(|x| x.contact.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| company.clone());
            (contact, company)
        } else {
            let company = self
                .s
                .accounts
                .get(&c.buyer)
                .map(|a| a.company.clone())
                .unwrap_or_default();
            (self.s.person(&c.buyer), company)
        }
    }
    pub(crate) fn author(&self, c: &Conversation, m: &ChatMessage) -> String {
        if !m.from.is_empty() {
            return self.s.person(&m.from);
        }
        let supplier = self.s.suppliers.get(&c.supplier);
        match m.side.as_str() {
            "supplier" => supplier
                .map(|x| x.contact.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| self.supplier_name(&c.supplier)),
            _ => self.s.person(&c.buyer),
        }
    }
    fn preview(m: Option<&ChatMessage>, mine: bool) -> String {
        match m {
            None => "No messages yet".to_owned(),
            Some(m) if m.recalled && mine => "You've recalled a message.".to_owned(),
            Some(m) if m.recalled => "This message was recalled.".to_owned(),
            Some(m) => crate::wholesale_chat::preview_of(m)
                .chars()
                .take(80)
                .collect(),
        }
    }
    pub(crate) fn messenger(&self) -> Result<HttpResponse> {
        let s = self.s;
        let (conversation, supplier, filter, translate, group, query, show) = (
            self.q("c"),
            self.q("supplier"),
            self.q("filter"),
            self.q("t"),
            self.q("group"),
            self.q("q"),
            self.q("show"),
        );
        // `?supplier=` is "Chat now": the conversation with that supplier if there is one,
        // else an empty pane whose first message opens it.
        let open = s
            .conversations
            .get(conversation)
            .filter(|c| s.side_in(self.actor, c).is_some())
            .or_else(|| {
                s.conversations
                    .values()
                    .find(|c| c.buyer == self.actor && c.supplier == supplier)
            });
        let fresh = match open {
            None => s
                .suppliers
                .get(supplier)
                .filter(|x| !x.members.iter().any(|m| m == self.actor)),
            Some(_) => None,
        };
        let mut all = s.conversations_of(self.actor);
        let words = query.to_ascii_lowercase();
        all.retain(|c| {
            let side = s.side_in(self.actor, c).unwrap_or("buyer");
            let (who, company) = self.other(c, side);
            let wanted = match filter {
                "unread" => c.unread_for(side) > 0,
                "orders" => s
                    .orders
                    .values()
                    .any(|o| o.buyer == c.buyer && o.supplier == c.supplier),
                _ => true,
            };
            wanted
                && (words.is_empty()
                    || format!("{who} {company}")
                        .to_ascii_lowercase()
                        .contains(&words)
                    || c.messages
                        .values()
                        .any(|m| m.text.to_ascii_lowercase().contains(&words)))
        });
        if group == "company" {
            all.sort_by_key(|c| {
                let side = s.side_in(self.actor, c).unwrap_or("buyer");
                self.other(c, side).1
            });
        }
        let total = s.conversations_of(self.actor).len();
        let inbox = el("section")
            .id("inbox")
            .class("inbox")
            .child(el("h1").text("Inbox"))
            .child(
                div("inbox-tools")
                    .child(self.go(
                        "inbox-group",
                        MESSENGER,
                        &[(
                            "group",
                            if group == "company" {
                                "time"
                            } else {
                                "company"
                            },
                        )],
                        "Group by",
                    ))
                    .child(self.go(
                        "inbox-actions",
                        MESSENGER,
                        &[("show", "actions")],
                        "More actions",
                    ))
                    .when(self.store.is_some(), |n| {
                        n.child(self.go(
                            "chat-settings",
                            "/seller/messenger-settings",
                            &[],
                            "Messenger settings",
                        ))
                    }),
            )
            .when(show == "actions", |n| {
                n.child(self.act(
                    "read-all",
                    "/api/messages/read-all",
                    &[],
                    "Mark all as read",
                ))
            })
            .child(
                form("inbox-search", MESSENGER, "get")
                    .class("compose")
                    .child(
                        text_input("inbox-q", "q", query)
                            .attr("aria-label", "Search conversations")
                            .attr("placeholder", "Search conversations"),
                    )
                    .child(button("inbox-search-go", "Search").class("ghost")),
            )
            .child(
                div("inbox-tools")
                    .child(self.go("inbox-all", MESSENGER, &[("filter", "all")], "All"))
                    .child(self.go("inbox-unread", MESSENGER, &[("filter", "unread")], "Unread"))
                    .child(self.go("inbox-filter", MESSENGER, &[("filter", "orders")], "Filter")),
            )
            .when(group == "company", |n| {
                n.child(el("p").class("fine").text("Grouped by company"))
            })
            .when(filter == "orders", |n| {
                n.child(
                    el("p")
                        .class("fine")
                        .text("Only conversations with an order"),
                )
            })
            .each(all.iter(), |c| {
                let side = s.side_in(self.actor, c).unwrap_or("buyer");
                let (who, company) = self.other(c, side);
                let unread = c.unread_for(side);
                let last = c.last();
                let id = format!("conv-{}", c.id);
                form(&id, MESSENGER, "get")
                    .class("conv")
                    .when(open.is_some_and(|o| o.id == c.id), |n| n.class("on"))
                    .child(hidden("c", &c.id))
                    .child(spaced(
                        button(&format!("{id}-go"), "").class("row"),
                        [
                            if unread > 0 {
                                span("count").text(unread.to_string())
                            } else {
                                empty()
                            },
                            span("who").text(who),
                            span("when").text(last.map_or_else(String::new, |m| date(m.tick))),
                            span("co").text(company),
                            span("last")
                                .text(Self::preview(last, last.is_some_and(|m| m.side == side))),
                        ],
                    ))
            })
            .when(all.is_empty(), |n| {
                n.child(el("p").id("empty").class("empty").text(if total == 0 {
                    "No conversations yet. Use \"Chat now\" on a supplier to start one."
                } else {
                    "No conversation matches."
                }))
            });
        let composer = |target: Html| {
            form("compose", "/api/messages", "post")
                .class("compose")
                .child(target)
                .child(
                    text_input("compose-text", "text", "")
                        .attr("aria-label", "Please enter your message here")
                        .attr("placeholder", "Please enter your message here"),
                )
                .child(button("compose-go", "Send").class("primary"))
        };
        let notice = el("p").id("notice").class("fine").text(format!(
            "Keep chats and transactions on {} to enjoy order protection.",
            s.brand
        ));
        let pane = if let Some(c) = open {
            let side = s.side_in(self.actor, c).unwrap_or("buyer");
            let (who, company) = self.other(c, side);
            // Oldest first, the newest above the message box, as the messenger lists them.
            let mut lines: Vec<&ChatMessage> = c.messages.values().collect();
            lines.sort_by(|a, b| a.tick.cmp(&b.tick).then_with(|| a.id.cmp(&b.id)));
            let names = self.chat_names(c);
            el("section")
                .id("chat")
                .class("chat")
                .child(
                    div("chat-head")
                        .child(el("h2").id("chat-who").text(who))
                        .child(span("co").id("chat-co").text(company))
                        .child(self.lnk(
                            "chat-profile",
                            &format!("/supplier/{}", c.supplier),
                            "Profile",
                        ))
                        .when(c.rating > 0 && side == "supplier", |n| {
                            n.child(
                                span("co")
                                    .id("chat-rating")
                                    .text(format!("The buyer rated the service {} of 5", c.rating)),
                            )
                        }),
                )
                .when(!c.members.is_empty(), |n| {
                    n.child(
                        el("p")
                            .id("chat-members")
                            .class("fine")
                            .text(format!("In this chat: {}", self.chat_people(c).join(", "))),
                    )
                })
                .child(div("lines").each(lines, |m| self.chat_line(c, m, side, translate, &names)))
                .child(notice)
                .children(self.chat_compose(c, side))
        } else if let Some(x) = fresh {
            el("section")
                .id("chat")
                .class("chat")
                .child(
                    div("chat-head")
                        .child(el("h2").id("chat-who").text(if x.contact.is_empty() {
                            x.name.as_str()
                        } else {
                            x.contact.as_str()
                        }))
                        .child(span("co").id("chat-co").text(x.name.as_str()))
                        .child(self.lnk("chat-profile", &format!("/supplier/{}", x.id), "Profile")),
                )
                .child(notice)
                .child(composer(hidden("supplier", &x.id)))
        } else {
            el("section").id("chat").class("chat idle").child(
                el("p")
                    .class("empty")
                    .text("Choose a conversation to read it."),
            )
        };
        self.desk(
            "Messages",
            "messenger",
            vec![
                self.lnk(
                    "ai-banner",
                    "/ai?f=messenger",
                    "Compare suppliers and prices in one question with AI Mode.",
                )
                .class("banner"),
                div("messenger").child(inbox).child(pane).child(
                    el("aside")
                        .id("ai-panel")
                        .class("ai-panel")
                        .child(el("h2").text("Try AI mode in Messenger"))
                        .child(el("h4").text("Compare faster"))
                        .child(el("p").class("fine").text(
                            "One question sets the matching listings side by side at your quantity.",
                        ))
                        .child(el("h4").text("Turn chats into orders"))
                        .child(el("p").class("fine").text(
                            "A supplier's quote in a chat becomes an order with one button.",
                        ))
                        .child(el("h4").text("Never lose track"))
                        .child(el("p").class("fine").text(
                            "Every message, inquiry and quote stays with the conversation.",
                        ))
                        .child(self.go("ai-start", "/ai", &[], "Get started")),
                ),
            ],
        )
    }

    // ---- orders -------------------------------------------------------------------
    pub(crate) fn orders(&self) -> Result<HttpResponse> {
        let s = self.s;
        let as_store = self.q("role") == "seller" && self.store.is_some();
        let status = match self.q("status") {
            "all" => "",
            other => other,
        };
        let url = |status: &str| {
            let mut params = Vec::new();
            if as_store {
                params.push(("role", "seller"));
            }
            if !status.is_empty() {
                params.push(("status", status));
            }
            href(ORDERS, &params)
        };
        let all = s.trade_orders(self.actor, as_store);
        let shown: Vec<&&Order> = all
            .iter()
            .filter(|o| status.is_empty() || status_slug(&o.status) == status)
            .collect();
        let n = |slug: &str| {
            all.iter()
                .filter(|o| slug.is_empty() || status_slug(&o.status) == slug)
                .count()
        };
        let mut tabs = vec![("st-all".to_owned(), url(""), format!("All ({})", n("")))];
        tabs.extend(STATUSES.iter().map(|(slug, text, _)| {
            (
                format!("st-{slug}"),
                url(slug),
                format!("{text} ({})", n(slug)),
            )
        }));
        let on = format!("st-{}", if status.is_empty() { "all" } else { status });
        let mut body = vec![
            el("h1").id("lead").class("lead").text(if as_store {
                "Orders from buyers"
            } else {
                "Your orders"
            }),
            self.tabs("tabs", &tabs, &on),
        ];
        if shown.is_empty() {
            body.push(el("p").id("empty").class("empty").text(if all.is_empty() {
                "No orders yet"
            } else {
                "No orders at this step"
            }));
        }
        // The way back to the catalogue stays under a buyer's orders, empty or not.
        let start =
            (!as_store).then(|| self.lnk("start", "/", "Start sourcing").class("btn solid"));
        body.extend(shown.into_iter().map(|o| {
            let id = format!("o-{}", o.id);
            let with = if as_store {
                format!("Buyer: {}", s.person(&o.buyer))
            } else {
                format!("Supplier: {}", self.supplier_name(&o.supplier))
            };
            self.a(&id, &format!("/order/{}", o.id))
                .class("order")
                .child(
                    span("order-head")
                        .child(
                            span("num")
                                .id(format!("{id}-id"))
                                .text(format!("Order {}", o.id)),
                        )
                        .text(" ")
                        .child(span("status").id(format!("{id}-s")).text(o.status.as_str()))
                        .maybe(o.kind_label().map(|kind| {
                            fragment([text(" "), span("badge").id(format!("{id}-kind")).text(kind)])
                        })),
                )
                .text(" ")
                .child(
                    span("titles").id(format!("{id}-t")).text(
                        o.items
                            .iter()
                            .map(|i| format!("{} × {}", thousands(i.qty), i.title))
                            .collect::<Vec<_>>()
                            .join("; "),
                    ),
                )
                .text(" ")
                .child(span("step").id(format!("{id}-step")).text(s.step(o)))
                .text(" ")
                .child(
                    span("order-foot")
                        .child(
                            span("with")
                                .id(format!("{id}-with"))
                                .text(format!("{with} · {}", date(o.tick))),
                        )
                        .text(" ")
                        .child(
                            span("price")
                                .id(format!("{id}-p"))
                                .text(money(o.due_cents())),
                        ),
                )
        }));
        body.extend(start);
        self.desk("Orders", "orders", body)
    }

    // ---- inquiries, requests for quotation and dropshipping: wholesale_source_view.rs ----

    // ---- reviews, coupons, payments -----------------------------------------------
    pub(crate) fn coupons(&self) -> Result<HttpResponse> {
        let s = self.s;
        let show = match self.q("show") {
            "" => "available",
            other => other,
        };
        let wallet = s.wallet(self.actor, self.tick);
        let top = vec![
            (
                "cp-coupons".to_owned(),
                COUPONS.to_owned(),
                "Coupons".to_owned(),
            ),
            (
                "cp-credit".to_owned(),
                format!("{COUPONS}?show=credit"),
                "Credit".to_owned(),
            ),
        ];
        let mut body = vec![
            el("h1").id("lead").class("lead").text("Coupons and credit"),
            self.tabs(
                "tabs",
                &top,
                if show == "credit" {
                    "cp-credit"
                } else {
                    "cp-coupons"
                },
            ),
        ];
        if show == "credit" {
            let a = s.accounts.get(self.actor).cloned().unwrap_or_default();
            body.push(
                el("p")
                    .id("credit")
                    .class("desc")
                    .text(if a.terms_limit_cents == 0 {
                        "This account has no payment terms.".to_owned()
                    } else {
                        format!(
                            "Payment terms: {} of {} in use, {} days to pay.",
                            money(s.owed(self.actor)),
                            money(a.terms_limit_cents),
                            a.terms_days.max(30)
                        )
                    }),
            );
            body.push(self.lnk(
                "credit-terms",
                "/payment/terms?f=credit",
                "See what is owed",
            ));
            return self.desk("Coupons and credit", "coupons", body);
        }
        let states = vec![
            (
                "cp-available".to_owned(),
                format!("{COUPONS}?show=available"),
                "Available".to_owned(),
            ),
            (
                "cp-used".to_owned(),
                format!("{COUPONS}?show=used"),
                "Used".to_owned(),
            ),
            (
                "cp-expired".to_owned(),
                format!("{COUPONS}?show=expired"),
                "Expired".to_owned(),
            ),
        ];
        body.push(self.tabs("states", &states, &format!("cp-{show}")));
        let held: Vec<_> = wallet.iter().filter(|(_, state)| *state == show).collect();
        if held.is_empty() {
            body.push(el("p").id("empty").class("empty").text("No Coupons"));
        }
        for (c, _) in held {
            body.push(
                div("quote")
                    .id(format!("coupon-{}", c.id))
                    .child(el("b").text(c.title.as_str()))
                    .child(span("fine").text(format!(
                        "On orders of {} or more{}",
                        money(c.min_cents),
                        if c.expires > 0 {
                            format!(" · until {}", date(c.expires))
                        } else {
                            String::new()
                        }
                    ))),
            );
        }
        let offered: Vec<_> = s
            .coupons
            .values()
            .filter(|c| {
                !c.collected.iter().any(|a| a == self.actor)
                    && (c.expires == 0 || c.expires > self.tick)
            })
            .collect();
        if show == "available" && !offered.is_empty() {
            body.push(el("h2").text("Coupons to collect"));
            for c in offered {
                body.push(
                    div("quote")
                        .id(format!("offer-{}", c.id))
                        .child(el("b").text(c.title.as_str()))
                        .child(
                            span("fine")
                                .text(format!("On orders of {} or more", money(c.min_cents))),
                        )
                        .child(self.act(
                            &format!("collect-{}", c.id),
                            &format!("/api/coupons/{}/collect", c.id),
                            &[],
                            "Collect",
                        )),
                );
            }
        }
        self.desk("Coupons and credit", "coupons", body)
    }
    pub(crate) fn transactions(&self) -> Result<HttpResponse> {
        let s = self.s;
        let show = self.q("show");
        let all = s.transactions(self.actor);
        let rows: Vec<_> = all
            .iter()
            .filter(|t| match show {
                "payment" => t.kind == "Payment",
                "refund" => t.kind == "Refund",
                _ => true,
            })
            .collect();
        let tabs = vec![
            (
                "tx-all".to_owned(),
                TRANSACTIONS.to_owned(),
                "All transactions".to_owned(),
            ),
            (
                "tx-payment".to_owned(),
                format!("{TRANSACTIONS}?show=payment"),
                "Payment".to_owned(),
            ),
            (
                "tx-refund".to_owned(),
                format!("{TRANSACTIONS}?show=refund"),
                "Refund".to_owned(),
            ),
        ];
        let on = match show {
            "payment" => "tx-payment",
            "refund" => "tx-refund",
            _ => "tx-all",
        };
        let paid: u64 = all
            .iter()
            .filter(|t| t.kind == "Payment")
            .map(|t| t.amount_cents)
            .sum();
        let back: u64 = all
            .iter()
            .filter(|t| t.kind == "Refund")
            .map(|t| t.amount_cents)
            .sum();
        let mut body = vec![
            el("h1").id("lead").class("lead").text("Payments"),
            el("p").id("overview").class("sub-lead").text(format!(
                "{} paid · {} refunded · {} owed on payment terms",
                money(paid),
                money(back),
                money(s.owed(self.actor))
            )),
            self.tabs("tabs", &tabs, on),
            div("table")
                .id("transactions")
                .child(
                    div("tr head")
                        .child(span("c wide").text("Time sent"))
                        .child(span("c wide").text("Supplier"))
                        .child(span("c").text("Payment method"))
                        .child(span("c").text("Amount"))
                        .child(span("c").text("For")),
                )
                .each(rows.iter().enumerate(), |(n, t)| {
                    let id = format!("tx-{n}");
                    div("tr")
                        .id(id.as_str())
                        .child(span("c wide").id(format!("{id}-when")).text(stamp(t.tick)))
                        .child(
                            span("c wide")
                                .id(format!("{id}-payee"))
                                .text(t.payee.as_str()),
                        )
                        .child(span("c").id(format!("{id}-method")).text(t.method.as_str()))
                        .child(span("c").id(format!("{id}-amount")).text(format!(
                            "{}{}",
                            if t.kind == "Refund" { "+" } else { "-" },
                            money(t.amount_cents)
                        )))
                        .child(span("c").id(format!("{id}-ref")).text(t.reference.as_str()))
                }),
        ];
        if rows.is_empty() {
            body.push(el("p").id("empty").class("empty").text("No data"));
        }
        self.desk("Payments", "transactions", body)
    }
    pub(crate) fn payment_terms(&self) -> Result<HttpResponse> {
        let s = self.s;
        let a = s.accounts.get(self.actor).cloned().unwrap_or_default();
        let owing: Vec<&Order> = s
            .trade_orders(self.actor, false)
            .into_iter()
            .filter(|o| o.paid_with == "terms" && !o.repaid && o.status != CLOSED)
            .collect();
        let mut body = vec![
            el("h1")
                .id("lead")
                .class("lead")
                .text("Payment terms: 30/60 days"),
            el("p")
                .id("terms-limit")
                .class("desc")
                .text(if a.terms_limit_cents == 0 {
                    "This account has no payment terms. A supplier's order is then paid in full \
                     when it is placed."
                        .to_owned()
                } else {
                    format!(
                        "You may owe up to {} at once, and each order has {} days.",
                        money(a.terms_limit_cents),
                        a.terms_days.max(30)
                    )
                }),
            el("p")
                .id("terms-owed")
                .class("status")
                .text(format!("{} owed", money(s.owed(self.actor)))),
        ];
        if owing.is_empty() {
            body.push(el("p").id("empty").class("empty").text("Nothing is owed."));
        }
        for o in owing {
            body.push(
                div("quote")
                    .id(format!("owed-{}", o.id))
                    .child(self.lnk(
                        &format!("owed-{}-order", o.id),
                        &format!("/order/{}", o.id),
                        format!("Order {}", o.id),
                    ))
                    .child(span("price").text(money(o.due_cents())))
                    .child(span("fine").text(format!("due {}", date(o.due))))
                    .child(self.go(
                        &format!("repay-{}", o.id),
                        "/payment/checkout",
                        &[("order", o.id.as_str()), ("for", "repay")],
                        &format!("Repay order {}", o.id),
                    )),
            );
        }
        self.desk("Payment terms", "terms", body)
    }

    // ---- logistics, dropshipping, more services -----------------------------------
    pub(crate) fn more_services(&self) -> Result<HttpResponse> {
        self.desk(
            "More services",
            "more",
            vec![
                el("h1").id("lead").class("lead").text("More services"),
                self.lnk("more-terms", "/payment/terms", "Payment terms: 30/60 days")
                    .class("order"),
                self.lnk("more-inspection", "/inspection", "Product inspection")
                    .class("order"),
            ],
        )
    }
    // ---- a store ------------------------------------------------------------------
    pub(crate) fn start_selling(&self) -> Result<HttpResponse> {
        if let Some(store) = self.store {
            return self.desk(
                "Your store",
                "seller",
                vec![
                    el("h1").id("lead").class("lead").text(store.name.as_str()),
                    self.lnk("to-store", "/seller", "Go to your store")
                        .class("btn solid"),
                ],
            );
        }
        self.desk(
            "Start selling",
            "seller",
            vec![
                el("h1").id("lead").class("lead").text("Start selling"),
                el("p").class("sub-lead").text(
                    "Open a store, list products with a minimum order and a price, and answer \
                     buyers from the same messenger.",
                ),
                form("open", "/api/seller/start", "post")
                    .class("stack")
                    .child(label("open-name", "Company name"))
                    .child(text_input("open-name", "name", ""))
                    .child(label("open-location", "Location (province, country code)"))
                    .child(text_input("open-location", "location", ""))
                    .child(button("open-go", "Open your store").class("primary")),
            ],
        )
    }
    pub(crate) fn seller(&self) -> Result<HttpResponse> {
        let Some(store) = self.store else {
            return web::error(404, "this account runs no store");
        };
        if let Some(closed) = self.closure() {
            return closed;
        }
        let sum = summary(self.s, self.actor, self.tick);
        let n = |k: &str| sum[k].as_u64().unwrap_or(0);
        let words = |k: &str| sum[k].as_str().unwrap_or("-").to_owned();
        self.store_desk(
            &store.name,
            vec![
                el("h1").id("lead").class("lead").text(store.name.as_str()),
                el("p").class("sub-lead").text(format!(
                    "{} {}",
                    store.location,
                    Self::supplier_meta(store)
                )),
                el("p").id("store-level").class("sub-lead").text(format!(
                    "{} · {} · response rate {} · response time {}",
                    match store.badge() {
                        "" => "No membership",
                        badge => badge,
                    },
                    match store.star_level() {
                        0 => "no star rating".to_owned(),
                        stars => format!("{stars} of 5 stars"),
                    },
                    words("response_rate"),
                    words("response_time"),
                )),
                div("kpis")
                    .child(self.kpi("listings", "/seller/products", n("listings"), "Listings"))
                    .child(self.kpi(
                        "unread",
                        "/message/messenger.htm?filter=unread",
                        n("unread_messages"),
                        "Unread messages",
                    ))
                    .child(self.kpi(
                        "inquiries",
                        "/seller/inquiries",
                        n("new_inquiries"),
                        "Inquiries to answer",
                    ))
                    .child(self.kpi(
                        "to-ship",
                        "/order/list.htm?role=seller&status=to-ship",
                        n("orders_to_ship"),
                        "Orders to ship",
                    ))
                    .child(self.kpi(
                        "disputes",
                        "/order/list.htm?role=seller&status=in-dispute",
                        n("orders_in_dispute"),
                        "Orders in dispute",
                    ))
                    .child(self.kpi(
                        "reviews",
                        "/seller/reviews",
                        n("reviews_unanswered"),
                        "Reviews to answer",
                    ))
                    .child(self.kpi(
                        "quotations",
                        "/seller/quotations",
                        n("quotations_open"),
                        "Open quotations",
                    ))
                    .child(self.kpi(
                        "rfq",
                        "/seller/rfq",
                        n("rfq_open"),
                        "Requests open to quote",
                    ))
                    .child(self.kpi(
                        "notices",
                        "/seller/notices",
                        n("notices_unacknowledged"),
                        "Notices to acknowledge",
                    ))
                    .child(self.kpi(
                        "points",
                        "/seller/notices#points",
                        n("penalty_points"),
                        "Penalty points",
                    ))
                    .child(self.kpi(
                        "watching",
                        "/seller/monitor",
                        n("watching"),
                        "Stores watched",
                    ))
                    .child(
                        self.a("kpi-funds", "/seller/funds")
                            .class("kpi")
                            .child(span("n").id("kpi-funds-n").text(money(n("balance_cents"))))
                            .text(" ")
                            .child(span("l").text("Held for the store")),
                    ),
                self.lnk(
                    "seller-orders",
                    "/order/list.htm?role=seller",
                    "All orders from buyers",
                )
                .class("btn"),
                self.lnk("seller-analytics", "/seller/analytics", "Store analytics")
                    .class("btn"),
                self.lnk("seller-page", "/seller/store", "Edit the store page")
                    .class("btn"),
                self.lnk(
                    "seller-membership",
                    "/seller/membership",
                    "Membership and quota",
                )
                .class("btn"),
                self.lnk("seller-history", "/seller/history", "Listing history")
                    .class("btn"),
                self.lnk(
                    "seller-profile",
                    &format!("/supplier/{}", store.id),
                    "View the store as buyers see it",
                )
                .class("btn"),
            ],
        )
    }
    pub(crate) fn listings(&self) -> Result<HttpResponse> {
        let Some(store) = self.store else {
            return web::error(404, "this account runs no store");
        };
        if let Some(closed) = self.closure() {
            return closed;
        }
        let rows: Vec<&Product> = self
            .s
            .products
            .values()
            .filter(|p| p.supplier == store.id)
            .collect();
        let live = rows.iter().filter(|p| p.listed()).count();
        let body = vec![
            el("h1")
                .id("lead")
                .class("lead")
                .text(count(live, "listing")),
            self.lnk("li-new", "/seller/products/new", "Add a listing")
                .class("btn solid"),
            div("table")
                .id("listings")
                .child(
                    div("tr head")
                        .child(span("c wide").text("Product"))
                        .child(span("c").text("Price"))
                        .child(span("c").text("Min. order"))
                        .child(span("c").text("Stock"))
                        .child(span("c").text("Score"))
                        .child(span("c").text("State"))
                        .child(span("c").text("")),
                )
                .each(rows, |p| {
                    let id = format!("li-{}", p.id);
                    div("tr")
                        .id(id.as_str())
                        .child(
                            self.lnk(
                                &format!("{id}-t"),
                                &Self::product_url(&p.id),
                                p.title.as_str(),
                            )
                            .class("c wide"),
                        )
                        .child(span("c").id(format!("{id}-price")).text(range(p)))
                        .child(span("c").id(format!("{id}-moq")).text(format!(
                            "{} {}",
                            thousands(p.min_order()),
                            p.unit_word(p.min_order())
                        )))
                        .child(span("c").id(format!("{id}-stock")).text(thousands(p.stock)))
                        .child(
                            span("c")
                                .id(format!("{id}-score"))
                                .text(score(self.s, p).words()),
                        )
                        .child(span("c").id(format!("{id}-state")).text(if p.listed() {
                            "On sale"
                        } else {
                            "Delisted"
                        }))
                        .child(
                            self.lnk(
                                &format!("{id}-edit"),
                                &format!("/seller/products/{}", p.id),
                                format!("Edit {}", p.title),
                            )
                            .class("c"),
                        )
                }),
        ];
        self.store_desk("Listings", body)
    }
    pub(crate) fn new_listing(&self) -> Result<HttpResponse> {
        if self.store.is_none() {
            return web::error(404, "this account runs no store");
        }
        if let Some(closed) = self.closure() {
            return closed;
        }
        let first = self.s.categories.first().map_or("", |c| c.id.as_str());
        let number = |id: &str, name: &str, value: &str| {
            text_input(id, name, value).attr("inputmode", "numeric")
        };
        self.store_desk(
            "Add a listing",
            vec![
                el("h1").id("lead").class("lead").text("Add a listing"),
                form("new", "/api/seller/products", "post")
                    .class("stack")
                    .child(label("new-title", "Title (at most 128 characters)"))
                    .child(text_input("new-title", "title", "").attr("maxlength", "128"))
                    .child(label("new-category", "Category"))
                    .child(text_input("new-category", "category", first))
                    .child(label("new-keywords", "Keywords, with commas between them"))
                    .child(text_input("new-keywords", "keywords", ""))
                    .child(label("new-description", "Description"))
                    .child(text_input("new-description", "description", ""))
                    .child(label("new-unit", "Unit"))
                    .child(text_input("new-unit", "unit", "piece"))
                    .child(label("new-moq", "Minimum order"))
                    .child(number("new-moq", "moq", "1"))
                    .child(label("new-price", "Unit price at the minimum order (USD)"))
                    .child(text_input("new-price", "price", ""))
                    .child(label("new-qty2", "Second price tier: from this quantity"))
                    .child(number("new-qty2", "qty2", ""))
                    .child(label("new-price2", "Second price tier: unit price (USD)"))
                    .child(text_input("new-price2", "price2", ""))
                    .child(label("new-qty3", "Third price tier: from this quantity"))
                    .child(number("new-qty3", "qty3", ""))
                    .child(label("new-price3", "Third price tier: unit price (USD)"))
                    .child(text_input("new-price3", "price3", ""))
                    .child(label("new-stock", "Stock"))
                    .child(number("new-stock", "stock", ""))
                    .child(label("new-lead", "Lead time in days"))
                    .child(number("new-lead", "lead_days", ""))
                    .child(label(
                        "new-sample-price",
                        "Price of one sample (USD), if offered",
                    ))
                    .child(text_input("new-sample-price", "sample_price", ""))
                    .child(label("new-sample-max", "Most samples one buyer may take"))
                    .child(number("new-sample-max", "sample_max", ""))
                    .child(button("new-go", "List this product").class("primary")),
                el("p").class("fine").text(
                    "A title, a category, a price and a minimum order are required. Variants \
                     are added on the listing's page once it exists.",
                ),
                el("p").class("fine").text(format!(
                    "Categories: {}",
                    self.s
                        .categories
                        .iter()
                        .map(|c| c.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            ],
        )
    }
    pub(crate) fn listing(&self, id: &str) -> Result<HttpResponse> {
        let found = self
            .store
            .and_then(|store| self.s.products.get(id).filter(|p| p.supplier == store.id));
        let Some(p) = found else {
            return web::error(404, "unknown listing");
        };
        if let Some(closed) = self.closure() {
            return closed;
        }
        let number = |id: &str, name: &str, value: String| {
            text_input(id, name, &value).attr("inputmode", "numeric")
        };
        let or_blank = |n: u64| if n == 0 { String::new() } else { n.to_string() };
        let tier = |n: usize| p.price_tiers.get(n);
        let quality = score(self.s, p);
        let mut edit = form("edit", format!("/api/seller/products/{id}"), "post")
            .class("stack")
            .child(label("edit-title", "Title (at most 128 characters)"))
            .child(text_input("edit-title", "title", &p.title).attr("maxlength", "128"))
            .child(label("edit-category", "Category"))
            .child(text_input("edit-category", "category", &p.category))
            .child(label("edit-keywords", "Keywords, with commas between them"))
            .child(text_input(
                "edit-keywords",
                "keywords",
                &p.keywords.join(", "),
            ))
            .child(label("edit-description", "Description"))
            .child(text_input(
                "edit-description",
                "description",
                &p.description,
            ))
            .child(label("edit-unit", "Unit"))
            .child(text_input("edit-unit", "unit", &p.unit_word(1)))
            .child(label("edit-moq", "Minimum order"))
            .child(number("edit-moq", "moq", p.min_order().to_string()))
            .child(label("edit-price", "Unit price at the minimum order (USD)"))
            .child(text_input("edit-price", "price", &plain(p.price_cents)))
            .child(label("edit-qty2", "Second price tier: from this quantity"))
            .child(number(
                "edit-qty2",
                "qty2",
                tier(1).map_or_else(String::new, |t| t.min_qty.to_string()),
            ))
            .child(label("edit-price2", "Second price tier: unit price (USD)"))
            .child(text_input(
                "edit-price2",
                "price2",
                &tier(1).map_or_else(String::new, |t| plain(t.price_cents)),
            ))
            .child(label("edit-qty3", "Third price tier: from this quantity"))
            .child(number(
                "edit-qty3",
                "qty3",
                tier(2).map_or_else(String::new, |t| t.min_qty.to_string()),
            ))
            .child(label("edit-price3", "Third price tier: unit price (USD)"))
            .child(text_input(
                "edit-price3",
                "price3",
                &tier(2).map_or_else(String::new, |t| plain(t.price_cents)),
            ));
        if p.skus.is_empty() {
            edit = edit.child(label("edit-stock", "Stock")).child(number(
                "edit-stock",
                "stock",
                p.stock.to_string(),
            ));
        }
        edit = edit
            .child(label("edit-lead", "Lead time in days"))
            .child(number("edit-lead", "lead_days", or_blank(p.lead_days)))
            .child(label(
                "edit-sample-price",
                "Price of one sample (USD), if offered",
            ))
            .child(text_input(
                "edit-sample-price",
                "sample_price",
                &if p.sample_cents == 0 {
                    String::new()
                } else {
                    plain(p.sample_cents)
                },
            ))
            .child(label("edit-sample-max", "Most samples one buyer may take"))
            .child(number(
                "edit-sample-max",
                "sample_max",
                or_blank(p.sample_max),
            ))
            .child(button("edit-go", "Save listing").class("primary"));
        let mut body = vec![
            el("h1").id("lead").class("lead").text(p.title.as_str()),
            el("p").id("state").class("status").text(if p.listed() {
                "On sale"
            } else {
                "Delisted"
            }),
            el("p").class("sub-lead").text(format!(
                "Buyers see {} · {} sold",
                range(p),
                thousands(p.sold)
            )),
            el("p")
                .id("score")
                .class("sub-lead")
                .text(format!("Product information score {}", quality.words())),
        ];
        if !quality.tips.is_empty() {
            body.push(
                el("ul")
                    .class("tips")
                    .each(quality.tips.iter().enumerate(), |(n, tip)| {
                        el("li").child(span("").id(format!("tip-{n}")).text(tip.as_str()))
                    }),
            );
        }
        body.push(edit);
        body.push(if p.listed() {
            self.act(
                "delist",
                &format!("/api/seller/products/{id}/delist"),
                &[],
                "Delist",
            )
        } else {
            self.act(
                "relist",
                &format!("/api/seller/products/{id}/relist"),
                &[],
                "Relist",
            )
        });
        body.push(self.lnk("as-buyer", &Self::product_url(id), "View the listing"));
        body.push(el("h2").text("Variants"));
        body.push(
            el("p")
                .id("variants-n")
                .class("fine")
                .text(if p.skus.is_empty() {
                    "This listing has no variant: it is sold as one product.".to_owned()
                } else {
                    format!(
                        "{}. The listing's stock, {}, is the sum of its variants'.",
                        count(p.skus.len(), "variant"),
                        thousands(p.stock)
                    )
                }),
        );
        for v in &p.skus {
            let key = format!("var-{}", v.id);
            body.push(
                div("variant")
                    .child(
                        form(
                            &key,
                            format!("/api/seller/products/{id}/variants/{}", v.id),
                            "post",
                        )
                        .class("stack")
                        .child(label(
                            &format!("{key}-name"),
                            format!("Name of variant {}", v.id),
                        ))
                        .child(text_input(&format!("{key}-name"), "name", &v.name))
                        .child(label(
                            &format!("{key}-extra"),
                            format!("Extra price of {} (USD)", v.name),
                        ))
                        .child(text_input(
                            &format!("{key}-extra"),
                            "extra",
                            &plain(v.extra_cents),
                        ))
                        .child(label(
                            &format!("{key}-stock"),
                            format!("Stock of {}", v.name),
                        ))
                        .child(number(
                            &format!("{key}-stock"),
                            "stock",
                            v.stock.to_string(),
                        ))
                        .child(
                            button(&format!("{key}-go"), format!("Save variant {}", v.name))
                                .class("primary"),
                        ),
                    )
                    .child(self.act(
                        &format!("unvar-{}", v.id),
                        &format!("/api/seller/products/{id}/variants/{}/remove", v.id),
                        &[],
                        &format!("Remove variant {}", v.name),
                    )),
            );
        }
        body.push(
            form(
                "addvar",
                format!("/api/seller/products/{id}/variants"),
                "post",
            )
            .class("stack")
            .child(label("addvar-name", "New variant's name"))
            .child(text_input("addvar-name", "name", ""))
            .child(label("addvar-extra", "New variant's extra price (USD)"))
            .child(text_input("addvar-extra", "extra", "0.00"))
            .child(label("addvar-stock", "New variant's stock"))
            .child(number("addvar-stock", "stock", String::new()))
            .child(button("addvar-go", "Add variant").class("primary")),
        );
        body.push(self.lnk(
            "to-monitor",
            &href("/seller/monitor", &[("product", id)]),
            "This listing's changes in the monitor",
        ));
        body.push(self.lnk(
            "to-analytics",
            &href("/seller/analytics", &[("days", "30"), ("product", id)]),
            "This listing's analytics, day by day",
        ));
        body.push(el("h2").text("History"));
        if p.history.is_empty() {
            body.push(
                el("p")
                    .id("history-empty")
                    .class("empty")
                    .text("No change recorded yet."),
            );
        }
        body.push(
            el("ol")
                .class("events")
                .each(p.history.iter().enumerate().rev(), |(n, c)| {
                    el("li").child(span("").id(format!("hist-{n}")).text(format!(
                        "{} · {} · {}",
                        stamp(c.tick),
                        c.what,
                        self.s.person(&c.by)
                    )))
                }),
        );
        if !p.reviews.is_empty() {
            body.push(el("h2").text("Reviews"));
            body.extend(
                p.reviews
                    .iter()
                    .rev()
                    .map(|r| self.review(&p.id, r, true, true)),
            );
        }
        self.store_desk(&p.title, body)
    }
    pub(crate) fn store_reviews(&self) -> Result<HttpResponse> {
        let Some(store) = self.store else {
            return web::error(404, "this account runs no store");
        };
        if let Some(closed) = self.closure() {
            return closed;
        }
        let mut body = vec![el("h1")
            .id("lead")
            .class("lead")
            .text(format!("Reviews of {}", store.name))];
        let mut any = false;
        for p in self.s.products.values().filter(|p| p.supplier == store.id) {
            for r in p.reviews.iter().rev() {
                any = true;
                body.push(
                    self.lnk(
                        &format!("rvp-{}-{}", p.id, r.id),
                        &format!("/seller/products/{}", p.id),
                        p.title.as_str(),
                    )
                    .class("fine"),
                );
                body.push(self.review(&p.id, r, true, true));
            }
        }
        for r in store.reviews.iter().rev() {
            any = true;
            body.push(
                self.lnk(
                    &format!("rvp-store-{}", r.id),
                    &format!("/order/{}", r.order),
                    format!("Order {}, made to a quotation", r.order),
                )
                .class("fine"),
            );
            body.push(self.review("store", r, true, true));
        }
        if !any {
            body.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("No buyer has reviewed an order yet."),
            );
        }
        self.store_desk("Reviews", body)
    }
    pub(crate) fn store_history(&self) -> Result<HttpResponse> {
        if self.store.is_none() {
            return web::error(404, "this account runs no store");
        }
        if let Some(closed) = self.closure() {
            return closed;
        }
        let lines = listing_history(self.s, self.actor);
        let mut body = vec![el("h1").id("lead").class("lead").text("Listing history")];
        if lines.is_empty() {
            body.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("No change recorded yet."),
            );
        }
        body.push(
            el("ol")
                .class("events")
                .each(lines.iter().enumerate(), |(n, line)| {
                    let text = |k: &str| line[k].as_str().unwrap_or_default().to_owned();
                    el("li")
                        .child(self.lnk(
                            &format!("hist-{n}-p"),
                            &format!("/seller/products/{}", text("product")),
                            text("title"),
                        ))
                        .text(" ")
                        .child(span("").id(format!("hist-{n}")).text(format!(
                            "{} · {} · {}",
                            text("at"),
                            text("what"),
                            self.s.person(&text("by"))
                        )))
                }),
        );
        self.store_desk("Listing history", body)
    }
}
