//! The messages on the rails, in the shape both ends read.
//!
//! ACH moves in batches: an originating bank (ODFI) collects its customers' entries until a
//! cut-off and sends them to the operator, which settles each at a window and delivers it
//! to the receiving bank (RDFI); the RDFI posts it or returns it with a NACHA reason code,
//! and the return travels back the same way. A wire goes through the operator one at a
//! time, final once it lands. A card payment is an authorization the issuer answers at once,
//! a clearing record the network carries at its daily cut-off, and, sometimes, a dispute.
//!
//! A SEPA credit transfer is addressed by IBAN alone. An ordinary one travels like an ACH
//! credit: the sending bank's file at its cut-off, the operator's window on the next
//! business day, a delivery to both banks. An instant one (SCT Inst) goes through the
//! operator one at a time, at any hour, and so does a return.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One ACH entry. `direction` is what the entry does to the *receiver's* account.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AchEntry {
    /// Fifteen digits: the ODFI's first eight routing digits and a sequence number.
    pub trace: String,
    /// `credit` (push money to the receiver) or `debit` (pull it from them).
    pub direction: String,
    /// `PPD` (a consumer), `CCD` (a business), `WEB` (authorised online).
    pub sec: String,
    pub amount_cents: i64,
    /// The originator, as the receiver's statement names it.
    pub company_name: String,
    /// What the entry is for, in ten characters or fewer: `PAYROLL`, `INVOICE`, `PAYOUT`.
    pub description: String,
    pub origin_routing: String,
    pub origin_account: String,
    pub receiver_routing: String,
    pub receiver_account: String,
    pub receiver_name: String,
    /// Free text that travels with the entry: an invoice number, a payout id.
    pub addenda: String,
    pub effective_date: String,
    pub same_day: bool,
    /// On a return: the trace of the entry it returns, and why.
    pub return_of: String,
    pub return_code: String,
}
impl AchEntry {
    pub fn is_return(&self) -> bool {
        !self.return_of.is_empty()
    }
}
/// An ODFI's file to the operator.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AchFile {
    pub routing: String,
    pub entries: Vec<AchEntry>,
}
/// The operator to a bank at a settlement window: entries for it to post (as RDFI), and
/// the traces of its own entries that settled (as ODFI).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AchDelivery {
    pub window: String,
    pub settlement_date: String,
    pub receive: Vec<AchEntry>,
    pub settled: Vec<String>,
}

/// A Fedwire funds transfer.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Wire {
    /// The sending bank's own reference.
    pub reference: String,
    /// The operator's input message accountability data, assigned when it accepts the wire.
    pub imad: String,
    pub amount_cents: i64,
    pub sender_routing: String,
    pub sender_account: String,
    pub sender_name: String,
    pub receiver_routing: String,
    pub receiver_account: String,
    pub receiver_name: String,
    pub memo: String,
    pub return_of: String,
    pub return_reason: String,
}

/// A SEPA credit transfer, in euro cents. The debtor pays the creditor.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SepaTransfer {
    /// The sending bank's own id for the transfer, which travels to the creditor's
    /// statement unchanged: its BIC, a dash and a sequence number.
    pub end_to_end: String,
    /// The operator's reference, assigned when it accepts the transfer.
    pub tx_id: String,
    pub amount_cents: i64,
    pub debtor_bic: String,
    pub debtor_iban: String,
    pub debtor_name: String,
    /// The creditor's bank. A sender leaves it empty: the operator reads the bank from
    /// the IBAN's bank code.
    pub creditor_bic: String,
    pub creditor_iban: String,
    pub creditor_name: String,
    /// The remittance information: an invoice or order reference.
    pub remittance: String,
    /// SCT Inst: passed on at once, at any hour.
    pub instant: bool,
    /// On a return: the `end_to_end` of the transfer it returns, and why.
    pub return_of: String,
    pub return_code: String,
    pub return_reason: String,
}
impl SepaTransfer {
    pub fn is_return(&self) -> bool {
        !self.return_of.is_empty()
    }
}
/// A bank's file of ordinary transfers to the SEPA operator, sent at its cut-off.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SepaFile {
    pub bic: String,
    pub transfers: Vec<SepaTransfer>,
}
/// The SEPA operator to a bank: transfers for it to credit (or returns of its own), and
/// the `end_to_end` ids of its own transfers that settled in the window.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SepaDelivery {
    /// Empty for an instant transfer or a return, which no window carries.
    pub window: String,
    pub settlement_date: String,
    pub receive: Vec<SepaTransfer>,
    pub settled: Vec<String>,
}
/// ISO 20022 reason codes the simulated banks and the operator return a transfer with.
pub fn sepa_return_reason(code: &str) -> &'static str {
    match code {
        "AC01" => "Incorrect account number",
        "AC04" => "Closed account number",
        "AC06" => "Blocked account",
        "RC01" => "Bank identifier incorrect",
        _ => "Returned",
    }
}

