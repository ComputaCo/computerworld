//! The banking calendar on the world clock, by integer arithmetic only.
//!
//! The world clock counts microseconds from Thursday 2026-09-17 09:00, the epoch every
//! service and the native Calendar read. A *day* here is a whole number of days from the
//! epoch's date (negative before it), so a seed can date a transaction in August and the
//! same arithmetic places it. Business days are weekdays that are not Federal Reserve
//! holidays: the days the ACH operator settles and Fedwire runs.
const EPOCH: (i64, u32, u32) = (2026, 9, 17);
const EPOCH_MINUTE: i64 = 9 * 60;
const US_PER_MINUTE: i64 = 60_000_000;
pub const US_PER_DAY: u64 = 86_400_000_000;
pub const US_PER_HOUR: u64 = 3_600_000_000;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
/// Federal Reserve holidays the simulated years fall in: no settlement, no wires.
const HOLIDAYS: &[(i64, u32, u32)] = &[
    (2026, 9, 7),
    (2026, 10, 12),
    (2026, 11, 11),
    (2026, 11, 26),
    (2026, 12, 25),
    (2027, 1, 1),
    (2027, 1, 18),
    (2027, 2, 15),
    (2027, 5, 31),
    (2027, 6, 18),
    (2027, 7, 5),
    (2027, 9, 6),
];

/// Days since 1970-01-01 of a proleptic Gregorian date (H. Hinnant's algorithm).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let (m, d) = (i64::from(m), i64::from(d));
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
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
    days_from_civil(EPOCH.0, EPOCH.1, EPOCH.2)
}

