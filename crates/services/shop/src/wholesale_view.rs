//! The wholesale marketplace's pages a buyer shops on: the home page, product and
//! manufacturer search, a listing, a supplier, AI Mode, image search, the cart and the
//! pages that explain a service. The account's pages and a store's are in
//! `wholesale_desk.rs`. One sheet (`wholesale.css`); the seed's theme goes on `<html>` as
//! custom properties.
//!
//! Element ids are the agent API. Chrome: `chrome`, `wordmark`, `deliver`, `locale`,
//! `nav-messages`, `nav-messages-more`, `nav-orders`, `nav-cart`, `nav-account`,
//! `nav-seller`, `tab-ai`, `tab-products`, `tab-manufacturers`, `tab-region`, `hdr-search`
//! (field `hdr-k`, buttons `hdr-search-go` and `hdr-image-go`), `nav-categories`,
//! `nav-manufacturers`, `nav-dropshipping`, `nav-about`, `nav-tax`, `nav-help`, `nav-rfq`,
//! `nav-sell`, `float-messenger`, `foot`. A product card is `p-<id>` (`n-`, `pr-`, `moq-`,
//! `sold-`, `by-<id>` inside the main grid's). The home page: `perk-<n>`, `freq-<n>`,
//! `tile-local`, `tile-quick`, `deals`, `rfq-go`, `rfq-try`, `cat-<id>`, `sub-<n>`,
//! `feat-<category>-<n>`, `all-<category>`, `factories-go`, `fx-<n>`, `ds-tile`, `ds-start`,
//! `ds-how`, `ds-guide`, `about-<n>`, `tax-apply`, `tax-learn`, `help-<n>`. Manufacturer
//! search: `welcome`, `rfq-tile`, `src-<category>`, `pop-<n>`, `sort-<key>`, `fav-products`,
//! `fav-suppliers`, `catl-<category>`, `cats-more`, `f-<capability>`, `region-go`,
//! `sup-<id>` (`-name`, `-rating`, `-response`, `-fav`/`-fav-go`, `-chat`, `-contact`, `-prev`,
//! `-next`, and `sp-<product>`). A listing: `title`, `price`, `tier-<n>` (`-q`, `-p`), `moq`, `stock`,
//! `lead-time`, `picture`, `order`/`order-qty`/`order-go`, `cart`/`cart-qty`/`cart-go`,
//! `inquiry`/`inq-qty`/`inq-text`/`inq-go`, `chat`, `fav`/`fav-go`, `bul-<n>`, `desc`,
//! `assurance`, `supplier-name`, `supplier-meta`, `rev-<id>` (`-t`, `-b`, `-a`, `-reply`).
//! A supplier: `title`, `badge`, `closed`, `banner`, `meta`, `stars`, `response`, `rating`,
//! `cap-<n>`, `certs`, `about`, `intro`, `follow`/`follow-go`, `chat`, `watch`/`watch-go` (a
//! store's member), `grp-<n>` and `grp-<n>-<product>`, `contact`/`contact-text`/`contact-go`. AI Mode: `ask`/`ask-q`/`ask-go`,
//! `turn-<n>` (`-q`, `-a`, `-p-<product>`, `-s-<supplier>`, `-w-<n>`, `-web`). Image search:
//! `upload`/`upload-file`/`upload-go`, `hits`. The cart: `line-<id>` (`-n`, `-q`, `-p`),
//! `rm-<id>`, `checkout`/`checkout-go`; a line of a variant is `line-<id>-<variant>`.
//! What sourcing adds to a listing (its variants, the variant each form is for, a sample
//! order) is listed in `wholesale_source_view.rs`.
use crate::view::{count, pic, stars};
use crate::wholesale::{date, Params, Supplier, CAPABILITIES};
use crate::{money, Product, ShopState};
use cw_protocol::{HttpResponse, Result};
use cw_service_common as web;
use cw_service_common::html::{
    button, div, el, empty, form, hidden, href, label, page, span, text_input, Document, Html,
};

const CSS: &str = concat!(
    include_str!("wholesale.css"),
    include_str!("wholesale_pay.css"),
    include_str!("wholesale_trade.css"),
    include_str!("wholesale_source.css"),
    include_str!("wholesale_chat.css"),
    include_str!("wholesale_store.css"),
);

/// A page that explains a service: its address under `/info/`, its title, what it says,
/// and where its one action leads.
pub(crate) const INFO: &[(&str, &str, &[&str], &str, &str)] = &[
    (
        "how-it-works",
        "How dropshipping works",
        &[
            "Pick products that ship from a local warehouse with a minimum order of one.",
            "Import them to your own store's list and set your retail price; the page shows the margin against the supplier's price.",
            "When your customer orders, place the order here with their address. The supplier dispatches within 48 hours and you never hold stock.",
        ],
        "Start dropshipping",
        "/buyer/dropshipping/products",
    ),
    (
        "integration-guide",
        "Integration guide",
        &[
            "Everything the pages show is also served as JSON to a program that carries the account's session.",
            "GET /api/products and /api/products/<id>: the listings. GET /api/suppliers: the suppliers.",
            "GET /api/orders, /api/inquiries, /api/conversations, /api/transactions, /api/freight: what the account placed and received.",
            "GET /api/seller/summary and /api/seller/history: a store's counts and every change to its listings.",
            "POST /api/orders, /api/messages, /api/inquiries: place an order, send a message, ask for a quote.",
        ],
        "Browse products to sell",
        "/buyer/dropshipping/products",
    ),
    (
        "why",
        "Why source here",
        &[
            "Suppliers show their minimum order, their price by quantity, their response time and their certifications before you write to them.",
            "One request for quotation reaches every supplier that can answer it.",
        ],
        "Find manufacturers",
        "/factory/index.html",
    ),
    (
        "order-protection",
        "Order protection",
        &[
            "Pay through the site and the payment is held until you confirm the goods arrived.",
            "If something is wrong, open a dispute on the order before you confirm receipt. The supplier can refund the order, and the refund shows in your transactions.",
        ],
        "See your orders",
        "/order/list.htm",
    ),
    (
        "trade-shows",
        "Trade shows",
        &[
            "Suppliers present new products by category through the year. Between shows, the newest listings are under Newly released on the manufacturers page.",
        ],
        "See newly released products",
        "/factory/index.html?sort=new",
    ),
    (
        "app",
        "The app",
        &[
            "The site is laid out for a phone as well as a desk: the same address opens the same account, messages and orders.",
        ],
        "Open your messages",
        "/message/messenger.htm",
    ),
    (
        "help",
        "Buyer Help Center",
        &[
            "Orders: an order is Unpaid until you pay, To be shipped until the supplier ships, To be received until you confirm receipt, then Completed.",
            "Messages: a message shows Unread until the other side opens the conversation. You can recall a message you sent.",
            "Refunds: open a dispute on a paid order; a refunded order is Closed.",
        ],
        "Ask a supplier",
        "/message/messenger.htm",
    ),
    (
        "live-chat",
        "Live chat with customer support",
        &[
            "Support for an order starts from the order itself: open it and choose Chat with supplier, or open a dispute if the supplier does not answer.",
        ],
        "See your orders",
        "/order/list.htm",
    ),
    (
        "report-ip",
        "Report IP infringement",
        &[
            "If a listing uses your trademark, design or copyright, write to its supplier from the listing with the registration it infringes, and keep the conversation here so the site holds the record.",
        ],
        "Search listings",
        "/trade/search",
    ),
    (
        "report-violation",
        "Report a violation",
        &[
            "A listing that is not what it says, or a supplier that asks to be paid outside the site, can be reported from your conversation with them: the messages are kept.",
        ],
        "Open your messages",
        "/message/messenger.htm",
    ),
    (
        "rating-rules",
        "Rating Rules",
        &[
            "A review belongs to a completed order, and each order can be reviewed once.",
            "A review shows on the listing with your account's name and counts toward the supplier's rating.",
            "The supplier can answer a review; the answer shows under it.",
        ],
        "See your reviews",
        "/review/reviewList.htm",
    ),
    (
        "tax-exemption",
        "Tax exemption program",
        &[
            "Send your exemption certificate's number once. While it is under review your orders are charged as before.",
        ],
        "Apply now",
        "/tax",
    ),
    (
        "secure-payments",
        "Secure payments",
        &[
            "An order is paid to the site, by the account's payment method or on its payment terms, and the supplier is paid when you confirm receipt.",
            "Every payment and refund is listed under Payment, with the order it belongs to.",
        ],
        "See your transactions",
        "/buyer/wallet/transactionLocalization.html",
    ),
    (
        "guaranteed-delivery",
        "Guaranteed delivery",
        &[
            "Each listing states its lead time, and a shipped order carries its tracking number.",
            "If an order has not arrived, open a dispute on it instead of confirming receipt.",
        ],
        "See your orders",
        "/order/list.htm",
    ),
    (
        "money-back",
        "Money-back guarantee",
        &[
            "A supplier that accepts a dispute refunds the order in full. The refund is a transaction of its own and the order is then Closed.",
        ],
        "See refunds",
        "/refund/list.htm",
    ),
    (
        "after-sales",
        "After-sales protections",
        &[
            "A dispute is opened on a paid order before receipt is confirmed. After that, write to the supplier from the order, and leave a review the supplier can answer.",
        ],
        "See your reviews",
        "/review/reviewList.htm",
    ),
    (
        "policies",
        "Policies and rules",
        &[
            "Listings state a real minimum order and a price for each quantity.",
            "Payments stay on the site; a supplier may not ask to be paid elsewhere.",
            "Reviews belong to completed orders, one an order.",
        ],
        "Read the rating rules",
        "/info/rating-rules",
    ),
    (
        "about",
        "About this marketplace",
        &[
            "A simulated marketplace between companies. The suppliers are invented, nothing ships and no one is paid.",
        ],
        "Start sourcing",
        "/",
    ),
];
/// The help centre's entries on the home page: the link's words and where it leads.
const HELP: &[(&str, &str)] = &[
    ("Buyer Help Center", "/info/help"),
    ("Live chat with customer support", "/info/live-chat"),
    ("File a trade dispute", "/refund/list.htm"),
    ("Refunds & after-sales", "/refund/list.htm?show=refunded"),
    ("Report IP infringement", "/info/report-ip"),
    ("Report a violation", "/info/report-violation"),
];

