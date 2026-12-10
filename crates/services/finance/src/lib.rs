//! Money infrastructure on the simulated internet: the ACH and wire operator every bank
//! with a routing number settles through (`clearing`), the card network between the
//! banks that issue cards and the processors that accept them (`cardnet`), the SEPA
//! operator the euro banks settle credit transfers through (`sepa`), the pay-by-bank
//! pages that hand a buyer to their bank to approve one (`paybybank`), the pay-later
//! providers that pay a merchant in full and collect from the buyer in instalments
//! (`bnpl`), and the accounting software a business keeps its books in (`ledger`).
//!
//! Each keeps its own records under `/state/services/<id>/state`, and each meets the banks
//! and processors only over the synthetic network, so every hop has its latency and every
//! settlement its time on the world clock.
//!
//! Simulated money only: no real routing number, card or network is involved.
use cw_protocol::Result;
use cw_sdk::Registry;

pub mod bnpl;
pub mod cardnet;
pub mod clearing;
pub mod ledger;
pub mod paybybank;

pub use bnpl::BnplService;
pub use cardnet::CardnetService;
pub use clearing::{ClearingService, SepaService};
pub use ledger::LedgerService;
pub use paybybank::PayByBankService;

/// The kinds this crate registers.
pub const KINDS: [&str; 6] = ["bnpl", "cardnet", "clearing", "ledger", "paybybank", "sepa"];

pub fn register(registry: &mut Registry) -> Result<()> {
    registry.register(BnplService)?;
    registry.register(ClearingService)?;
    registry.register(SepaService)?;
    registry.register(PayByBankService)?;
    registry.register(CardnetService)?;
    registry.register(LedgerService)
}
