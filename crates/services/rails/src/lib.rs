//! What every institution on the simulated money rails agrees on: the banking calendar on
//! the world clock, ABA routing numbers, IBANs, NACHA return codes, and the messages banks,
//! the ACH and wire operator, the SEPA operator, the card network and an acquirer send each
//! other.
//!
//! Nothing here is a service. The banks (`cw-service-bank`), the operator and the card
//! network (`cw-service-finance`) and the acquirer (`payments` in `cw-service-business`)
//! all speak these types over the synthetic network, so a message one side writes is the
//! message the other side reads.
//!
//! Simulated money only: no routing number, card number or network here is real, and
//! every amount is integer cents.
pub mod iban;
pub mod msg;
pub mod routing;
pub mod time;

pub use msg::*;

/// `-123456` -> `-$1,234.56`.
pub fn money(cents: i64) -> String {
    let n = cents.unsigned_abs();
    let digits = (n / 100).to_string();
    let mut whole = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            whole.push(',');
        }
        whole.push(d);
    }
    format!(
        "{}${whole}.{:02}",
        if cents < 0 { "-" } else { "" },
        n % 100
    )
}

/// `money` in the currency a bank keeps its accounts in: `EUR` prints `€`, anything else
/// the dollar sign. `-123456` in euro -> `-€1,234.56`.
pub fn money_in(currency: &str, cents: i64) -> String {
    let text = money(cents);
    if currency.eq_ignore_ascii_case("EUR") {
        text.replacen('$', "€", 1)
    } else {
        text
    }
}

/// What a person types for an amount: `12`, `12.5`, `$1,234.50`, or a bare count of cents
/// when `cents` says the field is in cents. Never a float.
pub fn parse_money(text: &str) -> Result<i64, String> {
    let t: String = text
        .trim()
        .trim_start_matches(['$', '€'])
        .chars()
        .filter(|c| *c != ',')
        .collect();
    let bad = || format!("{text:?} is not an amount");
    let (whole, frac) = t.split_once('.').unwrap_or((&t, ""));
    if (whole.is_empty() && frac.is_empty())
        || !whole.chars().all(|c| c.is_ascii_digit())
        || !frac.chars().all(|c| c.is_ascii_digit())
        || frac.len() > 2
        || whole.len() > 11
    {
        return Err(bad());
    }
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().map_err(|_| bad())?
    };
    let frac: i64 = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().map_err(|_| bad())? * 10,
        _ => frac.parse().map_err(|_| bad())?,
    };
    Ok(whole * 100 + frac)
}

/// `a * bps / 10_000`, rounded half up, in integers.
pub fn bps(amount: i64, bps: i64) -> i64 {
    (amount * bps + 5_000).div_euclid(10_000)
}

/// The last four characters of an account or card number, as a statement prints them.
pub fn last4(number: &str) -> String {
    let digits: Vec<char> = number.chars().filter(char::is_ascii_digit).collect();
    digits[digits.len().saturating_sub(4)..].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn money_prints_and_parses_in_integers() {
        assert_eq!(money(-123_456), "-$1,234.56");
        assert_eq!(money(5), "$0.05");
        assert_eq!(parse_money("$1,234.5"), Ok(123_450));
        assert_eq!(parse_money("12"), Ok(1_200));
        assert_eq!(parse_money("€123.45"), Ok(12_345));
        assert_eq!(money_in("EUR", -123_456), "-€1,234.56");
        assert_eq!(money_in("", 5), "$0.05");
        assert_eq!(money_in("USD", 5), "$0.05");
        for bad in ["", "1.234", "-3", "abc", "$"] {
            assert!(parse_money(bad).is_err(), "{bad}");
        }
        assert_eq!(bps(10_000, 290), 290);
        assert_eq!(bps(3_333, 290), 97);
        assert_eq!(last4("0001 2345 6789"), "6789");
    }
}
