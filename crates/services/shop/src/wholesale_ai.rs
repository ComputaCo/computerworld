//! AI Mode: a buyer's question, answered by a language model that uses the site's own
//! tools. The model is not called from here. A question becomes an `Ask` in the site's
//! state; the world's owner brings each reply back (`tell_service`, token `ask:<id>`). A
//! reply is either a tool call, which the site runs itself (its listing search, its
//! supplier lookup, or the internet's search engine) and answers with the next question,
//! or the answer, which the page then shows with the listings and suppliers it cites.
use crate::wholesale::{stamp, AiStep, AiTurn, WebHit};
use crate::wholesale_people::{first_object, Ask, AskMessage};
use crate::wholesale_view::{min_order, spaced, thousands, WView};
use crate::{money, Product, ShopState};
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_sdk::ServiceEffect;
use cw_service_common as web;
use cw_service_common::html::{button, div, el, form, span, text_input};
use serde_json::{json, Value};

/// Where AI Mode looks beyond this site: the internet's own search engine.
const WEB_SEARCH: &str = "http://google.com/api/search";
/// Tool calls one question may make before it must answer.
const MAX_STEPS: usize = 6;

const SYSTEM: &str = r#"You are AI Mode on Alibaba.com, a wholesale marketplace: a sourcing assistant for a business buyer. You answer from what your tools return, never from memory: every listing, price, minimum order, stock figure and supplier you name must come from a tool result in this conversation. If the tools find nothing, say so and suggest posting a request for quotation.

Each of your replies is one JSON object and nothing else. Either a tool call:
{"tool": "search_listings", "query": "words to search", "category": ""}
{"tool": "supplier", "query": "a supplier's name or id, or words about what they make"}
{"tool": "web_search", "query": "words to search the web"}
or the answer:
{"answer": "what you tell the buyer, in plain sentences", "listings": ["<listing id>", ...], "suppliers": ["<supplier id>", ...]}

- search_listings searches this site's listings: each result has its id, title, supplier, minimum order, price by quantity, stock and lead time. Search with a few plain product words; try other words if the first search finds nothing.
- supplier looks up suppliers on this site: location, years, staff, certifications, rating, response time and their listings.
- web_search asks a web search engine: use it for what the site cannot know (a standard, a market price, a regulation, a news item).
- In the answer, compare at the buyer's quantity when they name one (unit price at that quantity, total, whether stock covers it, lead time), name the trade-offs, and say what to ask the supplier. "listings" and "suppliers" are the ids you cite, at most six each.
Use at most five tool calls, then answer."#;