/// `node` with `parts` as its children and a space between them. A link made of several
/// spans is read by an agent as one text, and without the spaces the words run together
/// ("Lin Weitick 0"); the layout drops them, since each span is a block or a flex item.
pub(crate) fn spaced(mut node: Html, parts: impl IntoIterator<Item = Html>) -> Html {
    let mut first = true;
    for part in parts {
        if part == empty() {
            continue;
        }
        if !first {
            node = node.text(" ");
        }
        node = node.child(part);
        first = false;
    }
    node
}
/// `5,600`.
pub(crate) fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
/// `$930K+`, `$4.4M+`: revenue as the site rounds it.
fn revenue(usd: u64) -> String {
    if usd >= 1_000_000 {
        let tenths = usd / 100_000;
        if tenths.is_multiple_of(10) {
            format!("${}M+", tenths / 10)
        } else {
            format!("${}.{}M+", tenths / 10, tenths % 10)
        }
    } else {
        format!("${}K+", usd / 1000)
    }
}
/// `$0.64-1.04`, or one price when every quantity costs the same.
pub(crate) fn range(p: &Product) -> String {
    let (lo, hi) = p.price_range();
    if lo == hi {
        money(lo)
    } else {
        format!("{}-{}", money(lo), money(hi).trim_start_matches('$'))
    }
}
pub(crate) fn min_order(p: &Product) -> String {
    format!(
        "Min. order: {} {}",
        thousands(p.min_order()),
        p.unit_word(p.min_order())
    )
}

