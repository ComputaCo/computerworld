//! Civil dates on the world clock, by integer arithmetic only: the clock counts
//! microseconds from 2026-09-17 09:00 (a Thursday), the epoch mail and the native
//! Calendar read. Government runs on business days and end-of-day deadlines, so this is
//! what turns "ten business days" or "due the 20th of the following month" into a tick.

pub const SECOND: u64 = 1_000_000;
pub const MINUTE: u64 = 60 * SECOND;
pub const HOUR: u64 = 60 * MINUTE;
pub const DAY: u64 = 24 * HOUR;
/// The epoch is 09:00 on its day.
const EPOCH_OFFSET: u64 = 9 * HOUR;
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Days from 1970-01-01 to a civil date (Howard Hinnant's algorithm), signed.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}
fn epoch_days() -> i64 {
    days_from_civil(2026, 9, 17)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i64,
    pub month: u32,
    pub day: u32,
}
impl Date {
    pub fn new(year: i64, month: u32, day: u32) -> Option<Date> {
        (1..=12)
            .contains(&month)
            .then_some(())
            .filter(|_| day >= 1 && day <= month_length(year, month))
            .map(|_| Date { year, month, day })
    }
    /// Days since the world's epoch day; negative before it.
    pub fn index(&self) -> i64 {
        days_from_civil(self.year, self.month, self.day) - epoch_days()
    }
    pub fn from_index(index: i64) -> Date {
        let (year, month, day) = civil_from_days(index + epoch_days());
        Date { year, month, day }
    }
    /// 0 is Sunday.
    pub fn weekday(&self) -> u32 {
        (4 + self.index()).rem_euclid(7) as u32
    }
    pub fn business(&self) -> bool {
        !matches!(self.weekday(), 0 | 6)
    }
    /// The tick at `hour`:00 on this day, or 0 for a day before the epoch.
    pub fn at(&self, hour: u64) -> u64 {
        let i = self.index();
        if i < 0 {
            return 0;
        }
        (i as u64 * DAY + hour * HOUR).saturating_sub(EPOCH_OFFSET)
    }
    /// The last microsecond of this day.
    pub fn end(&self) -> u64 {
        Date::from_index(self.index() + 1).at(0).saturating_sub(1)
    }
    pub fn iso(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
    /// `October 20, 2026`.
    pub fn long(&self) -> String {
        format!(
            "{} {}, {}",
            MONTHS[self.month as usize - 1],
            self.day,
            self.year
        )
    }
    /// `10/20/2026`, as a form or a letter writes it.
    pub fn us(&self) -> String {
        format!("{:02}/{:02}/{:04}", self.month, self.day, self.year)
    }
    pub fn add_months(&self, months: u32) -> Date {
        let total = self.year * 12 + i64::from(self.month - 1) + i64::from(months);
        let (year, month) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
        Date {
            year,
            month,
            day: self.day.min(month_length(year, month)),
        }
    }
    pub fn month_end(&self) -> Date {
        Date {
            day: month_length(self.year, self.month),
            ..*self
        }
    }
    pub fn month_name(&self) -> &'static str {
        MONTHS[self.month as usize - 1]
    }
}
pub fn month_length(year: i64, month: u32) -> u32 {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 31,
    }
}
/// The civil date a tick falls on.
pub fn date(tick: u64) -> Date {
    Date::from_index(((tick + EPOCH_OFFSET) / DAY) as i64)
}
/// `October 20, 2026 at 2:05 PM`.
pub fn stamp(tick: u64) -> String {
    let minutes = (tick + EPOCH_OFFSET) % DAY / MINUTE;
    let (h, m) = (minutes / 60, minutes % 60);
    let (h12, half) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    format!("{} at {h12}:{m:02} {half}", date(tick).long())
}
/// `n` business days after the day `tick` falls on, at `hour`:00.
pub fn add_business_days(tick: u64, n: u64, hour: u64) -> u64 {
    let mut d = date(tick);
    let mut left = n;
    while left > 0 {
        d = Date::from_index(d.index() + 1);
        if d.business() {
            left -= 1;
        }
    }
    d.at(hour).max(tick)
}
/// What a person types for a date: `2026-10-20`, `10/20/2026` or `10/20/26`.
pub fn parse_date(text: &str) -> Option<Date> {
    let t = text.trim();
    if let Some((y, rest)) = t.split_once('-') {
        let (m, d) = rest.split_once('-')?;
        if y.len() != 4 {
            return None;
        }
        return Date::new(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    }
    let mut parts = t.split('/');
    let (m, d, y) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let year: i64 = match y.len() {
        2 => 2000 + y.parse::<i64>().ok()?,
        4 => y.parse().ok()?,
        _ => return None,
    };
    Date::new(year, m.parse().ok()?, d.parse().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_epoch_is_a_thursday_morning_and_days_round_trip() {
        let e = date(0);
        assert_eq!(e.iso(), "2026-09-17");
        assert_eq!(e.weekday(), 4);
        assert_eq!(e.at(9), 0);
        assert_eq!(date(15 * HOUR - 1).iso(), "2026-09-17");
        assert_eq!(date(15 * HOUR).iso(), "2026-09-18");
        for i in [-400, -1, 0, 1, 14, 105, 366, 4000] {
            assert_eq!(Date::from_index(i).index(), i);
        }
        assert_eq!(Date::new(2027, 2, 29), None);
        assert_eq!(Date::new(2028, 2, 29).unwrap().long(), "February 29, 2028");
        assert_eq!(stamp(0), "September 17, 2026 at 9:00 AM");
        assert_eq!(
            stamp(5 * HOUR + 7 * MINUTE),
            "September 17, 2026 at 2:07 PM"
        );
    }
    #[test]
    fn business_days_skip_weekends() {
        // Thursday + 1 = Friday; + 2 = Monday.
        assert_eq!(date(add_business_days(0, 1, 17)).iso(), "2026-09-18");
        assert_eq!(date(add_business_days(0, 2, 17)).iso(), "2026-09-21");
        assert_eq!(date(add_business_days(0, 10, 17)).iso(), "2026-10-01");
        assert_eq!(add_business_days(0, 0, 9), 0);
    }
    #[test]
    fn dates_parse_the_ways_people_type_them() {
        let d = Date::new(2026, 10, 20).unwrap();
        for t in ["2026-10-20", "10/20/2026", "10/20/26", " 10/20/2026 "] {
            assert_eq!(parse_date(t), Some(d), "{t}");
        }
        for t in ["2026-13-01", "20/10/2026", "yesterday", "", "1/2/3/4"] {
            assert_eq!(parse_date(t), None, "{t}");
        }
        assert_eq!(
            Date::new(2026, 1, 31).unwrap().add_months(1).iso(),
            "2026-02-28"
        );
        assert_eq!(d.add_months(3).iso(), "2027-01-20");
        assert_eq!(d.month_end().iso(), "2026-10-31");
    }
}
