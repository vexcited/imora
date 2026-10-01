//! the luxon dates memory generation works with. every target is a utc day, like gallery's
//! `DateTime.utc().startOf('day')`, and every instant a javascript `Date` with milliseconds.

use jiff::{
    Timestamp, ToSpan,
    civil::{Date, DateTime},
    tz::TimeZone,
};
use serde_json::Value;

/// `startOf('day')`.
pub fn start(day: Date) -> Timestamp {
    day.to_zoned(TimeZone::UTC).map_or(Timestamp::MIN, |zoned| zoned.timestamp())
}

/// `endOf('day')`, the last millisecond of the day.
pub fn end(day: Date) -> Timestamp {
    start(plus_days(day, 1)) - 1.millisecond()
}

pub fn plus_days(day: Date, days: i64) -> Date {
    day.checked_add(days.days()).unwrap_or(day)
}

/// `minus({ months })`, clamped to the end of a shorter month like luxon.
pub fn minus_months(day: Date, months: i64) -> Date {
    day.checked_sub(months.months()).unwrap_or(day)
}

/// `set({ year })`: a leap day in a common year becomes february 28th.
pub fn set_year(day: Date, year: i16) -> Date {
    let last = Date::new(year, day.month(), 1).map_or(28, |first| first.days_in_month());
    Date::new(year, day.month(), day.day().min(last)).unwrap_or(day)
}

/// the utc day of an instant.
pub fn utc_day(at: Timestamp) -> Date {
    at.to_zoned(TimeZone::UTC).date()
}

/// today in utc, `DateTime.utc().startOf('day')`.
pub fn today() -> Date {
    utc_day(Timestamp::now())
}

/// `toISO()` of a utc day.
pub fn iso(day: Date) -> String {
    imora_js::iso(start(day))
}

/// `toISO()` of a day read back with `DateTime.fromISO` and no zone: luxon's system zone never
/// prints `Z`, so a utc process writes `+00:00`.
pub fn iso_local(day: Date) -> String {
    start(day).to_zoned(TimeZone::system()).strftime("%Y-%m-%dT%H:%M:%S%.3f%:z").to_string()
}

/// `toFormat('yyyy-MM-dd')`.
pub fn ymd(day: Date) -> String {
    format!("{:04}-{:02}-{:02}", day.year(), day.month(), day.day())
}

/// `DateTime.fromISO` of the dates gallery stores, read in utc. `None` when luxon finds it invalid.
pub fn parse_iso(text: &str) -> Option<Timestamp> {
    if let Ok(at) = text.parse::<Timestamp>() {
        return Some(at);
    }
    let civil = text.parse::<DateTime>().ok().or_else(|| text.parse::<Date>().ok().map(|d| d.at(0, 0, 0, 0)))?;
    civil.to_zoned(TimeZone::UTC).ok().map(|zoned| zoned.timestamp())
}

/// a timestamp column as postgres prints it in json, cut to the millisecond like a javascript
/// `Date`. a `timestamp` without zone is a wall time, read in utc like gallery's process zone.
pub fn instant(value: &Value) -> Option<Timestamp> {
    let at = parse_iso(value.as_str()?)?;
    Timestamp::from_millisecond(at.as_microsecond().div_euclid(1000)).ok()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn days_span_their_utc_milliseconds() {
        assert_eq!(imora_js::iso(start(date(2024, 2, 29))), "2024-02-29T00:00:00.000Z");
        assert_eq!(imora_js::iso(end(date(2024, 2, 29))), "2024-02-29T23:59:59.999Z");
        assert_eq!(imora_js::iso(end(date(2025, 12, 31))), "2025-12-31T23:59:59.999Z");
        assert_eq!(iso(date(2026, 1, 1)), "2026-01-01T00:00:00.000Z");
        assert_eq!(ymd(date(987, 3, 4)), "0987-03-04");
        let local = iso_local(date(2026, 10, 1));
        assert!(!local.ends_with('Z'));
        assert_eq!(parse_iso(&local), Some(start(date(2026, 10, 1))));
    }

    #[test]
    fn arithmetic_crosses_year_and_leap_boundaries() {
        assert_eq!(plus_days(date(2025, 12, 30), 3), date(2026, 1, 2));
        assert_eq!(plus_days(date(2024, 2, 27), 3), date(2024, 3, 1));
        assert_eq!(plus_days(date(2025, 2, 27), 3), date(2025, 3, 2));
        assert_eq!(plus_days(date(2026, 1, 2), -3), date(2025, 12, 30));
        assert_eq!(minus_months(date(2026, 8, 31), 6), date(2026, 2, 28));
        assert_eq!(minus_months(date(2026, 3, 13), 6), date(2025, 9, 13));
    }

    #[test]
    fn setting_the_year_clamps_a_leap_day() {
        assert_eq!(set_year(date(2024, 2, 29), 2023), date(2023, 2, 28));
        assert_eq!(set_year(date(2024, 2, 29), 2020), date(2020, 2, 29));
        assert_eq!(set_year(date(2026, 10, 1), 2019), date(2019, 10, 1));
    }

    #[test]
    fn reads_postgres_and_luxon_dates() {
        let at = instant(&Value::from("2024-03-01T10:00:00.123456+00:00")).unwrap();
        assert_eq!(imora_js::iso(at), "2024-03-01T10:00:00.123Z");
        let before_epoch = instant(&Value::from("1969-12-31T23:59:59.9995+00:00")).unwrap();
        assert_eq!(imora_js::iso(before_epoch), "1969-12-31T23:59:59.999Z");
        assert_eq!(imora_js::iso(instant(&Value::from("2024-03-01T00:00:00")).unwrap()), "2024-03-01T00:00:00.000Z");
        assert_eq!(parse_iso("2026-09-30T00:00:00.000Z").map(utc_day), Some(date(2026, 9, 30)));
        assert_eq!(parse_iso("nope"), None);
    }
}
