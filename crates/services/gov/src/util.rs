//! What every office shares: money in integer cents, the check digits on card and bank
//! numbers, deterministic codes, the name normalisation a registry compares by, and the
//! `{{placeholder}}` filling letters are written with.
use std::collections::BTreeMap;

/// `123456` -> `$1,234.56`.
pub fn money(cents: u64) -> String {
    let dollars = (cents / 100).to_string();
    let mut grouped = String::new();
    for (i, c) in dollars.chars().enumerate() {
        if i > 0 && (dollars.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("${grouped}.{:02}", cents % 100)
}

/// What a person types for an amount: `12`, `12.5`, `$1,234.50`. Never a float.
pub fn parse_money(text: &str) -> Result<u64, String> {
    let t: String = text
        .trim()
        .trim_start_matches('$')
        .chars()
        .filter(|c| *c != ',')
        .collect();
    let bad = || format!("{:?} is not a dollar amount", text.trim());
    let (whole, frac) = t.split_once('.').unwrap_or((&t, ""));
    if (whole.is_empty() && frac.is_empty())
        || !whole.chars().all(|c| c.is_ascii_digit())
        || !frac.chars().all(|c| c.is_ascii_digit())
        || frac.len() > 2
        || whole.len() > 11
    {
        return Err(bad());
    }
    let whole: u64 = if whole.is_empty() {
        0
    } else {
        whole.parse().map_err(|_| bad())?
    };
    let frac: u64 = match frac.len() {
        0 => 0,
        1 => frac.parse::<u64>().map_err(|_| bad())? * 10,
        _ => frac.parse().map_err(|_| bad())?,
    };
    Ok(whole * 100 + frac)
}
/// Cents as a form shows them back: `1234.50`.
pub fn dollars(cents: u64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}

/// A measurement off a plan sheet, in thousandths: `48`, `4.5 ft`, `32 sq ft`.
pub fn milli(text: &str) -> Option<i64> {
    let t = text.trim();
    let end = t
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .unwrap_or(t.len());
    let num: String = t[..end].chars().filter(|c| *c != ',').collect();
    if num.is_empty() {
        return None;
    }
    let (whole, frac) = num.split_once('.').unwrap_or((&num, ""));
    if whole.is_empty() && frac.is_empty() || frac.contains('.') {
        return None;
    }
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let mut f = frac.chars().take(3).collect::<String>();
    while f.len() < 3 {
        f.push('0');
    }
    Some(whole.checked_mul(1000)? + f.parse::<i64>().ok()?)
}
/// Thousandths written back the way a reviewer would: `32`, `4.5`.
pub fn unmilli(v: i64) -> String {
    if v % 1000 == 0 {
        (v / 1000).to_string()
    } else {
        format!(
            "{}.{}",
            v / 1000,
            format!("{:03}", (v % 1000).abs()).trim_end_matches('0')
        )
    }
}

pub fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

pub fn luhn(digits: &str) -> bool {
    let mut sum = 0;
    for (i, c) in digits.chars().rev().enumerate() {
        let mut d = c.to_digit(10).unwrap_or(0);
        if i % 2 == 1 {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
    }
    sum % 10 == 0
}
/// The ABA routing number check: 3·(d1+d4+d7) + 7·(d2+d5+d8) + (d3+d6+d9) ≡ 0 (mod 10).
pub fn aba(routing: &str) -> bool {
    let d: Vec<u32> = routing.chars().filter_map(|c| c.to_digit(10)).collect();
    d.len() == 9
        && routing.chars().all(|c| c.is_ascii_digit())
        && (3 * (d[0] + d[3] + d[6]) + 7 * (d[1] + d[4] + d[7]) + d[2] + d[5] + d[8])
            .is_multiple_of(10)
}

fn fnv(parts: &[&str]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for b in part.bytes().chain(*b"\x1f") {
            h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}
/// A code drawn from what it names, never from a random source, in capitals and digits
/// without look-alikes, as a confirmation number is printed.
pub fn code(parts: &[&str], len: usize) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut out = String::new();
    let mut round = 0u64;
    while out.len() < len {
        let mut x = fnv(&[&fnv(parts).to_string(), &round.to_string()]);
        for _ in 0..8 {
            out.push(ALPHABET[(x % ALPHABET.len() as u64) as usize] as char);
            x /= ALPHABET.len() as u64;
        }
        round += 1;
    }
    out.truncate(len);
    out
}
/// A numeric code, as a mailed verification code is.
pub fn digit_code(parts: &[&str], len: u32) -> String {
    format!(
        "{:0width$}",
        fnv(parts) % 10u64.pow(len),
        width = len as usize
    )
}

/// The words a registry ignores when it asks whether two business names are the same:
/// designators, articles, punctuation and spacing. `The Northstar Press, L.L.C.` and
/// `Northstar Press LLC` are one name.
pub fn name_key(name: &str) -> String {
    const NOISE: &[&str] = &[
        "the",
        "a",
        "an",
        "and",
        "llc",
        "lc",
        "ltd",
        "limited",
        "liability",
        "company",
        "co",
        "inc",
        "incorporated",
        "corp",
        "corporation",
        "pllc",
        "lp",
        "llp",
    ];
    let cleaned: String = name
        .to_ascii_lowercase()
        .replace('&', " and ")
        .replace('.', "")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    cleaned
        .split_whitespace()
        .filter(|w| !NOISE.contains(w))
        .collect::<Vec<_>>()
        .join(" ")
}
/// Case- and space-insensitive equality, as a clerk compares two typed values.
pub fn same(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase()
            .replace(['.', ','], "")
    };
    norm(a) == norm(b)
}

/// `{{name}}` filled from `values`; an unknown placeholder is left as written.
pub fn fill(template: &str, values: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find("}}") {
            Some(end) => {
                let key = after[..end].trim();
                match values.get(key) {
                    Some(v) => out.push_str(v),
                    None => out.push_str(&rest[start..start + 2 + end + 2]),
                }
                rest = &after[end + 2..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// A plan sheet as an applicant uploads it: `Key: value` lines, keys compared without case.
pub fn sheet(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn money_and_measurements_parse_without_floats() {
        assert_eq!(parse_money("$1,234.5"), Ok(123_450));
        assert_eq!(parse_money("0"), Ok(0));
        assert!(parse_money("-5").is_err());
        assert!(parse_money("1.234").is_err());
        assert_eq!(money(123_450), "$1,234.50");
        assert_eq!(milli("48 sq ft"), Some(48_000));
        assert_eq!(milli("4.25"), Some(4_250));
        assert_eq!(milli("ft"), None);
        assert_eq!(unmilli(32_000), "32");
        assert_eq!(unmilli(4_500), "4.5");
    }
    #[test]
    fn check_digits_and_codes() {
        assert!(luhn("4242424242424242"));
        assert!(!luhn("4242424242424241"));
        assert!(aba("123456780"));
        assert!(!aba("123456789"));
        assert!(!aba("12345678"));
        assert_eq!(code(&["a"], 10), code(&["a"], 10));
        assert_ne!(code(&["a"], 10), code(&["b"], 10));
        assert_eq!(code(&["a"], 12).len(), 12);
        assert_eq!(digit_code(&["x"], 6).len(), 6);
    }
    #[test]
    fn names_compare_the_way_a_registry_does() {
        assert_eq!(
            name_key("The Northstar Press, L.L.C."),
            name_key("Northstar Press LLC")
        );
        assert_eq!(name_key("Smith & Sons Inc."), "smith sons");
        assert_ne!(name_key("Northstar Press"), name_key("Northstar Presses"));
        assert!(same("12  Harbor St.", "12 harbor st"));
    }
    #[test]
    fn letters_fill_and_sheets_parse() {
        let v = BTreeMap::from([("name".to_owned(), "Ada".to_owned())]);
        assert_eq!(fill("Dear {{name}}, {{x}}", &v), "Dear Ada, {{x}}");
        let s = sheet("Sign area (sq ft): 48\nHeight above grade (ft): 14\nnoise");
        assert_eq!(s["sign area (sq ft)"], "48");
        assert_eq!(s.len(), 2);
    }
}
