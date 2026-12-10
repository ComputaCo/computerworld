//! Doing business on the simulated internet: static hosting with a registrar
//! (`hosting`), card payments with payment links and webhooks (`payments`), and
//! self-serve advertising whose ads publishers' pages serve (`ads`).
//!
//! The three meet only over the synthetic network. A deploy fetches a repository from a
//! git service; a payment posts its event to whatever webhook endpoint the business
//! added, which an ads platform's conversion endpoint answers; an ad reaches a publisher's
//! page through the tag the page loads. Each keeps its own records, so each can be
//! checked on its own in `World::inspect()`.
//!
//! Simulated money only: no real card network, registrar or ad exchange is involved, and
//! every amount is integer cents.
use cw_protocol::Result;
use cw_sdk::Registry;

pub mod acquiring;
pub mod ads;
pub mod hosting;
pub mod kit;
pub mod payments;

pub use ads::AdsService;
pub use hosting::HostingService;
pub use kit::{money, parse_money};
pub use payments::PaymentsService;

/// The kinds this crate registers.
pub const KINDS: [&str; 3] = ["ads", "hosting", "payments"];

pub fn register(registry: &mut Registry) -> Result<()> {
    registry.register(HostingService)?;
    registry.register(PaymentsService)?;
    registry.register(AdsService)
}