/// An acquirer asking the card network to ask the issuer.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AuthRequest {
    pub network_ref: String,
    pub pan: String,
    pub expiry: String,
    pub cvc: String,
    pub amount_cents: i64,
    pub merchant: String,
    pub mcc: String,
    /// The acquirer's host, where the answer is sent, and its own id for the payment.
    pub acquirer: String,
    pub acquirer_ref: String,
    /// `apple` or `google` when a device wallet's network token pays: the network fills in
    /// the card behind the token, and the issuer takes the token in place of the security
    /// code. Empty for a card the buyer typed.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub wallet: String,
}
/// The device wallets the network keeps tokens for, and the name a page gives each.
pub const WALLETS: &[(&str, &str)] = &[("apple", "Apple Pay"), ("google", "Google Pay")];
pub fn wallet_name(wallet: &str) -> Option<&'static str> {
    WALLETS
        .iter()
        .find(|(id, _)| *id == wallet)
        .map(|(_, name)| *name)
}
/// The issuer's answer, relayed by the network to the acquirer.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AuthResult {
    pub network_ref: String,
    pub acquirer_ref: String,
    pub approved: bool,
    /// ISO 8583 response code: `00`, `05`, `14`, `51`, `54`, `N7`, `62`.
    pub code: String,
    pub message: String,
    pub auth_code: String,
    pub issuer: String,
}
pub fn response_message(code: &str) -> &'static str {
    match code {
        "00" => "Approved",
        "05" => "Do not honor",
        "14" => "Invalid card number",
        "51" => "Insufficient funds",
        "54" => "Expired card",
        "N7" => "Security code mismatch",
        "62" => "Restricted card",
        "91" => "Issuer unavailable",
        _ => "Declined",
    }
}
/// What the network clears to an issuer at its cut-off: a captured sale, a refund, or the
/// release of an authorization the merchant never captured.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Clearing {
    pub network_ref: String,
    /// `sale`, `refund` or `reversal`.
    pub kind: String,
    pub amount_cents: i64,
    pub merchant: String,
    pub acquirer_ref: String,
    /// The refund's or capture's own id at the acquirer.
    pub item: String,
    /// The network's interchange to the issuer, and what the acquirer is paid, on a sale.
    pub interchange_cents: i64,
    pub network_fee_cents: i64,
    pub net_cents: i64,
    pub settlement_date: String,
}
/// A chargeback as it moves between issuer, network and acquirer.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Dispute {
    pub id: String,
    pub network_ref: String,
    pub acquirer_ref: String,
    pub issuer_ref: String,
    pub reason_code: String,
    pub amount_cents: i64,
    /// The tick by which the merchant's evidence must reach the network.
    pub evidence_due: u64,
    pub evidence: BTreeMap<String, String>,
    /// `won` (the merchant keeps the money) or `lost`, once decided.
    pub outcome: String,
}
/// The chargeback reasons the network accepts, Visa-numbered, and the evidence that answers
/// each: a merchant who supplies every key wins on review, one who supplies less loses.
pub const DISPUTE_REASONS: &[(&str, &str, &[&str])] = &[
    (
        "10.4",
        "Fraud: card-absent environment",
        &["receipt", "customer_communication"],
    ),
    ("12.6", "Duplicate processing", &["duplicate_explanation"]),
    (
        "13.1",
        "Merchandise or services not received",
        &["shipping_tracking", "delivery_confirmation"],
    ),
    (
        "13.3",
        "Not as described or defective",
        &["product_description", "customer_communication"],
    ),
];
pub fn dispute_reason(code: &str) -> Option<(&'static str, &'static [&'static str])> {
    DISPUTE_REASONS
        .iter()
        .find(|(c, _, _)| *c == code)
        .map(|(_, name, keys)| (*name, *keys))
}
/// Whether the evidence answers the reason: every required key present and non-blank.
pub fn compelling(code: &str, evidence: &BTreeMap<String, String>) -> bool {
    dispute_reason(code).is_some_and(|(_, keys)| {
        keys.iter()
            .all(|k| evidence.get(*k).is_some_and(|v| !v.trim().is_empty()))
    })
}

/// NACHA return reason codes the simulated banks use.
pub fn return_reason(code: &str) -> &'static str {
    match code {
        "R01" => "Insufficient funds",
        "R02" => "Account closed",
        "R03" => "No account / unable to locate account",
        "R04" => "Invalid account number structure",
        "R10" => "Customer advises originator is not known or not authorized",
        "R13" => "Invalid ACH routing number",
        "R16" => "Account frozen",
        "R29" => "Corporate customer advises not authorized",
        _ => "Returned",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn evidence_must_answer_the_reason() {
        let mut e = BTreeMap::new();
        e.insert("shipping_tracking".to_owned(), "1Z999".to_owned());
        assert!(!compelling("13.1", &e));
        e.insert("delivery_confirmation".to_owned(), "Signed by B".to_owned());
        assert!(compelling("13.1", &e));
        assert!(!compelling("13.3", &e));
        assert!(!compelling("99", &e));
        assert_eq!(return_reason("R01"), "Insufficient funds");
        assert_eq!(sepa_return_reason("AC04"), "Closed account number");
        let back = SepaTransfer {
            return_of: "CWTUNL01-0000001".into(),
            ..Default::default()
        };
        assert!(back.is_return() && !SepaTransfer::default().is_return());
    }
    #[test]
    fn a_typed_card_carries_no_wallet_and_a_tokenized_payment_names_its_own() {
        let typed = serde_json::to_value(AuthRequest::default()).unwrap();
        assert!(typed.get("wallet").is_none());
        let read: AuthRequest = serde_json::from_value(typed).unwrap();
        assert_eq!(read.wallet, "");
        let tokenized = AuthRequest {
            wallet: "apple".into(),
            ..Default::default()
        };
        assert_eq!(serde_json::to_value(&tokenized).unwrap()["wallet"], "apple");
        assert_eq!(wallet_name("google"), Some("Google Pay"));
        assert_eq!(wallet_name("samsung"), None);
    }
}