pub(crate) struct WView<'a> {
    pub(crate) s: &'a ShopState,
    pub(crate) actor: &'a str,
    pub(crate) store: Option<&'a Supplier>,
    /// The page being rendered, as its address reads, so a link to it can say so.
    here: String,
    /// The world clock now.
    pub(crate) tick: u64,
    p: &'a Params,
}
impl<'a> WView<'a> {
    pub(crate) fn new(
        s: &'a ShopState,
        actor: &'a str,
        here: &str,
        tick: u64,
        p: &'a Params,
    ) -> Self {
        Self {
            s,
            actor,
            store: s.store_of(actor),
            here: here.to_owned(),
            tick,
            p,
        }
    }
    /// A query parameter of this page; empty when it has none.
    pub(crate) fn q(&self, key: &str) -> &'a str {
        self.p.get(key).map_or("", String::as_str)
    }
    /// A link; one that leads to the page it sits on says so.
    pub(crate) fn a(&self, id: &str, url: &str) -> Html {
        el("a")
            .when(!id.is_empty(), |n| n.id(id))
            .attr("href", url)
            .when(url == self.here, |n| n.attr("aria-current", "page"))
    }
    pub(crate) fn lnk(&self, id: &str, url: &str, text: impl Into<String>) -> Html {
        self.a(id, url).text(text)
    }
    /// A button that goes somewhere: a `GET` form with the address's parameters hidden.
    pub(crate) fn go(&self, id: &str, action: &str, fields: &[(&str, &str)], text: &str) -> Html {
        form(id, action, "get")
            .class("go")
            .each(fields.iter(), |(k, v)| hidden(k, v))
            .child(button(&format!("{id}-go"), text).class("ghost"))
    }
    /// A button that does one thing: a `POST` form with nothing to fill in.
    pub(crate) fn act(&self, id: &str, action: &str, fields: &[(&str, &str)], text: &str) -> Html {
        form(id, action, "post")
            .class("go")
            .each(fields.iter(), |(k, v)| hidden(k, v))
            .child(button(&format!("{id}-go"), text).class("primary"))
    }
    pub(crate) fn product_url(id: &str) -> String {
        format!("/product-detail/{id}.html")
    }
    pub(crate) fn chat_url(supplier: &str) -> String {
        href("/message/messenger.htm", &[("supplier", supplier)])
    }
    pub(crate) fn category_title<'b>(&'b self, id: &'b str) -> &'b str {
        self.s
            .categories
            .iter()
            .find(|c| c.id == id)
            .map_or(id, |c| c.title.as_str())
    }
    pub(crate) fn supplier_name(&self, id: &str) -> String {
        self.s
            .suppliers
            .get(id)
            .map_or_else(|| id.to_owned(), |s| s.name.clone())
    }
    /// A supplier's listings as buyers see them.
    pub(crate) fn listings_of(&self, supplier: &str) -> Vec<&'a Product> {
        self.s
            .products
            .values()
            .filter(|p| p.supplier == supplier && p.listed())
            .collect()
    }
    fn account_name(&self) -> String {
        self.s.person(self.actor)
    }
    fn deliver_to(&self) -> String {
        let a = self.s.accounts.get(self.actor);
        let country = a
            .map(|a| a.country.as_str())
            .filter(|c| !c.is_empty())
            .unwrap_or("US");
        match a.map(|a| a.postcode.as_str()).filter(|p| !p.is_empty()) {
            Some(code) => format!("Deliver to: {code}, {country}"),
            None => format!("Deliver to: {country}"),
        }
    }

    // ---- chrome -------------------------------------------------------------------
    /// The page's head. `slim` is an account page's: the bar alone, without the search
    /// box and the sections under it.
    fn header(&self, query: &str, tab: &str, slim: bool) -> Html {
        let unread = self.s.unread_total(self.actor);
        let cart: u64 = self.s.carts.get(self.actor).map_or(0, |c| c.values().sum());
        let (action, field) = match tab {
            "factory" => ("/factory/index.html", "q"),
            "ai" => ("/ai", "q"),
            _ => ("/trade/search", "SearchText"),
        };
        let tab_link = |id: &str, url: &str, text: &str, on: bool| {
            self.lnk(id, url, text)
                .class("tab")
                .when(on, |t| t.class("on"))
        };
        let search = form(
            "hdr-search",
            action,
            if tab == "ai" { "post" } else { "get" },
        )
        .class("search")
        .attr("role", "search")
        .child(
            text_input("hdr-k", field, query)
                .attr("aria-label", "Search Alibaba")
                .attr(
                    "placeholder",
                    match tab {
                        "factory" => "Find manufacturers here",
                        "ai" => "Ask about products, prices and suppliers",
                        _ => "What are you looking for?",
                    },
                ),
        )
        .child(
            button("hdr-image-go", "Image Search")
                .class("img")
                .attr("formaction", "/image-search")
                .attr("formmethod", "get"),
        )
        .child(button("hdr-search-go", "Search").class("go"));
        el("header")
            .id("chrome")
            .class("hdr")
            .child(
                div("bar")
                    .child(
                        self.a("wordmark", "/")
                            .class("logo")
                            .attr("aria-label", self.s.brand.as_str())
                            .text(self.s.brand.as_str()),
                    )
                    .child(span("grow"))
                    .child(span("pill").id("deliver").text(self.deliver_to()))
                    .child(
                        span("pill")
                            .id("locale")
                            .text(format!("English-{}", self.s.currency)),
                    )
                    .child(
                        self.a("nav-messages", "/message/messenger.htm")
                            .class("nav")
                            .child(span("l").text("Messages"))
                            .when(unread > 0, |n| {
                                n.text(" ").child(
                                    span("count").id("nav-messages-n").text(unread.to_string()),
                                )
                            }),
                    )
                    .child(
                        self.lnk(
                            "nav-messages-more",
                            "/message/messenger.htm?filter=unread",
                            "View more",
                        )
                        .class("nav quiet"),
                    )
                    .child(
                        self.lnk("nav-orders", "/order/list.htm", "Orders")
                            .class("nav"),
                    )
                    .child(
                        self.a("nav-cart", "/cart")
                            .class("nav")
                            .child(span("l").text("Cart"))
                            .when(cart > 0, |n| {
                                n.text(" ")
                                    .child(span("count").id("nav-cart-n").text(cart.to_string()))
                            }),
                    )
                    .child(
                        self.lnk("nav-account", "/account", "My Alibaba")
                            .class("nav"),
                    )
                    .child(if self.store.is_some() {
                        self.lnk("nav-seller", "/seller", "My store").class("nav")
                    } else {
                        self.lnk("nav-seller", "/seller/start", "Start selling")
                            .class("nav")
                    }),
            )
            .when(!slim, |h| {
                h.child(
                    div("find")
                        .child(
                            div("tabs")
                                .child(tab_link("tab-ai", "/ai", "AI Mode", tab == "ai"))
                                .child(tab_link(
                                    "tab-products",
                                    "/trade/search",
                                    "Products",
                                    tab == "products",
                                ))
                                .child(tab_link(
                                    "tab-manufacturers",
                                    "/factory/index.html",
                                    "Manufacturers",
                                    tab == "factory",
                                ))
                                .child(tab_link(
                                    "tab-region",
                                    "/region",
                                    "Worldwide",
                                    tab == "region",
                                )),
                        )
                        .child(search),
                )
                .child(
                    el("nav")
                        .class("sub")
                        .attr("aria-label", "Main navigation")
                        .child(self.lnk("nav-categories", "/trade/search", "All categories"))
                        .child(self.lnk(
                            "nav-manufacturers",
                            "/factory/index.html?sort=popular",
                            "Verified manufacturers",
                        ))
                        .child(self.lnk(
                            "nav-dropshipping",
                            "/buyer/dropshipping/products",
                            "Dropshipping",
                        ))
                        .child(self.lnk("nav-about", "/info/about", "About Alibaba.com"))
                        .child(self.lnk("nav-tax", "/info/tax-exemption", "Tax exemption"))
                        .child(self.lnk("nav-help", "/info/help", "Help Center"))
                        .child(self.lnk("nav-rfq", "/rfq/post.htm", "Request for Quotation"))
                        .child(self.lnk("nav-sell", "/seller/start", "Sell on Alibaba.com")),
                )
            })
    }
    /// The page's foot. A shopping page carries the site's own links there (help, order
    /// protection, the tax program, selling); an account page only the messenger button.
    fn footer(&self, site_links: bool) -> Html {
        let unread = self.s.unread_total(self.actor);
        let brand = self.s.brand.as_str();
        let column = |title: &str, links: Vec<Html>| {
            div("ftr-col")
                .child(el("h3").text(title))
                .children(links.into_iter().map(|l| l.class("flink")))
        };
        el("footer")
            .id("foot")
            .class("ftr")
            .child(self.go(
                "float-messenger",
                "/message/messenger.htm",
                &[],
                &if unread > 0 {
                    format!("{unread} Messenger")
                } else {
                    "Messenger".to_owned()
                },
            ))
            .when(site_links, |f| {
                f.child(
                    div("ftr-cols")
                        .child(column(
                            "Help Center",
                            HELP.iter()
                                .enumerate()
                                .map(|(i, (text, url))| self.lnk(&format!("help-{i}"), url, *text))
                                .chain([
                                    self.lnk(
                                        "foot-status",
                                        "/order/list.htm?f=status",
                                        "Check order status",
                                    ),
                                    self.lnk(
                                        "foot-refunds",
                                        "/refund/list.htm?f=refunds",
                                        "Refunds",
                                    ),
                                    self.lnk(
                                        "foot-dispute",
                                        "/refund/list.htm?f=dispute",
                                        "Open a dispute",
                                    ),
                                    self.lnk("foot-chat", "/info/live-chat?f=chat", "Live chat"),
                                    self.lnk(
                                        "foot-messenger",
                                        "/message/messenger.htm?f=foot",
                                        "Messenger",
                                    ),
                                ])
                                .collect(),
                        ))
                        .child(column(
                            "Order protection",
                            vec![
                                self.lnk(
                                    "about-1",
                                    "/info/order-protection?f=about",
                                    "Order protection",
                                ),
                                self.lnk("foot-pay", "/info/secure-payments", "Secure payments"),
                                self.lnk(
                                    "foot-delivery",
                                    "/info/guaranteed-delivery",
                                    "Guaranteed delivery",
                                ),
                                self.lnk("foot-money", "/info/money-back", "Money-back guarantee"),
                                self.lnk(
                                    "foot-after",
                                    "/info/after-sales",
                                    "After-sales protections",
                                ),
                                self.lnk(
                                    "foot-inspect",
                                    "/inspection?f=foot",
                                    "Production monitoring & inspection services",
                                ),
                            ],
                        ))
                        .child(column(
                            &format!("About {brand}"),
                            vec![
                                self.lnk("about-0", "/info/why", format!("Why choose {brand}")),
                                self.lnk("about-2", "/info/app", format!("Get the {brand} app")),
                                self.lnk("foot-rules", "/info/policies", "Policies and rules"),
                                self.lnk("foot-buyers", "/account?f=foot", "For buyers"),
                                self.lnk(
                                    "foot-verified",
                                    "/seller/start?f=verified",
                                    "Become a verified supplier",
                                ),
                            ],
                        ))
                        .child(column(
                            &format!("{brand} Tax Exemption Program"),
                            vec![
                                self.lnk("tax-apply", "/tax", "Apply now"),
                                self.lnk("tax-learn", "/info/tax-exemption", "Learn more"),
                            ],
                        )),
                )
            })
            .child(
                div("legal")
                    .child(span("brand").text(brand))
                    .text(" ")
                    .child(span("tag").text(self.s.tagline.as_str())),
            )
    }
    pub(crate) fn document(
        &self,
        title: &str,
        page_class: &str,
        query: &str,
        main: Vec<Html>,
    ) -> Result<HttpResponse> {
        let t = &self.s.theme;
        let or =
            |v: &Option<String>, fallback: &str| v.clone().unwrap_or_else(|| fallback.to_owned());
        let tab = match page_class {
            "factory" => "factory",
            "ai" => "ai",
            "region" => "region",
            "home" | "results" | "detail" => "products",
            _ => "",
        };
        let doc = Document::new(format!("{title} - {}", self.s.brand))
            .lang("en")
            .stylesheet(CSS)
            .root_style(&format!(
                "--accent: {}; --ink: {}; --muted: {}; --surface: {}; --paper: {}; --content: {}px",
                or(&t.accent, "#ff6600"),
                or(&t.ink, "#222222"),
                or(&t.muted, "#666666"),
                or(&t.surface, "#f4f4f4"),
                or(&t.background, "#ffffff"),
                t.content_width.unwrap_or(1200).clamp(320, 1600)
            ))
            .body_class(&format!("page-{page_class}"))
            .body([
                el("p").id("sim-notice").class("sim").text(
                    "Simulation. This is not the real alibaba.com: the suppliers, buyers and \
                     listings are invented, nothing ships and no one is paid.",
                ),
                match self.s.security.banner(self.actor) {
                    Some(n) => spaced(
                        self.a("enforcement", "/account/notices").class("enforce"),
                        [
                            el("b").text(if n.kind == crate::wholesale_guard::RESTRICTION {
                                "Account restricted"
                            } else {
                                "Risk-control warning"
                            }),
                            span("").text(n.reason.as_str()),
                        ],
                    ),
                    None => empty(),
                },
                self.header(query, tab, page_class == "desk"),
                el("main").id("main").class("wrap").children(main),
                self.footer(!matches!(
                    page_class,
                    "desk" | "ai" | "image" | "info" | "cart"
                )),
            ]);
        page(&doc)
    }

    // ---- cards --------------------------------------------------------------------
    /// A product card. `prefix` is `p` in a page's main grid, whose cards carry the inner
    /// ids; a second row of the same products on a page uses another prefix and none.
    pub(crate) fn card(&self, p: &Product, prefix: &str) -> Html {
        let id = p.id.as_str();
        let supplier = self.s.suppliers.get(&p.supplier);
        let tagged =
            |node: Html, name: &str| node.when(prefix == "p", |n| n.id(format!("{name}-{id}")));
        let info = [
            tagged(span("name"), "n").text(p.title.as_str()),
            if p.local {
                span("badge").text("Local stock")
            } else {
                empty()
            },
            tagged(span("price"), "pr").text(range(p)),
            tagged(span("moq"), "moq").text(min_order(p)),
            if p.sold > 0 {
                tagged(span("sold"), "sold").text(format!("{} sold", thousands(p.sold)))
            } else {
                empty()
            },
            supplier.map_or_else(empty, |s| {
                tagged(span("by"), "by").text(if s.years > 0 {
                    format!("{} yrs {}", s.years, s.location)
                } else {
                    s.name.clone()
                })
            }),
        ];
        // The picture's label repeats the title, so it is kept from the link's text.
        self.a(&format!("{prefix}-{id}"), &Self::product_url(id))
            .class("card")
            .child(pic("", &p.title, "shot").attr("aria-hidden", "true"))
            .child(spaced(span("info"), info))
    }
    pub(crate) fn grid(
        &self,
        id: &str,
        products: impl IntoIterator<Item = &'a Product>,
        prefix: &str,
    ) -> Html {
        div("grid").id(id).each(products, |p| self.card(p, prefix))
    }
    pub(crate) fn supplier_meta(s: &Supplier) -> String {
        let mut parts = Vec::new();
        if s.years > 0 {
            parts.push(format!("{} yrs", s.years));
        }
        if s.staff > 0 {
            parts.push(format!("{}+ staff", thousands(s.staff)));
        }
        if s.area_sqm > 0 {
            parts.push(format!("{}+ m²", thousands(s.area_sqm)));
        }
        if s.revenue_usd > 0 {
            parts.push(revenue(s.revenue_usd));
        }
        parts.join(" ")
    }
    pub(crate) fn supplier_rating(s: &Supplier) -> String {
        let t = s.stars_tenths();
        format!(
            "{}.{}/5 ({})",
            t / 10,
            t % 10,
            count(s.rating_count as usize, "review")
        )
    }
    pub(crate) fn follow_form(&self, id: &str, supplier: &str) -> Html {
        let on = self
            .s
            .followed
            .get(self.actor)
            .is_some_and(|l| l.iter().any(|s| s == supplier));
        form(id, format!("/api/suppliers/{supplier}/favorite"), "post").child(
            button(
                &format!("{id}-go"),
                if on {
                    "Remove favorite supplier"
                } else {
                    "Favorite supplier"
                },
            )
            .class("ghost"),
        )
    }
    /// A supplier as the manufacturer search lists it. `page_url` builds the address of
    /// this page with the card's product pager at another position.
    pub(crate) fn supplier_card(&self, s: &Supplier, page_url: &dyn Fn(&str) -> String) -> Html {
        let id = format!("sup-{}", s.id);
        let own = self.store.is_some_and(|mine| mine.id == s.id);
        let listings = self.listings_of(&s.id);
        // `pg=<supplier>:<n>`: which three of the supplier's listings the card shows.
        let pages = listings.len().div_ceil(3).max(1);
        let at = self
            .q("pg")
            .split_once(':')
            .filter(|(who, _)| *who == s.id)
            .and_then(|(_, n)| n.parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, pages);
        let caps: Vec<&str> = CAPABILITIES
            .iter()
            .filter(|(k, _)| s.capabilities.iter().any(|c| c == k))
            .map(|(_, text)| *text)
            .collect();
        el("article")
            .id(id.as_str())
            .class("sup")
            .child(
                div("sup-head")
                    .child(
                        spaced(
                            self.a(&format!("{id}-name"), &format!("/supplier/{}", s.id))
                                .class("sup-who"),
                            [
                                span("sup-name").text(s.name.as_str()),
                                span("loc").text(s.location.as_str()),
                                span("meta").text(Self::supplier_meta(s)),
                            ],
                        )
                        .when(s.verified, |n| {
                            n.text(" ").child(span("badge").text("Verified"))
                        })
                        .when(!s.verified && !s.badge().is_empty(), |n| {
                            n.text(" ").child(span("badge").text(s.badge()))
                        }),
                    )
                    .when(!own, |h| {
                        h.child(
                            div("sup-acts")
                                .child(self.follow_form(&format!("{id}-fav"), &s.id))
                                .child(
                                    self.lnk(
                                        &format!("{id}-chat"),
                                        &Self::chat_url(&s.id),
                                        "Chat now",
                                    )
                                    .class("btn"),
                                )
                                .child(
                                    self.lnk(
                                        &format!("{id}-contact"),
                                        &format!("/supplier/{}#contact", s.id),
                                        "Contact us",
                                    )
                                    .class("btn solid"),
                                ),
                        )
                    }),
            )
            .child(
                div("sup-body")
                    .child(
                        div("sup-facts")
                            .child(el("h4").text("Rating and reviews"))
                            .child(
                                self.lnk(
                                    &format!("{id}-rating"),
                                    &format!("/supplier/{}#reviews", s.id),
                                    Self::supplier_rating(s),
                                )
                                .class("v"),
                            )
                            .child(el("h4").text("Factory capabilities"))
                            .child(
                                span("v").id(format!("{id}-response")).text(
                                    crate::wholesale_store::response_words(self.s, s, self.tick),
                                ),
                            )
                            .each(caps, |text| span("v").text(text))
                            .child(span("v").text(if s.certifications.is_empty() {
                                "Certifications: none listed".to_owned()
                            } else {
                                format!("Certifications: {}", s.certifications.join(", "))
                            })),
                    )
                    .child(
                        div("sup-shelf")
                            .child(div("sup-items").each(
                                listings.iter().skip((at - 1) * 3).take(3),
                                |p| {
                                    spaced(
                                        self.a(&format!("sp-{}", p.id), &Self::product_url(&p.id))
                                            .class("mini"),
                                        [
                                            pic("", &p.title, "shot").attr("aria-hidden", "true"),
                                            span("price").text(range(p)),
                                            span("moq").text(min_order(p)),
                                        ],
                                    )
                                },
                            ))
                            .when(pages > 1, |n| {
                                let to = |k: usize| page_url(&format!("{}:{k}", s.id));
                                n.child(
                                    div("pager")
                                        .when(at > 1, |d| {
                                            d.child(self.pager_button(
                                                &format!("{id}-prev"),
                                                &to(at - 1),
                                                "Previous",
                                            ))
                                        })
                                        .child(span("at").text(format!("{at}/{pages}")))
                                        .when(at < pages, |d| {
                                            d.child(self.pager_button(
                                                &format!("{id}-next"),
                                                &to(at + 1),
                                                "Next",
                                            ))
                                        }),
                                )
                            }),
                    ),
            )
    }
    /// A `Previous` or `Next` button: a `GET` form carrying the target address's fields.
    fn pager_button(&self, id: &str, url: &str, text: &str) -> Html {
        let (path, query) = url.split_once('?').unwrap_or((url, ""));
        let fields: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        form(id, path, "get")
            .class("go")
            .each(fields.iter(), |(k, v)| hidden(k, v))
            .child(button(&format!("{id}-go"), text).class("ghost"))
    }

    // ---- buying -------------------------------------------------------------------
    pub(crate) fn home(&self) -> Result<HttpResponse> {
        let s = self.s;
        let verified = s.suppliers.values().filter(|x| x.verified).count();
        // What people search for: the seed's list, or without one the first kind of
        // product each category features.
        let frequent: Vec<&str> = if s.popular.is_empty() {
            s.categories
                .iter()
                .filter_map(|c| c.featured.first().map(String::as_str))
                .collect()
        } else {
            s.popular.iter().map(String::as_str).collect()
        };
        let search = |q: &str| href("/trade/search", &[("SearchText", q)]);
        let mut main = vec![
            div("perks")
                .child(spaced(
                    self.a("perk-0", "/factory/index.html?sort=popular")
                        .class("perk"),
                    [
                        el("b").text("Verified Supplier"),
                        span("d").text("Manufacturers whose plant and output were checked"),
                    ],
                ))
                .child(spaced(
                    self.a("perk-1", "/info/order-protection").class("perk"),
                    [
                        el("b").text(format!("{} order protection", s.brand)),
                        span("d").text("Your payment is held until the goods arrive"),
                    ],
                ))
                .child(
                    form("perk-2", "/coupon/buyer_coupon_list.htm", "get")
                        .class("perk")
                        .child(button("perk-2-go", "Buyer benefits").class("textlink"))
                        .child(span("d").text("Coupons, and payment terms on eligible orders")),
                ),
            div("freqs").each(frequent.iter().take(3).enumerate(), |(i, q)| {
                spaced(
                    self.a(&format!("freq-{i}"), &search(q)).class("freq"),
                    [span("k").text("Frequently searched"), el("b").text(*q)],
                )
            }),
            el("h2")
                .id("lead")
                .class("lead")
                .text("Recommended for your business"),
            div("tiles")
                .child(spaced(
                    self.a("tile-local", "/trade/search?f=local").class("tile"),
                    [
                        el("b").text("US local stock"),
                        span("d").text("Fastest delivery in 5 days. No import charges."),
                    ],
                ))
                .child(spaced(
                    self.a("tile-quick", "/trade/search?f=quick").class("tile"),
                    [
                        el("b").text("Quick order and pay"),
                        span("d").text("A minimum order of one, held until it arrives."),
                    ],
                )),
            self.grid("deals", s.listed("", ""), "p"),
            el("section")
                .class("band")
                .child(
                    div("band-text")
                        .child(
                            self.lnk("rfq-go", "/rfq/post.htm", "Request for Quotation")
                                .class("h"),
                        )
                        .child(el("p").text(
                            "Say what you need once; every supplier that can make it may quote.",
                        )),
                )
                .child(
                    self.lnk("rfq-try", "/rfq/post.htm?f=new", "Try RFQ")
                        .class("btn solid"),
                ),
        ];
        main.extend(self.category_menu());
        main.extend(vec![
            el("section")
                .id("factories")
                .class("band")
                .child(
                    div("band-text")
                        .child(el("h2").text("Verified manufacturers"))
                        .child(el("p").text("Your shortcut to factories"))
                        .child(el("p").class("stat").text(format!(
                            "{} · {} covered",
                            count(verified, "verified manufacturer"),
                            count(s.categories.len(), "industry").replace("industrys", "industries")
                        )))
                        .child(
                            div("links")
                                .child(self.lnk(
                                    "fx-0",
                                    "/factory/index.html?sort=popular&f=search",
                                    "Smart factory search",
                                ))
                                .child(self.lnk(
                                    "fx-1",
                                    "/factory/index.html?sort=best",
                                    "Top manufacturer rankings",
                                ))
                                .child(self.lnk(
                                    "fx-2",
                                    "/factory/index.html?cap=sample",
                                    "Factory-direct samples",
                                )),
                        ),
                )
                .child(
                    self.lnk("factories-go", "/factory/index.html", "Explore now")
                        .class("btn solid"),
                ),
            el("h3").class("minor").text("Other featured selections"),
            div("cats")
                .child(
                    self.lnk("fx-3", "/factory/index.html?sort=trending", "Sample center")
                        .class("cat"),
                )
                .child(
                    self.lnk(
                        "fx-4",
                        "/factory/index.html?cap=minor-customization",
                        "Fast customization",
                    )
                    .class("cat"),
                )
                .child(
                    self.lnk("fx-5", "/info/trade-shows", "Trade shows")
                        .class("cat"),
                ),
            self.dropshipping_band(),
        ]);
        if s.listed("", "").is_empty() {
            main.insert(
                5,
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("No products are listed yet."),
            );
        }
        self.document(
            "Manufacturers, Suppliers, Exporters & Importers",
            "home",
            "",
            main,
        )
    }
    /// "All categories": the searches people make, then every category with the kinds of
    /// product it features. The home page and the manufacturer search both carry it.
    fn category_menu(&self) -> Vec<Html> {
        let s = self.s;
        let frequent: Vec<&str> = if s.popular.is_empty() {
            s.categories
                .iter()
                .filter_map(|c| c.featured.first().map(String::as_str))
                .collect()
        } else {
            s.popular.iter().map(String::as_str).collect()
        };
        let search = |q: &str| href("/trade/search", &[("SearchText", q)]);
        vec![
            el("h2").class("lead").text("All categories"),
            el("h3").class("minor").text("Categories for you"),
            div("cats").each(frequent.iter().take(14).enumerate(), |(i, q)| {
                self.lnk(&format!("sub-{i}"), &search(q), *q).class("cat")
            }),
            div("menu").each(&s.categories, |c| {
                div("menu-cat")
                    .child(
                        self.lnk(
                            &format!("cat-{}", c.id),
                            &href("/trade/search", &[("c", c.id.as_str())]),
                            c.title.as_str(),
                        )
                        .class("menu-title"),
                    )
                    .when(!c.featured.is_empty(), |n| {
                        n.child(
                            self.lnk(
                                &format!("browse-{}", c.id),
                                &href("/trade/search", &[("c", c.id.as_str()), ("f", "featured")]),
                                "Browse featured selections",
                            )
                            .class("k"),
                        )
                        .each(c.featured.iter().enumerate(), |(i, f)| {
                            self.lnk(
                                &format!("feat-{}-{i}", c.id),
                                &href(
                                    "/trade/search",
                                    &[("SearchText", f.as_str()), ("c", c.id.as_str())],
                                ),
                                f.as_str(),
                            )
                            .class("feat")
                        })
                        .child(
                            self.lnk(
                                &format!("all-{}", c.id),
                                &href("/factory/index.html", &[("c", c.id.as_str())]),
                                "View all",
                            )
                            .class("feat all"),
                        )
                    })
            }),
        ]
    }
    /// The dropshipping section the home page and the manufacturer search both end with.
    fn dropshipping_band(&self) -> Html {
        let local = self
            .s
            .products
            .values()
            .filter(|p| p.local && p.listed())
            .count();
        el("section")
            .class("band")
            .child(
                div("band-text")
                    .child(el("h2").text("Your shortcut to winning products"))
                    .child(
                        self.lnk(
                            "ds-tile",
                            "/buyer/dropshipping/products?f=local",
                            "Local warehouses · 48h dispatch · AI-picked products",
                        )
                        .class("stat"),
                    )
                    .child(
                        el("p")
                            .class("stat")
                            .child(span("").id("ds-n").text(thousands(local as u64)))
                            .text(" ")
                            .child(self.lnk(
                                "ds-count",
                                "/buyer/dropshipping/products?f=stock",
                                "In-stock items",
                            )),
                    )
                    .child(
                        div("links")
                            .child(self.lnk("ds-how", "/info/how-it-works", "How it works"))
                            .child(self.lnk(
                                "ds-guide",
                                "/info/integration-guide",
                                "View integration guide",
                            )),
                    ),
            )
            .child(
                self.lnk(
                    "ds-start",
                    "/buyer/dropshipping/products",
                    "Start dropshipping",
                )
                .class("btn solid"),
            )
    }
    pub(crate) fn results(&self, query: &str, category: &str) -> Result<HttpResponse> {
        let filter = self.q("f");
        let hits: Vec<&Product> = self
            .s
            .listed(query, category)
            .into_iter()
            .filter(|p| match filter {
                "local" => p.local,
                "quick" => p.min_order() == 1,
                _ => true,
            })
            .collect();
        let lead = match (query.is_empty(), category.is_empty(), filter) {
            (true, true, "local") => "US local stock".to_owned(),
            (true, true, "quick") => "Quick order and pay".to_owned(),
            (true, true, _) => "All categories".to_owned(),
            (true, false, _) => self.category_title(category).to_owned(),
            (false, _, _) => format!("{} for \"{query}\"", count(hits.len(), "product")),
        };
        let mut main = vec![
            div("cats").id("cats").each(&self.s.categories, |c| {
                self.lnk(
                    &format!("cat-{}", c.id),
                    &href("/trade/search", &[("c", c.id.as_str())]),
                    c.title.as_str(),
                )
                .class("cat")
                .when(c.id == category, |n| n.class("on"))
            }),
            el("h1").id("lead").class("lead").text(lead),
        ];
        if hits.is_empty() {
            main.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("No products match. Try fewer words, or post a request for quotation."),
            );
            main.push(
                self.lnk("empty-rfq", "/rfq/post.htm", "Post a request for quotation")
                    .class("btn solid"),
            );
        } else {
            main.push(self.grid("hits", hits, "p"));
        }
        self.document("Products", "results", query, main)
    }
    pub(crate) fn manufacturers(&self) -> Result<HttpResponse> {
        let s = self.s;
        let (query, category, capability, region, sort) = (
            self.q("q"),
            self.q("c"),
            self.q("cap"),
            self.q("region"),
            self.q("sort"),
        );
        let all_cats = self.q("cats") == "all";
        let mut hits = s.find_suppliers(query, category, capability, region);
        let sold = |x: &Supplier| -> u64 { self.listings_of(&x.id).iter().map(|p| p.sold).sum() };
        match sort {
            "best" => hits.sort_by(|a, b| sold(b).cmp(&sold(a)).then_with(|| a.id.cmp(&b.id))),
            "popular" => hits.sort_by(|a, b| {
                b.rating_count
                    .cmp(&a.rating_count)
                    .then_with(|| a.id.cmp(&b.id))
            }),
            _ => {}
        }
        // This page's address with some of its parameters changed. A change of category,
        // of capability or of ranking starts from the category alone; only the pager of a
        // supplier's listings keeps the whole search.
        let url = |keep: &[&str], change: &[(&str, &str)]| {
            let mut params: Vec<(&str, &str)> = Vec::new();
            for key in ["q", "c", "cap", "region", "sort", "cats", "pg"] {
                let value = match change.iter().find(|(k, _)| *k == key) {
                    Some((_, v)) => *v,
                    None if keep.contains(&key) => self.q(key),
                    None => "",
                };
                if !value.is_empty() {
                    params.push((key, value));
                }
            }
            href("/factory/index.html", &params)
        };
        let page_url = |pg: &str| url(&["q", "c", "cap", "region", "sort"], &[("pg", pg)]);
        let verified = s.suppliers.values().filter(|x| x.verified).count();
        let favorites = s.favorites.get(self.actor).map_or(0, Vec::len);
        let followed = s.followed.get(self.actor).map_or(0, Vec::len);
        let mut samples: Vec<&Product> = s.listed("", category);
        match sort {
            "new" => {
                samples.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| a.id.cmp(&b.id)))
            }
            _ => samples.sort_by(|a, b| b.sold.cmp(&a.sold).then_with(|| a.id.cmp(&b.id))),
        }
        // "Source by category": the six categories with the most listings, and one search
        // each of them features (all of a chosen category's).
        let mut busiest: Vec<&crate::Category> = s.categories.iter().collect();
        let listed = |c: &crate::Category| {
            s.products
                .values()
                .filter(|p| p.category == c.id && p.listed())
                .count()
        };
        busiest.sort_by_key(|c| std::cmp::Reverse(listed(c)));
        busiest.truncate(6);
        let popular: Vec<&str> = if category.is_empty() {
            busiest
                .iter()
                .filter_map(|c| c.featured.first().map(String::as_str))
                .collect()
        } else {
            s.categories
                .iter()
                .filter(|c| c.id == category)
                .flat_map(|c| c.featured.iter().map(String::as_str))
                .collect()
        };
        let tab = |key: &str, text: &str| {
            self.lnk(&format!("sort-{key}"), &url(&["c"], &[("sort", key)]), text)
                .class("tab")
                .when(sort == key, |n| n.class("on"))
        };
        let shown_cats = if all_cats { s.categories.len() } else { 12 };
        let aside = el("aside")
            .class("facets")
            .child(el("h4").text(format!("Welcome back {}", self.account_name())))
            .child(
                self.lnk(
                    "fav-products",
                    "/favorites",
                    format!("{favorites} Favorite products"),
                )
                .class("facet"),
            )
            .child(
                self.lnk(
                    "fav-suppliers",
                    "/favorites?show=suppliers",
                    format!("{followed} Favorite suppliers"),
                )
                .class("facet"),
            )
            .child(el("h4").text("All categories"))
            .child(
                self.lnk("catl-all", &url(&[], &[]), "All categories")
                    .class("facet")
                    .when(category.is_empty(), |n| n.class("on")),
            )
            .each(s.categories.iter().take(shown_cats), |c| {
                self.lnk(
                    &format!("catl-{}", c.id),
                    &url(&[], &[("c", c.id.as_str())]),
                    c.title.as_str(),
                )
                .class("facet")
                .when(c.id == category, |n| n.class("on"))
            })
            .when(!all_cats && s.categories.len() > shown_cats, |n| {
                n.child(self.pager_button(
                    "cats-more",
                    &url(&["c"], &[("cats", "all")]),
                    "View more",
                ))
            })
            .child(el("h4").text("Factory capabilities"))
            .each(CAPABILITIES, |(key, text)| {
                // Each filter links to the search with itself added, or, when it is on,
                // taken away; the others stay as they are.
                let on = capability.split(',').any(|k| k == *key);
                let next: Vec<&str> = CAPABILITIES
                    .iter()
                    .map(|(k, _)| *k)
                    .filter(|k| (capability.split(',').any(|c| c == *k)) != (k == key))
                    .collect();
                self.lnk(
                    &format!("f-{key}"),
                    &url(&["c"], &[("cap", next.join(",").as_str())]),
                    *text,
                )
                .class("facet check")
                .attr("role", "checkbox")
                .attr("aria-checked", if on { "true" } else { "false" })
                .when(on, |n| n.class("on"))
            })
            .child(self.go("region-go", "/region", &[], "Country/Region"));
        let mut main = vec![
            el("h3").id("welcome").class("lead").text(format!(
                "Welcome to {}, {}",
                s.brand,
                self.account_name()
            )),
            el("section")
                .id("rfq-tile")
                .class("band")
                .child(
                    div("band-text")
                        .child(el("h4").text("One request, multiple quotes"))
                        .child(el("p").id("stats").text(format!(
                            "{} · {} · {} covered",
                            count(s.suppliers.len(), "active supplier"),
                            count(verified, "verified manufacturer"),
                            count(s.categories.len(), "industry").replace("industrys", "industries")
                        ))),
                )
                .child(
                    self.lnk("rfq-go", "/rfq/post.htm", "Request for Quotation")
                        .class("btn solid"),
                ),
            el("h3").class("minor").text("Source by category"),
            div("cats")
                .each(busiest.iter(), |c| {
                    self.lnk(
                        &format!("src-{}", c.id),
                        &url(&[], &[("c", c.id.as_str())]),
                        c.title.as_str(),
                    )
                    .class("cat")
                    .when(c.id == category, |n| n.class("on"))
                })
                .each(popular.iter().enumerate(), |(i, q)| {
                    self.lnk(&format!("pop-{i}"), &url(&["c"], &[("q", q)]), *q)
                        .class("cat quiet")
                }),
            el("h3").class("minor").text("Get samples"),
            div("tabs")
                .child(tab("trending", "Trending"))
                .child(tab("new", "Newly released")),
            self.grid("samples", samples.into_iter().take(4), "s"),
            el("h3").class("minor").text("Top-ranking manufacturers"),
            div("tabs")
                .child(tab("popular", "Most popular"))
                .child(tab("best", "Best sellers"))
                .child(
                    self.lnk(
                        "lead-makers",
                        &url(&["c"], &[("sort", "best"), ("cats", "all")]),
                        "Leading manufacturers",
                    )
                    .class("tab"),
                )
                .child(
                    self.lnk("hubs", "/region?f=hubs", "Prime hub supplies")
                        .class("tab"),
                ),
        ];
        if !category.is_empty() || !region.is_empty() {
            let place = if region.is_empty() {
                String::new()
            } else {
                format!(" in {region}")
            };
            main.push(el("p").id("scope").class("scope").text(format!(
                "Manufacturers{}{place}",
                if category.is_empty() {
                    String::new()
                } else {
                    format!(" of {}", self.category_title(category))
                }
            )));
        }
        main.push(div("factory").child(aside).child(if hits.is_empty() {
            el("p")
                .id("empty")
                .class("empty")
                .text("No manufacturers match these filters.")
        } else {
            div("sups")
                .id("sups")
                .each(hits, |x| self.supplier_card(x, &page_url))
        }));
        main.extend(self.category_menu());
        main.push(self.dropshipping_band());
        self.document("Manufacturers", "factory", query, main)
    }
    pub(crate) fn regions(&self) -> Result<HttpResponse> {
        let mut regions: Vec<(&str, usize)> = Vec::new();
        for s in self.s.suppliers.values() {
            let name = s.region();
            if name.is_empty() {
                continue;
            }
            match regions.iter_mut().find(|(n, _)| *n == name) {
                Some((_, n)) => *n += 1,
                None => regions.push((name, 1)),
            }
        }
        regions.sort();
        self.document(
            "Country/Region",
            "region",
            "",
            vec![
                el("h1")
                    .id("lead")
                    .class("lead")
                    .text("Manufacturers by region"),
                div("cats")
                    .child(
                        self.lnk("region-all", "/factory/index.html", "Worldwide")
                            .class("cat"),
                    )
                    .each(regions.iter().enumerate(), |(i, (name, n))| {
                        self.lnk(
                            &format!("region-{i}"),
                            &href("/factory/index.html", &[("region", name)]),
                            format!("{name} ({n})"),
                        )
                        .class("cat")
                    }),
            ],
        )
    }
    pub(crate) fn detail(&self, id: &str) -> Result<HttpResponse> {
        let s = self.s;
        let Some(p) = s.listing_for(self.actor, id) else {
            return web::error(404, "unknown product");
        };
        let supplier = s.suppliers.get(&p.supplier);
        let own = self.store.is_some_and(|mine| mine.id == p.supplier);
        let favorited = s
            .favorites
            .get(self.actor)
            .is_some_and(|l| l.iter().any(|x| x == id));
        let tiers = el("ul")
            .class("tiers")
            .each(p.price_tiers.iter().enumerate(), |(i, t)| {
                let upper = p.price_tiers.get(i + 1).map(|n| n.min_qty - 1);
                el("li")
                    .id(format!("tier-{i}"))
                    .child(span("q").id(format!("tier-{i}-q")).text(match upper {
                        Some(u) => format!("{}-{} {}", t.min_qty, u, p.unit_word(u)),
                        None => format!("≥{} {}", t.min_qty, p.unit_word(t.min_qty)),
                    }))
                    .child(
                        span("p")
                            .id(format!("tier-{i}-p"))
                            .text(money(t.price_cents)),
                    )
            });
        let can_buy = !own && p.listed() && p.stock >= p.min_order();
        let buy = el("aside")
            .id("buybox")
            .class("buybox")
            .child(div("price").id("price").text(range(p)))
            .child(div("moq").id("moq").text(min_order(p)))
            .child(
                div("stock")
                    .id("stock")
                    .class(if p.stock > 0 { "in" } else { "out" })
                    .text(if !p.listed() {
                        "Delisted: buyers cannot see this listing".to_owned()
                    } else if p.stock > 0 {
                        format!("{} in stock", thousands(p.stock))
                    } else {
                        "Out of stock".to_owned()
                    }),
            )
            .when(p.lead_days > 0, |b| {
                b.child(
                    div("lead-time")
                        .id("lead-time")
                        .text(format!("Lead time: {} days", p.lead_days)),
                )
            })
            .when(can_buy, |b| {
                b.child(
                    form("order", "/api/orders", "post")
                        .child(hidden("product", id))
                        .child(self.sku_select("order-sku", "Variant to order", p))
                        .child(label("order-qty", "Quantity"))
                        .child(
                            text_input("order-qty", "qty", &p.min_order().to_string())
                                .attr("inputmode", "numeric"),
                        )
                        .child(button("order-go", "Start order").class("primary")),
                )
                .child(
                    form("cart", "/api/cart", "post")
                        .child(hidden("product", id))
                        .child(self.sku_select("cart-sku", "Variant for the cart", p))
                        .child(hidden("qty", &p.min_order().to_string()))
                        .child(button("cart-go", "Add to cart").class("ghost wide")),
                )
            })
            .when(!own && p.listed(), |b| b.child(self.sample_form(p)))
            .when(!own, |b| {
                b.child(
                    self.lnk("chat", &Self::chat_url(&p.supplier), "Chat now")
                        .class("btn wide"),
                )
            })
            .when(own, |b| {
                b.child(
                    self.lnk(
                        "manage",
                        &format!("/seller/products/{id}"),
                        "Manage this listing",
                    )
                    .class("btn wide"),
                )
            })
            .child(
                form("fav", format!("/api/products/{id}/favorite"), "post").child(
                    button(
                        "fav-go",
                        if favorited {
                            "Remove from saved"
                        } else {
                            "Save product"
                        },
                    )
                    .class("ghost wide"),
                ),
            )
            .child(el("p").id("assurance").class("fine").text(format!(
                "Order protection: {} holds your payment until you confirm the goods arrived.",
                s.brand
            )));
        let mut main = vec![
            div("crumbs")
                .child(self.lnk("crumb-home", "/", s.brand.as_str()))
                .child(span("sep").text("›"))
                .child(self.lnk(
                    "crumb-cat",
                    &href("/trade/search", &[("c", p.category.as_str())]),
                    self.category_title(&p.category),
                )),
            div("detail")
                .child(
                    div("shots")
                        .child(pic("shot", &p.title, "main"))
                        .child(self.lnk("picture", &format!("/img/{id}.png"), "View image")),
                )
                .child(
                    div("about")
                        .child(el("h1").id("title").text(p.title.as_str()))
                        .when(p.sold > 0, |n| {
                            n.child(
                                el("p")
                                    .class("fine")
                                    .text(format!("{} sold", thousands(p.sold))),
                            )
                        })
                        .when(!p.price_tiers.is_empty(), |n| n.child(tiers))
                        .child(self.sku_list(p))
                        .when(!p.bullets.is_empty(), |n| {
                            n.child(el("h2").text("Key attributes")).child(
                                el("ul")
                                    .class("bullets")
                                    .each(p.bullets.iter().enumerate(), |(i, b)| {
                                        el("li").id(format!("bul-{i}")).text(b.as_str())
                                    }),
                            )
                        })
                        .child(
                            el("p")
                                .id("desc")
                                .class("desc")
                                .text(p.description.as_str()),
                        ),
                )
                .child(buy),
        ];
        if let Some(x) = supplier {
            main.push(
                el("section")
                    .id("supplier")
                    .class("block")
                    .child(el("h2").text("Supplier"))
                    .child(
                        self.lnk(
                            "supplier-name",
                            &format!("/supplier/{}", x.id),
                            x.name.as_str(),
                        )
                        .class("sup-name"),
                    )
                    .when(x.verified, |n| n.child(span("badge").text("Verified")))
                    .child(el("p").id("supplier-meta").class("fine").text(format!(
                        "{} {}",
                        x.location,
                        Self::supplier_meta(x)
                    ))),
            );
        }
        main.push(
            el("section")
                .id("reviews")
                .class("block")
                .child(el("h2").text(if p.reviews.is_empty() {
                    "No reviews yet".to_owned()
                } else {
                    format!(
                        "{} · {}.{} of 5",
                        count(p.reviews.len(), "review"),
                        p.stars_tenths() / 10,
                        p.stars_tenths() % 10
                    )
                }))
                .each(p.reviews.iter().rev(), |r| {
                    self.review(&p.id, r, false, false)
                }),
        );
        if !own && p.listed() {
            main.push(
                el("section")
                    .class("block")
                    .child(el("h2").text("Send inquiry"))
                    .child(
                        form("inquiry", "/api/inquiries", "post")
                            .class("stack")
                            .child(hidden("product", id))
                            .child(self.sku_select("inq-sku", "Variant to ask about", p))
                            .child(label("inq-qty", "Quantity"))
                            .child(
                                text_input("inq-qty", "qty", &p.min_order().to_string())
                                    .attr("inputmode", "numeric"),
                            )
                            .child(label("inq-text", "Your message to the supplier"))
                            .child(text_input("inq-text", "text", ""))
                            .child(button("inq-go", "Send inquiry").class("primary")),
                    ),
            );
        }
        self.document(&p.title, "detail", "", main)
    }
    /// One review, with the store's answer, and for the store the form to answer it.
    pub(crate) fn review(
        &self,
        product: &str,
        r: &crate::Review,
        long_id: bool,
        answerable: bool,
    ) -> Html {
        let id = format!(
            "rev-{}",
            if long_id {
                format!("{product}-{}", r.id)
            } else {
                r.id.clone()
            }
        );
        div("review")
            .id(id.as_str())
            .child(
                span("t")
                    .id(format!("{id}-t"))
                    .text(format!("{}★ {}", r.stars, r.title)),
            )
            .text(" ")
            .child(span("b").id(format!("{id}-b")).text(r.body.as_str()))
            .text(" ")
            .child(span("fine").id(format!("{id}-a")).text(format!(
                "{} · {}",
                self.s.person(&r.author),
                date(r.tick)
            )))
            .when(!r.reply.is_empty(), |n| {
                n.text(" ").child(
                    span("reply")
                        .id(format!("{id}-reply"))
                        .text(format!("Supplier's reply: {}", r.reply)),
                )
            })
            .when(answerable && r.reply.is_empty(), |n| {
                n.child(
                    form(
                        &format!("answer-{product}-{}", r.id),
                        format!("/api/seller/reviews/{product}/{}", r.id),
                        "post",
                    )
                    .class("stack")
                    .child(
                        text_input(&format!("answer-{product}-{}-text", r.id), "text", "")
                            .attr("aria-label", "Your reply to this review"),
                    )
                    .child(
                        button(&format!("answer-{product}-{}-go", r.id), "Reply").class("ghost"),
                    ),
                )
            })
    }
    pub(crate) fn supplier(&self, id: &str) -> Result<HttpResponse> {
        let Some(x) = self.s.suppliers.get(id) else {
            return web::error(404, "unknown supplier");
        };
        let own = self.store.is_some_and(|mine| mine.id == x.id);
        let caps: Vec<&str> = CAPABILITIES
            .iter()
            .filter(|(k, _)| x.capabilities.iter().any(|c| c == k))
            .map(|(_, text)| *text)
            .collect();
        let mut main = vec![el("section")
            .class("profile")
            .child(
                div("profile-text")
                    .child(el("h1").id("title").text(x.name.as_str()))
                    .when(!x.badge().is_empty(), |n| {
                        n.child(span("badge").id("badge").text(x.badge()))
                    })
                    .when(x.closed != 0, |n| {
                        n.child(
                            el("p")
                                .id("closed")
                                .class("status")
                                .text("This store is closed."),
                        )
                    })
                    .when(!x.page.banner.is_empty(), |n| {
                        n.child(
                            el("p")
                                .id("banner")
                                .class("banner-line")
                                .text(x.page.banner.as_str()),
                        )
                    })
                    .child(el("p").id("meta").class("fine").text(format!(
                        "{} {}",
                        x.location,
                        Self::supplier_meta(x)
                    )))
                    .child(
                        el("p")
                            .id("stars")
                            .class("fine")
                            .text(match x.star_level() {
                                0 => "No star rating".to_owned(),
                                n => format!("{n} of 5 stars"),
                            }),
                    )
                    .child(
                        el("p")
                            .id("response")
                            .class("fine")
                            .text(crate::wholesale_store::response_words(self.s, x, self.tick)),
                    )
                    .child(
                        el("p")
                            .id("rating")
                            .class("rating")
                            .child(stars(x.stars_tenths()))
                            .child(span("n").text(Self::supplier_rating(x))),
                    )
                    .when(!caps.is_empty(), |n| {
                        n.child(
                            el("ul")
                                .class("caps")
                                .each(caps.iter().enumerate(), |(i, text)| {
                                    el("li").id(format!("cap-{i}")).text(*text)
                                }),
                        )
                    })
                    .when(!x.certifications.is_empty(), |n| {
                        n.child(
                            el("p")
                                .id("certs")
                                .class("fine")
                                .text(format!("Certifications: {}", x.certifications.join(", "))),
                        )
                    })
                    .when(!x.about.is_empty(), |n| {
                        n.child(el("p").id("about").class("desc").text(x.about.as_str()))
                    })
                    .when(!x.page.intro.is_empty(), |n| {
                        n.child(
                            el("p")
                                .id("intro")
                                .class("desc")
                                .text(x.page.intro.as_str()),
                        )
                    }),
            )
            .when(!own, |n| {
                n.child(
                    div("profile-acts")
                        .child(self.follow_form("follow", &x.id))
                        .child(
                            self.lnk("chat", &Self::chat_url(&x.id), "Chat now")
                                .class("btn wide"),
                        )
                        // A store watches another store's listings in its monitor.
                        .maybe(self.store.filter(|mine| mine.closed == 0).map(|mine| {
                            self.act(
                                "watch",
                                "/api/seller/watching",
                                &[("store", x.id.as_str()), ("from", "supplier")],
                                if mine.watching.contains(&x.id) {
                                    "Stop watching this store"
                                } else {
                                    "Watch this store in the monitor"
                                },
                            )
                        })),
                )
            })];
        // The listings the store showcases come first, in the order it put them.
        let mut listings = self.listings_of(&x.id);
        let place = |p: &Product| {
            x.page
                .showcase
                .iter()
                .position(|id| *id == p.id)
                .unwrap_or(usize::MAX)
        };
        listings.sort_by_key(|p| place(p));
        for (n, (name, members)) in x.page.groups.iter().enumerate() {
            let shown: Vec<&&Product> = listings
                .iter()
                .filter(|p| members.contains(&p.id))
                .collect();
            if shown.is_empty() {
                continue;
            }
            main.push(
                el("p")
                    .class("links")
                    .child(span("").id(format!("grp-{n}")).text(name.as_str()))
                    .each(shown, |p| {
                        self.lnk(
                            &format!("grp-{n}-{}", p.id),
                            &Self::product_url(&p.id),
                            p.title.as_str(),
                        )
                    }),
            );
        }
        main.push(el("h2").class("lead").text("Products"));
        if listings.is_empty() {
            main.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("This supplier lists no products yet."),
            );
        } else {
            main.push(self.grid("hits", listings.iter().copied(), "p"));
        }
        let reviews: Vec<(&Product, &crate::Review)> = listings
            .iter()
            .flat_map(|p| p.reviews.iter().map(move |r| (*p, r)))
            .collect();
        main.push(
            el("section")
                .id("reviews")
                .class("block")
                .child(el("h2").text("Rating and reviews"))
                .child(el("p").class("fine").text(Self::supplier_rating(x)))
                .each(reviews, |(p, r)| self.review(&p.id, r, true, false)),
        );
        if !own {
            main.push(
                el("section")
                    .id("contact-block")
                    .class("block")
                    .child(el("h2").text("Contact supplier"))
                    .child(
                        form("contact", "/api/messages", "post")
                            .class("stack")
                            .child(hidden("supplier", &x.id))
                            .child(label("contact-text", "Your message"))
                            .child(text_input("contact-text", "text", ""))
                            .child(button("contact-go", "Send").class("primary")),
                    ),
            );
        }
        self.document(&x.name, "supplier", "", main)
    }

    // ---- image search (AI Mode is `wholesale_ai`) -----------------------------------
    pub(crate) fn image_search(&self, upload: Option<(&str, &[u8])>) -> Result<HttpResponse> {
        let mut main = vec![
            el("h1").id("lead").class("lead").text("Image Search"),
            el("p").class("sub-lead").text(
                "Search with a picture: one saved from a listing finds that listing and others \
                 like it; any other file is searched by its name.",
            ),
            form("upload", "/image-search", "post")
                .class("stack")
                .attr("enctype", "multipart/form-data")
                .child(label("upload-file", "Picture"))
                .child(
                    el("input")
                        .id("upload-file")
                        .attr("type", "file")
                        .attr("name", "file"),
                )
                .child(button("upload-go", "Search with File").class("primary")),
        ];
        if let Some((name, bytes)) = upload {
            let hits = self.s.find_by_picture(name, bytes);
            main.push(el("h2").id("found").class("lead").text(format!(
                "{} for {name}",
                count(hits.len(), "similar product")
            )));
            if hits.is_empty() {
                main.push(
                    el("p")
                        .id("empty")
                        .class("empty")
                        .text("Nothing similar is listed."),
                );
            } else {
                main.push(self.grid("hits", hits, "p"));
            }
        }
        self.document("Image Search", "image", "", main)
    }
    pub(crate) fn info(&self, slug: &str) -> Result<HttpResponse> {
        let Some((_, title, lines, action, target)) = INFO.iter().find(|(s, ..)| *s == slug) else {
            return web::error(404, "unknown page");
        };
        self.document(
            title,
            "info",
            "",
            vec![
                el("h1").id("lead").class("lead").text(*title),
                div("prose").each(lines.iter().enumerate(), |(i, line)| {
                    el("p").id(format!("line-{i}")).text(*line)
                }),
                self.lnk("info-go", target, *action).class("btn solid"),
            ],
        )
    }
    pub(crate) fn cart(&self) -> Result<HttpResponse> {
        let s = self.s;
        // A line is a listing and, where the listing has variants, one of them.
        let lines: Vec<(&Product, &str, u64)> = s
            .carts
            .get(self.actor)
            .into_iter()
            .flatten()
            .filter_map(|(key, qty)| {
                let (id, sku) = crate::wholesale_source::cart_parts(key);
                Some((s.products.get(id)?, sku, *qty))
            })
            .collect();
        let unit = |p: &Product, sku: &str, qty: u64| {
            p.unit_price(qty) + p.sku(sku).map_or(0, |v| v.extra_cents)
        };
        let total: u64 = lines.iter().map(|(p, sku, q)| unit(p, sku, *q) * q).sum();
        let mut main = vec![el("h1").id("lead").class("lead").text(if lines.is_empty() {
            "Your cart is empty".to_owned()
        } else {
            format!("Cart: {}", count(lines.len(), "product"))
        })];
        if lines.is_empty() {
            main.push(self.lnk("start", "/", "Start sourcing").class("btn solid"));
        }
        for (p, sku, qty) in &lines {
            let id = if sku.is_empty() {
                p.id.clone()
            } else {
                format!("{}-{sku}", p.id)
            };
            let title = p.line_title(sku);
            main.push(
                div("item")
                    .id(format!("line-{id}"))
                    .child(
                        self.lnk(
                            &format!("line-{id}-n"),
                            &Self::product_url(&p.id),
                            title.as_str(),
                        )
                        .class("name"),
                    )
                    .child(span("qty").id(format!("line-{id}-q")).text(format!(
                        "{} × {}",
                        thousands(*qty),
                        money(unit(p, sku, *qty))
                    )))
                    .child(
                        span("price")
                            .id(format!("line-{id}-p"))
                            .text(money(unit(p, sku, *qty) * qty)),
                    )
                    .child(
                        form(&format!("rm-{id}"), "/api/cart", "post")
                            .child(hidden("product", &p.id))
                            .child(hidden("sku", sku))
                            .child(hidden("qty", "0"))
                            .child(
                                button(&format!("rm-{id}-go"), format!("Remove {title}"))
                                    .class("textlink"),
                            ),
                    ),
            );
        }
        if !lines.is_empty() {
            main.push(
                div("total")
                    .id("total")
                    .text(format!("Total: {}", money(total))),
            );
            main.push(self.act("checkout", "/api/checkout", &[], "Start order for all"));
        }
        self.document("Cart", "cart", "", main)
    }
}
