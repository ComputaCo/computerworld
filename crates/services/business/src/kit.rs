//! What the three dashboards share: money in integer cents, the page shell, form fields,
//! the Post/Redirect/Get answer a browser form gets, and a deterministic code generator.
use cw_protocol::{HttpRequest, HttpResponse, Result};
use cw_service_common::html::Html;
use std::collections::BTreeMap;

// The back-office desk's shared parts are the open core's (cw_service_common::desk); these dashboards add their own
// money type (unsigned cents), a lowercased list, forms posted only urlencoded, and their redirects.
use cw_service_common::desk;
pub use cw_service_common::desk::{
    area, code, field, field_hint, host, see_other, slug, stat, typed,
};

pub(crate) const CSS: &str = include_str!("business.css");

/// `123456` -> `$1,234.56` (cw_service_common::desk::money, which also signs a negative amount).
pub fn money(cents: u64) -> String {
    desk::money(cents as i64)
}

/// `$1,234.56` -> `123456`; the desk's parser, which takes no sign, so its amount is never negative.
pub fn parse_money(text: &str) -> std::result::Result<u64, String> {
    desk::parse_money(text).map(|v| v as u64)
}

/// A comma list as typed: trimmed, lowercased, empty items dropped, each once, in order.
pub fn list(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for item in text.split(',') {
        let item = item.trim().to_ascii_lowercase();
        if !item.is_empty() && !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// A browser's form post, as opposed to an API client's JSON.
pub fn submitted(r: &HttpRequest) -> bool {
    r.header("content-type")
        .is_some_and(|h| h.starts_with("application/x-www-form-urlencoded"))
}

pub fn redirect(location: &str) -> HttpResponse {
    HttpResponse {
        status: 302,
        headers: BTreeMap::from([("location".into(), location.to_owned())]),
        body: vec![],
    }
}

/// The desk's shell (cw_service_common::desk) in these dashboards' own sheet.
pub struct Shell<'a>(pub desk::Shell<'a>);
impl Shell<'_> {
    pub fn page(&self, title: &str, current: &str, main: Vec<Html>) -> Result<HttpResponse> {
        self.0.page_styled(CSS, title, current, main)
    }
    /// A refused form, said in words on a page rather than as a JSON error.
    pub fn refused(&self, message: &str, back: &str) -> Result<HttpResponse> {
        self.0.refused_styled(CSS, message, back)
    }
}

/// A page refreshing itself every `seconds` while something finishes on the world clock.
pub fn refreshing(response: HttpResponse, seconds: u32, path: &str) -> HttpResponse {
    let mut r = response;
    r.headers
        .insert("refresh".into(), format!("{seconds}; url={path}"));
    r
}

pub fn refuse(shell: &Shell, r: &HttpRequest, message: &str, back: &str) -> Result<HttpResponse> {
    if submitted(r) {
        shell.refused(message, back)
    } else {
        cw_service_common::error(400, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn money_round_trips_through_what_people_type() {
        assert_eq!(money(0), "$0.00");
        assert_eq!(money(123_456_789), "$1,234,567.89");
        assert_eq!(money(4900), "$49.00");
        for (typed, cents) in [
            ("12", 1200),
            ("12.5", 1250),
            ("$1,234.56", 123_456),
            ("0.35", 35),
            (".5", 50),
        ] {
            assert_eq!(parse_money(typed), Ok(cents), "{typed}");
        }
        for bad in ["", "abc", "1.234", "-5", "1e3", "$"] {
            assert!(parse_money(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn slugs_lists_and_codes_are_stable() {
        assert_eq!(slug("  Brightloop Coffee Co. "), "brightloop-coffee-co");
        assert_eq!(list(" Coffee, tea ,coffee,, "), vec!["coffee", "tea"]);
        let a = code(&["acct", "1"], 12);
        assert_eq!(a.len(), 12);
        assert_eq!(a, code(&["acct", "1"], 12));
        assert_ne!(a, code(&["acct", "2"], 12));
    }
}