/// One question: a turn that is thinking, and the first thing to ask the model.
pub(crate) fn ask(
    s: &mut ShopState,
    actor: &str,
    q: &str,
    tick: u64,
) -> std::result::Result<usize, String> {
    let q = q.trim();
    if q.is_empty() {
        return Err("ask a question".into());
    }
    let account = s.accounts.get(actor).cloned().unwrap_or_default();
    let mut context = Vec::new();
    if !account.company.is_empty() || !account.country.is_empty() {
        context.push(format!(
            "The buyer: {}{}.",
            account.company,
            if account.country.is_empty() {
                String::new()
            } else {
                format!(" ({})", account.country)
            }
        ));
    }
    let earlier: Vec<String> =
        s.ai.get(actor)
            .into_iter()
            .flatten()
            .filter(|t| t.state == "done")
            .rev()
            .take(3)
            .map(|t| format!("- They asked: {}\n  You answered: {}", t.q, t.answer))
            .collect();
    if !earlier.is_empty() {
        context.push(format!(
            "Earlier in this session, newest first:\n{}",
            earlier.join("\n")
        ));
    }
    context.push(format!(
        "The site's categories: {}.",
        s.categories
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    context.push(format!("The buyer asks: {q}"));
    let thread = vec![
        AskMessage::new("system", SYSTEM),
        AskMessage::new("user", context.join("\n\n")),
    ];
    let turns = s.ai.entry(actor.to_owned()).or_default();
    let index = turns.len();
    turns.push(AiTurn {
        q: q.to_owned(),
        tick,
        state: "thinking".into(),
        thread: thread.clone(),
        ..AiTurn::default()
    });
    put(s, actor, index, tick, thread);
    Ok(index)
}
/// The turn's thread as the next question for the model.
fn put(s: &mut ShopState, actor: &str, index: usize, tick: u64, thread: Vec<AskMessage>) {
    s.people.next_ask += 1;
    let id = format!("a{:05}", s.people.next_ask);
    s.asks.insert(
        id.clone(),
        Ask {
            id,
            at: tick,
            purpose: format!("ai:{actor}:{index}"),
            model: String::new(),
            on_behalf: String::new(),
            messages: thread,
        },
    );
}
fn turn_of<'a>(s: &'a mut ShopState, rest: &str) -> Option<(String, usize, &'a mut AiTurn)> {
    // The actor's name may hold a colon; the index is what follows the last one.
    let (actor, index) = rest.rsplit_once(':')?;
    let index: usize = index.parse().ok()?;
    let turn = s.ai.get_mut(actor)?.get_mut(index)?;
    Some((actor.to_owned(), index, turn))
}
fn tiers(p: &Product) -> Vec<Value> {
    if p.price_tiers.is_empty() {
        return vec![json!({"from_qty": p.min_order(), "unit_price": money(p.price_cents)})];
    }
    p.price_tiers
        .iter()
        .map(|t| json!({"from_qty": t.min_qty, "unit_price": money(t.price_cents)}))
        .collect()
}
fn listing(s: &ShopState, p: &Product) -> Value {
    json!({
        "id": p.id, "title": p.title, "category": p.category,
        "supplier": p.supplier,
        "supplier_name": s.suppliers.get(&p.supplier).map_or("", |x| x.name.as_str()),
        "unit": p.unit_word(1), "minimum_order": p.min_order(), "price_by_quantity": tiers(p),
        "stock": p.stock, "lead_days": p.lead_days, "ships_from_local_stock": p.local,
    })
}

/// A reply of the model's for an AI Mode turn: a tool call is run, an answer is kept.
pub(crate) fn answer(
    s: &mut ShopState,
    rest: &str,
    ask: &Ask,
    reply: &str,
    tick: u64,
) -> Vec<ServiceEffect> {
    let parsed = first_object(reply);
    let tool = parsed
        .as_ref()
        .map(|v| v["tool"].as_str().unwrap_or("").to_owned())
        .unwrap_or_default();
    let query = parsed
        .as_ref()
        .map(|v| v["query"].as_str().unwrap_or("").trim().to_owned())
        .unwrap_or_default();
    let category = parsed
        .as_ref()
        .map(|v| v["category"].as_str().unwrap_or("").trim().to_owned())
        .unwrap_or_default();
    // The site's own tools, read before the turn is borrowed to be written.
    let result: Option<(Value, u64)> = match tool.as_str() {
        "search_listings" => {
            let category = if s.categories.iter().any(|c| c.id == category) {
                category.as_str()
            } else {
                ""
            };
            let found: Vec<Value> = s
                .listed(&query, category)
                .into_iter()
                .take(8)
                .map(|p| listing(s, p))
                .collect();
            let n = found.len() as u64;
            Some((json!({"listings": found}), n))
        }
        "supplier" => {
            let mut found: Vec<&crate::wholesale::Supplier> =
                s.suppliers.get(&query).into_iter().collect();
            if found.is_empty() {
                found = s.find_suppliers(&query, "", "", "");
            }
            let found: Vec<Value> = found
                .into_iter()
                .take(4)
                .map(|x| {
                    json!({
                        "id": x.id, "name": x.name, "location": x.location, "years": x.years,
                        "staff": x.staff, "verified": x.verified,
                        "certifications": x.certifications, "capabilities": x.capabilities,
                        "rating": format!("{}.{}", x.stars_tenths() / 10, x.stars_tenths() % 10),
                        "ratings": x.rating_count, "answers_within_hours": x.response_hours,
                        "about": x.about,
                        "listings": s.products.values()
                            .filter(|p| p.supplier == x.id && p.listed())
                            .map(|p| listing(s, p)).collect::<Vec<_>>(),
                    })
                })
                .collect();
            let n = found.len() as u64;
            Some((json!({"suppliers": found}), n))
        }
        _ => None,
    };
    let known_listings: Vec<String> = s.products.keys().cloned().collect();
    let known_suppliers: Vec<String> = s.suppliers.keys().cloned().collect();
    let Some((actor, index, turn)) = turn_of(s, rest) else {
        return vec![];
    };
    if turn.state != "thinking" {
        return vec![];
    }
    let mut thread = ask.messages.clone();
    thread.push(AskMessage::new("assistant", reply));
    let Some(parsed) = parsed else {
        turn.state = "failed".into();
        turn.thread.clear();
        return vec![];
    };
    if let Some(text) = parsed["answer"].as_str().filter(|t| !t.trim().is_empty()) {
        let ids = |key: &str, known: &[String]| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            for id in parsed[key].as_array().into_iter().flatten() {
                if let Some(id) = id.as_str().filter(|id| known.iter().any(|k| k == id)) {
                    if !out.iter().any(|x| x == id) && out.len() < 6 {
                        out.push(id.to_owned());
                    }
                }
            }
            out
        };
        turn.answer = text.trim().to_owned();
        turn.listings = ids("listings", &known_listings);
        turn.suppliers = ids("suppliers", &known_suppliers);
        turn.state = "done".into();
        turn.answered = tick;
        turn.thread.clear();
        return vec![];
    }
    if turn.steps.len() >= MAX_STEPS {
        turn.state = "failed".into();
        turn.thread.clear();
        return vec![];
    }
    match (tool.as_str(), result) {
        (_, Some((value, found))) => {
            turn.steps.push(AiStep {
                tool: tool.clone(),
                query,
                found,
            });
            thread.push(AskMessage::new(
                "user",
                next_words(&tool, &value, turn.steps.len()),
            ));
            turn.thread.clone_from(&thread);
            put(s, &actor, index, tick, thread);
            vec![]
        }
        ("web_search", None) if !query.is_empty() => {
            turn.steps.push(AiStep {
                tool,
                query: query.clone(),
                found: 0,
            });
            turn.thread = thread;
            // The search engine answers within the second; whoever answers the site's
            // questions looks again then.
            s.people.web_wait = tick + 1_000_000;
            vec![ServiceEffect::Http {
                request: HttpRequest::get(web::html::href(WEB_SEARCH, &[("q", query.as_str())])),
                reply_token: format!("aiweb:{actor}:{index}"),
            }]
        }
        _ => {
            thread.push(AskMessage::new(
                "user",
                "That is not one of the tools, and not an answer. Reply with one JSON object: a tool call or {\"answer\": ...}.",
            ));
            turn.steps.push(AiStep {
                tool: "none".into(),
                query: String::new(),
                found: 0,
            });
            turn.thread.clone_from(&thread);
            put(s, &actor, index, tick, thread);
            vec![]
        }
    }
}
fn next_words(tool: &str, result: &Value, steps: usize) -> String {
    format!(
        "Result of {tool}:\n{result}\n\n{}",
        if steps >= MAX_STEPS - 1 {
            "You have used your tool calls. Answer now with {\"answer\": ...}."
        } else {
            "Call another tool, or answer."
        }
    )
}
/// The search engine's answer to a `web_search` call: the model reads it next.
pub(crate) fn web_answer(s: &mut ShopState, rest: &str, result: &Result<HttpResponse>, tick: u64) {
    s.people.web_wait = 0;
    let Some((actor, index, turn)) = turn_of(s, rest) else {
        return;
    };
    if turn.state != "thinking" {
        return;
    }
    let hits: Option<Vec<WebHit>> = result
        .as_ref()
        .ok()
        .filter(|r| r.status == 200)
        .and_then(|r| serde_json::from_slice::<Value>(&r.body).ok())
        .map(|found| {
            found["results"]
                .as_array()
                .into_iter()
                .flatten()
                .take(5)
                .map(|h| WebHit {
                    title: web::text(h, "title"),
                    url: web::text(h, "url"),
                    snippet: web::text(h, "snippet"),
                })
                .collect()
        });
    let value = match &hits {
        Some(hits) => json!({"results": hits}),
        None => json!({"error": "the web search could not be reached"}),
    };
    if let Some(step) = turn.steps.last_mut() {
        step.found = hits.as_ref().map_or(0, |h| h.len() as u64);
    }
    for hit in hits.into_iter().flatten() {
        if !turn.web.iter().any(|w| w.url == hit.url) && turn.web.len() < 8 {
            turn.web.push(hit);
        }
    }
    let mut thread = turn.thread.clone();
    thread.push(AskMessage::new(
        "user",
        next_words("web_search", &value, turn.steps.len()),
    ));
    turn.thread.clone_from(&thread);
    put(s, &actor, index, tick, thread);
}

