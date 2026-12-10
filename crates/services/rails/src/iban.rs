//! IBANs: a country, two check digits and the country's own account number (the BBAN),
//! which begins with the bank's code. The check is ISO 7064 mod 97-10: move the first four
//! characters to the end, read letters as 10 to 35, and the number must leave 1 when
//! divided by 97. A typo in one character always fails it, which is why a bank refuses one
//! at the form.
//!
//! The bank code is what lets a sender name no BIC: the operator finds the creditor's bank
//! from the IBAN's country and bank code.

/// Where each country keeps the bank code inside its IBAN: the country, the IBAN's whole
/// length, and the bank code's range.
const LAYOUTS: &[(&str, usize, std::ops::Range<usize>)] = &[
    ("AT", 20, 4..9),
    ("BE", 16, 4..7),
    ("DE", 22, 4..12),
    ("ES", 24, 4..8),
    ("FR", 27, 4..9),
    ("IT", 27, 5..10),
    ("NL", 18, 4..8),
];

/// What a person typed, as the rails carry it: no spaces, upper case.
pub fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}
/// The remainder mod 97 of `text` read as ISO 7064 digits, or `None` for a character that
/// is neither a digit nor a letter.
fn mod97(text: impl Iterator<Item = char>) -> Option<u32> {
    let mut rem = 0u32;
    for c in text {
        let v = c.to_digit(36)?;
        rem = if v < 10 {
            (rem * 10 + v) % 97
        } else {
            (rem * 100 + v) % 97
        };
    }
    Some(rem)
}
/// Whether `iban` (already normalized) is well formed, of its country's length when the
/// country is one this module knows, and passes the mod 97 check.
pub fn valid(iban: &str) -> bool {
    if !(15..=34).contains(&iban.len())
        || !iban
            .chars()
            .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        || !iban[..2].chars().all(|c| c.is_ascii_uppercase())
        || !iban[2..4].chars().all(|c| c.is_ascii_digit())
    {
        return false;
    }
    if LAYOUTS
        .iter()
        .any(|(country, len, _)| *country == &iban[..2] && *len != iban.len())
    {
        return false;
    }
    mod97(iban[4..].chars().chain(iban[..4].chars())) == Some(1)
}
/// The IBAN of a BBAN in a country: the check digits are computed.
pub fn compose(country: &str, bban: &str) -> Option<String> {
    let (country, bban) = (normalize(country), normalize(bban));
    if country.len() != 2 || bban.is_empty() {
        return None;
    }
    let rem = mod97(bban.chars().chain(country.chars()).chain("00".chars()))?;
    let iban = format!("{country}{:02}{bban}", 98 - rem);
    valid(&iban).then_some(iban)
}
/// The IBAN's country: its first two letters.
pub fn country(iban: &str) -> &str {
    iban.get(..2).unwrap_or_default()
}
/// The bank's code inside a valid IBAN of a country this module knows.
pub fn bank_code(iban: &str) -> Option<&str> {
    let (_, _, range) = LAYOUTS.iter().find(|(c, _, _)| *c == country(iban))?;
    iban.get(range.clone())
}
/// `NL91 ABNA 0417 1643 00`: in groups of four, as a statement prints it.
pub fn pretty(iban: &str) -> String {
    let chars: Vec<char> = iban.chars().collect();
    chars
        .chunks(4)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_check_digits_catch_a_typo_and_the_bank_code_is_read_from_the_iban() {
        // Invented accounts at invented banks: bank code CWTU in the Netherlands, 99000101
        // in Germany (no German bank code begins with 9).
        let nl = compose("NL", "CWTU0000000001").unwrap();
        let de = compose("DE", "990001010000001001").unwrap();
        assert_eq!(nl.len(), 18);
        assert_eq!(de.len(), 22);
        assert!(valid(&nl) && valid(&de));
        assert_eq!((country(&nl), bank_code(&nl)), ("NL", Some("CWTU")));
        assert_eq!((country(&de), bank_code(&de)), ("DE", Some("99000101")));
        // One wrong digit, two digits swapped, a wrong length, a lower-case or spaced form.
        let mut typo: Vec<char> = de.chars().collect();
        typo[21] = if typo[21] == '7' { '8' } else { '7' };
        assert!(!valid(&typo.iter().collect::<String>()));
        let mut swapped: Vec<char> = de.chars().collect();
        swapped.swap(20, 21);
        assert!(!valid(&swapped.iter().collect::<String>()));
        assert!(!valid(&nl[..17]));
        assert!(!valid(&format!("{nl}0")));
        assert!(!valid(&nl.to_ascii_lowercase()));
        assert_eq!(normalize(&pretty(&nl).to_ascii_lowercase()), nl);
        assert!(pretty(&nl).starts_with(&format!("{} CWTU 0000", &nl[..4])));
        for bad in ["", "NL", "12345678901234567890", "NLAACWTU0000000001", "é"] {
            assert!(!valid(bad), "{bad}");
        }
        // A country this module has no layout for still validates, with no bank code.
        let other = compose("LU", "0019400644750000").unwrap();
        assert!(valid(&other));
        assert_eq!(bank_code(&other), None);
        assert_eq!(compose("N", "1"), None);
        assert_eq!(compose("NL", "CWTU-1"), None);
    }
}
