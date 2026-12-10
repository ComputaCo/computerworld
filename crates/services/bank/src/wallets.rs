//! A card in a device wallet. In this world Apple Pay and Google Pay are network tokens:
//! the cardholder asks the bank to add a card, the bank asks the card network for a token
//! (`POST /tokens`), and from then on the network pays with the card behind the token
//! while the merchant sees neither the number nor the security code. The bank keeps only
//! which wallets a card is in (`Card::wallets`, wallet -> token id).
//!
//! Routes: `GET /cards`, `POST /api/cards/<card>/wallets` and
//! `POST /api/cards/<card>/wallets/remove`, each with `wallet` = `apple` or `google`.
//!
//! Element ids on "Cards": `lead`, `crumb-pay`, `cards-none`, `cards-note`, and for each
//! card `card-<id>-name`, `card-<id>-number`, `card-<id>-expiry`, `card-<id>-status`,
//! `card-<id>-wallets`, and one form per wallet with nothing to type: `add-apple-<id>` or
//! `remove-apple-<id>`, `add-google-<id>` or `remove-google-<id>` (its button `…-go`).
//! The page never prints a card's full number or its security code.
use crate::rails::{post_json, Card};
use crate::view::Chrome;
use crate::BankState;
use cw_finance_rails::{self as rails, wallet_name, WALLETS};
use cw_protocol::{HttpResponse, Result};
use cw_sdk::ServiceEffect;
use cw_service_common::html::{button, div, el, form, hidden, link, Html};
use serde_json::{json, Value};

