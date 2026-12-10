//! Government on the simulated internet: offices whose portals take applications and
//! filings, check them, charge for them, keep a register of what they issued, expect
//! filings back on the world clock and mail letters about all of it.
//!
//! `agency` is one office. It is data-driven: what it offers is a set of `programs` in
//! its seed (see `config`), each a multi-page form with uploads, computed amounts, a fee,
//! a review (instant, queued for business days, or by staff) against declared rules and
//! lookups at other offices, and what an approval issues: a record with the filings it
//! then owes, the inspections it needs and the letter that says so. Accounts are proofed
//! against identity records; a person they cannot match is mailed a code.
//!
//! `postal` is the mailbox the letters arrive in, business days after they are mailed.
//!
//! Simulated only: no real government, identity record, card network or bank is
//! involved, and every amount is integer cents.
use cw_protocol::Result;
use cw_sdk::Registry;

pub mod agency;
pub mod cal;
pub mod config;
pub mod engine;
pub mod pages;
pub mod postal;
pub mod util;

pub use agency::AgencyService;
pub use engine::AgencyState;
pub use postal::{PostalService, PostalState};

/// The kinds this crate registers.
pub const KINDS: [&str; 2] = ["agency", "postal"];

pub fn register(registry: &mut Registry) -> Result<()> {
    registry.register(AgencyService)?;
    registry.register(PostalService)
}
