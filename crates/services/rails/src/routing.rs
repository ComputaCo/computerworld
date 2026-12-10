//! ABA routing transit numbers: nine digits whose weighted sum (3, 7, 1 repeating) is a
//! multiple of ten. A typo in one digit always fails the check, which is why a bank
//! refuses one at the form rather than sending an entry the operator would return R13.

/// Whether `rtn` is nine digits that pass the ABA check.
pub fn valid(rtn: &str) -> bool {
    let digits: Vec<u32> = rtn.chars().filter_map(|c| c.to_digit(10)).collect();
    if digits.len() != 9 || rtn.len() != 9 {
        return false;
    }
    let w = [3, 7, 1, 3, 7, 1, 3, 7, 1];
    digits.iter().zip(w).map(|(d, w)| d * w).sum::<u32>() % 10 == 0
}

/// The check digit that completes an eight-digit prefix.
pub fn complete(prefix: &str) -> Option<String> {
    let digits: Vec<u32> = prefix.chars().filter_map(|c| c.to_digit(10)).collect();
    if digits.len() != 8 || prefix.len() != 8 {
        return None;
    }
    let w = [3, 7, 1, 3, 7, 1, 3, 7];
    let sum: u32 = digits.iter().zip(w).map(|(d, w)| d * w).sum();
    Some(format!("{prefix}{}", (10 - sum % 10) % 10))
}

/// Whether a card number passes the Luhn check.
pub fn luhn(digits: &str) -> bool {
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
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

/// A card number's digits, spaces and dashes dropped.
pub fn pan_digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_check_digit_catches_a_typo() {
        let rtn = complete("12500010").unwrap();
        assert!(valid(&rtn));
        let mut bad: Vec<char> = rtn.chars().collect();
        bad[3] = if bad[3] == '9' { '0' } else { '9' };
        assert!(!valid(&bad.into_iter().collect::<String>()));
        assert!(!valid("12345"));
        assert!(luhn("4242424242424242"));
        assert!(!luhn("4242424242424241"));
    }
}