/// The day a tick falls on.
pub fn day_of(us: u64) -> i64 {
    (us as i64 / US_PER_MINUTE + EPOCH_MINUTE).div_euclid(1440)
}
/// Minutes since midnight on the tick's day.
pub fn minute_of_day(us: u64) -> u32 {
    (us as i64 / US_PER_MINUTE + EPOCH_MINUTE).rem_euclid(1440) as u32
}
/// The tick at `minute` past midnight on `day`; before the world began is tick 0.
pub fn tick_at(day: i64, minute: u32) -> u64 {
    let minutes = day * 1440 + i64::from(minute) - EPOCH_MINUTE;
    (minutes.max(0) * US_PER_MINUTE) as u64
}
pub fn ymd(day: i64) -> (i64, u32, u32) {
    civil_from_days(day + epoch_days())
}
pub fn day_from_ymd(y: i64, m: u32, d: u32) -> i64 {
    days_from_civil(y, m, d) - epoch_days()
}
/// 0 is Sunday; the epoch is a Thursday.
pub fn weekday(day: i64) -> u32 {
    (day + 4).rem_euclid(7) as u32
}
/// `2026-09-17`.
pub fn date(day: i64) -> String {
    let (y, m, d) = ymd(day);
    format!("{y:04}-{m:02}-{d:02}")
}
pub fn date_of(us: u64) -> String {
    date(day_of(us))
}
/// `2026-09`.
pub fn month(day: i64) -> String {
    let (y, m, _) = ymd(day);
    format!("{y:04}-{m:02}")
}
/// `Sep 17, 2026`.
pub fn pretty(day: i64) -> String {
    let (y, m, d) = ymd(day);
    format!("{} {d}, {y}", MONTHS[m as usize - 1])
}
/// `Sep 17, 2026 14:05`.
pub fn stamp(us: u64) -> String {
    let m = minute_of_day(us);
    format!("{} {:02}:{:02}", pretty(day_of(us)), m / 60, m % 60)
}
/// `2026-09-17` -> its day; anything else is `None`.
pub fn parse_date(text: &str) -> Option<i64> {
    let mut parts = text.trim().splitn(3, '-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) {
        return None;
    }
    Some(day_from_ymd(y, m, d))
}
pub fn days_in_month(y: i64, m: u32) -> u32 {
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    match m {
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 31,
    }
}
/// The first and last day of the month `2026-09`.
pub fn month_bounds(period: &str) -> Option<(i64, i64)> {
    let (y, m) = period.split_once('-')?;
    let (y, m): (i64, u32) = (y.parse().ok()?, m.parse().ok()?);
    if !(1..=12).contains(&m) {
        return None;
    }
    Some((
        day_from_ymd(y, m, 1),
        day_from_ymd(y, m, days_in_month(y, m)),
    ))
}
pub fn is_holiday(day: i64) -> bool {
    let (y, m, d) = ymd(day);
    HOLIDAYS.contains(&(y, m, d))
}
pub fn is_business_day(day: i64) -> bool {
    (1..=5).contains(&weekday(day)) && !is_holiday(day)
}
/// The first business day strictly after `day`.
pub fn next_business_day(day: i64) -> i64 {
    let mut d = day + 1;
    while !is_business_day(d) {
        d += 1;
    }
    d
}
/// `day` itself when it is a business day, else the next one.
pub fn business_day_on_or_after(day: i64) -> i64 {
    if is_business_day(day) {
        day
    } else {
        next_business_day(day)
    }
}
pub fn add_business_days(day: i64, n: u32) -> i64 {
    let mut d = day;
    for _ in 0..n {
        d = next_business_day(d);
    }
    d
}
/// The first tick strictly after `now` that is one of `minutes` past midnight, on a
/// business day when `business` says so: the next ACH cut-off, the next settlement window.
pub fn next_at(now: u64, minutes: &[u32], business: bool) -> u64 {
    let mut day = day_of(now);
    loop {
        if !business || is_business_day(day) {
            let mut best: Option<u64> = None;
            for m in minutes {
                let t = tick_at(day, *m);
                if t > now && best.is_none_or(|b| t < b) {
                    best = Some(t);
                }
            }
            if let Some(t) = best {
                return t;
            }
        }
        day += 1;
    }
}
/// `14:30` -> 870.
pub fn parse_clock(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_epoch_is_a_thursday_morning() {
        assert_eq!(day_of(0), 0);
        assert_eq!(minute_of_day(0), 540);
        assert_eq!(date(0), "2026-09-17");
        assert_eq!(weekday(0), 4);
        assert_eq!(date(-17), "2026-08-31");
        assert_eq!(date(15), "2026-10-02");
        assert_eq!(parse_date("2026-08-31"), Some(-17));
        assert_eq!(parse_date("2026-02-30"), None);
        assert_eq!(tick_at(0, 540), 0);
        assert_eq!(tick_at(1, 540), US_PER_DAY);
        assert_eq!(tick_at(-3, 0), 0);
        assert_eq!(month_bounds("2026-09"), Some((-16, 13)));
        assert_eq!(pretty(0), "Sep 17, 2026");
        assert_eq!(stamp(US_PER_HOUR * 5), "Sep 17, 2026 14:00");
    }
    #[test]
    fn business_days_skip_weekends_and_holidays() {
        // Friday the 18th, then Monday the 21st.
        assert_eq!(next_business_day(0), 1);
        assert_eq!(next_business_day(1), 4);
        assert!(!is_business_day(2));
        // Columbus Day, Monday 12 October.
        let columbus = parse_date("2026-10-12").unwrap();
        assert!(!is_business_day(columbus));
        assert_eq!(next_business_day(columbus - 3), columbus + 1);
        assert_eq!(add_business_days(0, 2), 4);
        // At 09:00 Thursday the next 16:00 cut-off is today's; at 16:00 it is Friday's.
        assert_eq!(next_at(0, &[960], true), tick_at(0, 960));
        assert_eq!(next_at(tick_at(0, 960), &[960], true), tick_at(1, 960));
        assert_eq!(next_at(tick_at(1, 970), &[600, 960], true), tick_at(4, 600));
        assert_eq!(parse_clock("14:30"), Some(870));
    }
}