impl BankState {
    /// The actor's cards: those on an account the actor may use.
    pub fn cards_of(&self, actor: &str) -> Vec<&Card> {
        self.cards
            .values()
            .filter(|c| self.account(actor, &c.account).is_ok())
            .collect()
    }
    fn card_for(&self, actor: &str, card: &str) -> std::result::Result<&Card, String> {
        self.cards
            .get(card)
            .filter(|c| self.account(actor, &c.account).is_ok())
            .ok_or_else(|| "card unavailable".to_owned())
    }
    /// The cardholder adds a card to a wallet: the network is asked for a token, and the
    /// card is in the wallet once it answers (`wallet_answered`).
    pub fn add_to_wallet(
        &mut self,
        actor: &str,
        card: &str,
        wallet: &str,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Value, String> {
        let c = self.card_for(actor, card)?;
        let name = wallet_name(wallet).ok_or("choose a wallet: apple or google")?;
        if c.status != "active" {
            return Err(format!(
                "a {} card cannot be added to {name}",
                if c.status.is_empty() {
                    "closed"
                } else {
                    &c.status
                }
            ));
        }
        if c.wallets.contains_key(wallet) {
            return Err(format!("conflict: this card is already in {name}"));
        }
        if self.cardnet.is_empty() {
            return Err(format!(
                "{} is not on a card network, so its cards cannot be added to {name}",
                self.brand
            ));
        }
        effects.push(ServiceEffect::Http {
            request: post_json(
                self.cardnet.url("/tokens"),
                &json!({"pan": c.pan, "expiry": c.expiry, "wallet": wallet,
                        "holder": actor, "card": c.id}),
            ),
            reply_token: format!("token:{}:{wallet}", c.id),
        });
        Ok(json!({"card": c.id, "wallet": wallet, "status": "requested"}))
    }
    /// The network's answer to a token request. A refusal leaves the card out of the wallet.
    pub fn wallet_answered(&mut self, card: &str, wallet: &str, ok: bool, body: &Value) {
        let token = body.get("token").and_then(Value::as_str).unwrap_or("");
        if !ok || token.is_empty() || wallet_name(wallet).is_none() {
            return;
        }
        if let Some(c) = self.cards.get_mut(card) {
            c.wallets.insert(wallet.to_owned(), token.to_owned());
        }
    }
    /// The cardholder takes a card out of a wallet, and the network is told to stop
    /// honoring the token.
    pub fn remove_from_wallet(
        &mut self,
        actor: &str,
        card: &str,
        wallet: &str,
        effects: &mut Vec<ServiceEffect>,
    ) -> std::result::Result<Value, String> {
        let id = self.card_for(actor, card)?.id.clone();
        let name = wallet_name(wallet).ok_or("choose a wallet: apple or google")?;
        let token = self
            .cards
            .get_mut(&id)
            .and_then(|c| c.wallets.remove(wallet))
            .ok_or_else(|| format!("this card is not in {name}"))?;
        if !self.cardnet.is_empty() {
            effects.push(ServiceEffect::Http {
                request: post_json(
                    self.cardnet.url(&format!("/tokens/{token}/remove")),
                    &json!({}),
                ),
                reply_token: "notify".into(),
            });
        }
        Ok(json!({"card": id, "wallet": wallet, "status": "removed", "token": token}))
    }
}

/// "In Apple Pay, Google Pay", in the order the wallets are listed everywhere.
fn wallets_line(c: &Card) -> String {
    let names: Vec<&str> = WALLETS
        .iter()
        .filter(|(id, _)| c.wallets.contains_key(*id))
        .map(|(_, name)| *name)
        .collect();
    if names.is_empty() {
        "In no wallet".to_owned()
    } else {
        format!("In {}", names.join(", "))
    }
}

/// "Cards": each of the actor's cards and the wallets it is in. `note` is what the form
/// just sent did.
pub(crate) fn page(s: &BankState, actor: &str, note: Option<&str>) -> Result<HttpResponse> {
    let p = Chrome::read(s, actor);
    let cards = s.cards_of(actor);
    let panels = cards.iter().map(|c| {
        let last4 = rails::last4(&c.pan);
        let name = s
            .accounts
            .get(&c.account)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "Card".to_owned());
        let fact = |part: &str, text: String| {
            el("p")
                .id(format!("card-{}-{part}", c.id))
                .class("hint")
                .text(text)
        };
        let panel = el("section")
            .class("panel formcard")
            .child(el("h2").id(format!("card-{}-name", c.id)).text(name))
            .child(fact("number", format!("Card ending {last4}")))
            .child(fact("expiry", format!("Expires {}", c.expiry)))
            .child(fact("status", format!("Status: {}", c.status)))
            .child(fact("wallets", wallets_line(c)));
        WALLETS.iter().fold(panel, |panel, (wallet, wallet_name)| {
            let wallets = format!("/api/cards/{}/wallets", c.id);
            if c.wallets.contains_key(*wallet) {
                let id = format!("remove-{wallet}-{}", c.id);
                panel.child(
                    form(&id, format!("{wallets}/remove"), "post")
                        .child(hidden("wallet", wallet))
                        .child(
                            button(
                                &format!("{id}-go"),
                                format!("Remove card ending {last4} from {wallet_name}"),
                            )
                            .class("btn ghost"),
                        ),
                )
            } else if c.status == "active" && !s.cardnet.is_empty() {
                let id = format!("add-{wallet}-{}", c.id);
                panel.child(
                    form(&id, wallets, "post")
                        .child(hidden("wallet", wallet))
                        .child(
                            button(
                                &format!("{id}-go"),
                                format!("Add card ending {last4} to {wallet_name}"),
                            )
                            .class("btn"),
                        ),
                )
            } else {
                panel
            }
        })
    });
    let body: Vec<Html> = vec![
        el("section").class("summary").child(
            div("title")
                .child(link("crumb-pay", "/transfers", "Back to transfers").class("crumb"))
                .child(el("h1").id("lead").text("Cards")),
        ),
        div("board").child(
            div("col main-col")
                .maybe(note.map(|n| {
                    el("section")
                        .class("panel formcard")
                        .child(el("p").id("cards-note").class("done").text(n))
                }))
                .when(cards.is_empty(), |n| {
                    n.child(
                        el("section").class("panel formcard").child(
                            el("p")
                                .id("cards-none")
                                .class("hint")
                                .text("No cards are issued in your name."),
                        ),
                    )
                })
                .children(panels),
        ),
    ];
    p.document(
        &format!("Cards — {}", s.brand),
        "page-transfers",
        "pay",
        body,
    )
}

/// What the page says after a form: the request is on its way, or the card is out.
pub(crate) fn note(s: &BankState, value: &Value) -> String {
    let text = |k: &str| value.get(k).and_then(Value::as_str).unwrap_or_default();
    let wallet = wallet_name(text("wallet")).unwrap_or("the wallet");
    let last4 = s
        .cards
        .get(text("card"))
        .map(|c| rails::last4(&c.pan))
        .unwrap_or_default();
    if text("status") == "removed" {
        format!("Card ending {last4} was removed from {wallet}.")
    } else {
        format!(
            "Card ending {last4} is being added to {wallet}. It is listed here once the card \
             network has answered."
        )
    }
}