impl WView<'_> {
    /// AI Mode: `ask` (`ask-q`, `ask-go`), and for each question `turn-<n>` with `-q`,
    /// `-state`, `-a` (the answer), `-step-<i>` (what it looked up), `-p-<listing>`,
    /// `-s-<supplier>`, `-web` and `-w-<i>`.
    pub(crate) fn ai(&self) -> Result<HttpResponse> {
        let s = self.s;
        let turns = s.ai.get(self.actor).map(Vec::as_slice).unwrap_or_default();
        let mut main = vec![
            el("h1").id("lead").class("lead").text("AI Mode"),
            el("p").class("sub-lead").text(
                "Ask in your own words. The assistant searches the listings and suppliers \
                 on this site, and the web, and answers from what it finds.",
            ),
            form("ask", "/ai", "post")
                .class("compose")
                .child(
                    text_input("ask-q", "q", "")
                        .attr("aria-label", "Your question")
                        .attr(
                            "placeholder",
                            "For example: 200 servo motors for a rover, shipped from stock",
                        ),
                )
                .child(button("ask-go", "Ask").class("primary")),
        ];
        if turns.is_empty() {
            main.push(
                el("p")
                    .id("empty")
                    .class("empty")
                    .text("Nothing asked yet."),
            );
        }
        for (n, turn) in turns.iter().enumerate().rev() {
            let id = format!("turn-{n}");
            let mut block = el("section")
                .id(id.as_str())
                .class("turn")
                .child(el("h2").id(format!("{id}-q")).text(turn.q.as_str()))
                .child(el("p").class("fine").text(stamp(turn.tick)));
            block = match turn.state.as_str() {
                "done" => block.child(
                    el("p")
                        .id(format!("{id}-a"))
                        .class("desc")
                        .text(turn.answer.as_str()),
                ),
                "failed" => block.child(
                    el("p")
                        .id(format!("{id}-state"))
                        .class("status")
                        .text("The assistant could not answer this. Ask again in other words."),
                ),
                _ => block.child(
                    el("p")
                        .id(format!("{id}-state"))
                        .class("fine")
                        .text("Thinking. Reload the page to see the answer."),
                ),
            };
            block = block
                .each(
                    turn.listings.iter().filter_map(|p| s.products.get(p)),
                    |p| {
                        self.lnk(
                            &format!("{id}-p-{}", p.id),
                            &Self::product_url(&p.id),
                            format!(
                                "{}: {} each at {} {}, {}",
                                p.title,
                                money(p.unit_price(p.min_order())),
                                thousands(p.min_order()),
                                p.unit_word(p.min_order()),
                                min_order(p)
                            ),
                        )
                        .class("cite")
                    },
                )
                .each(
                    turn.suppliers.iter().filter_map(|x| s.suppliers.get(x)),
                    |x| {
                        self.lnk(
                            &format!("{id}-s-{}", x.id),
                            &format!("/supplier/{}", x.id),
                            format!("{}, {}: {}", x.name, x.location, Self::supplier_rating(x)),
                        )
                        .class("cite")
                    },
                );
            if !turn.steps.is_empty() {
                block = block
                    .child(el("h3").text("What it looked up"))
                    .child(
                        div("steps").each(turn.steps.iter().enumerate(), |(i, step)| {
                            el("p").id(format!("{id}-step-{i}")).class("fine").text(
                                match step.tool.as_str() {
                                    "search_listings" => format!(
                                        "Searched listings for \"{}\": {} found",
                                        step.query, step.found
                                    ),
                                    "supplier" => format!(
                                        "Looked up suppliers for \"{}\": {} found",
                                        step.query, step.found
                                    ),
                                    "web_search" => format!(
                                        "Searched the web for \"{}\": {} found",
                                        step.query, step.found
                                    ),
                                    _ => "Tried something that is not a tool".to_owned(),
                                },
                            )
                        }),
                    );
            }
            if !turn.web.is_empty() {
                block = block.child(el("h3").text("From the web")).child(
                    div("web").id(format!("{id}-web")).each(
                        turn.web.iter().enumerate(),
                        |(i, hit)| {
                            spaced(
                                el("a")
                                    .id(format!("{id}-w-{i}"))
                                    .attr("href", hit.url.as_str())
                                    .class("cite"),
                                [
                                    el("b").text(hit.title.as_str()),
                                    span("fine").text(hit.snippet.as_str()),
                                ],
                            )
                        },
                    ),
                );
            }
            main.push(block);
        }
        self.document("AI Mode", "ai", "", main)
    }
}
