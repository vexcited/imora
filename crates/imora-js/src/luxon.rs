//! the slice of luxon 3.7 that exiftool-vendored and gallery's metadata service go through:
//! zones, resolving a wall clock time to an instant, `setZone` and `fromFormat` for the formats
//! they use. offsets are minutes as javascript numbers, historical zones have fractional ones.

use std::sync::LazyLock;

use jiff::tz::TimeZone;
use regex::Regex;

#[derive(Clone, Debug)]
pub enum Zone {
    /// `FixedOffsetZone`, minutes east of utc.
    Fixed(f64),
    /// `IANAZone` and `SystemZone`, keeping the name luxon was given.
    Iana(String, TimeZone),
}

impl Zone {
    pub const UTC: Zone = Zone::Fixed(0.0);
    /// exiftool-vendored's `UnsetZone`, a fixed zone one minute west of utc.
    pub const UNSET: Zone = Zone::Fixed(-1.0);

    pub fn name(&self) -> String {
        match self {
            Zone::Fixed(offset) if *offset == 0.0 => "UTC".into(),
            Zone::Fixed(offset) => format!("UTC{}", format_offset_narrow(*offset)),
            Zone::Iana(name, _) => name.clone(),
        }
    }

    pub fn is_universal(&self) -> bool {
        matches!(self, Zone::Fixed(_))
    }

    pub fn is_unset(&self) -> bool {
        matches!(self, Zone::Fixed(offset) if *offset == -1.0)
    }

    /// `zone.offset(ts)`, minutes at the instant `ts` in milliseconds.
    pub fn offset(&self, ts: i64) -> f64 {
        match self {
            Zone::Fixed(offset) => *offset,
            Zone::Iana(_, tz) => {
                let clamped = ts.clamp(-8_334_601_228_800_000, 8_210_266_876_799_999);
                let at = jiff::Timestamp::from_millisecond(clamped).expect("clamped");
                f64::from(tz.to_offset(at).seconds()) / 60.0
            }
        }
    }

    /// `zone.equals(other)`.
    pub fn equals(&self, other: &Zone) -> bool {
        match (self, other) {
            (Zone::Fixed(a), Zone::Fixed(b)) => a == b,
            (Zone::Iana(a, _), Zone::Iana(b, _)) => a == b,
            _ => false,
        }
    }
}

/// `formatOffset(offset, "narrow")`: `+2`, `-3:30`.
fn format_offset_narrow(offset: f64) -> String {
    let hours = (offset / 60.0).abs().trunc();
    let minutes = (offset % 60.0).abs().trunc();
    let sign = if offset >= 0.0 { "+" } else { "-" };
    if minutes > 0.0 { format!("{sign}{hours}:{minutes}") } else { format!("{sign}{hours}") }
}

/// `SystemZone.instance`, the process time zone, which is also luxon's default zone.
pub fn system_zone() -> Zone {
    let tz = TimeZone::system();
    let name = tz.iana_name().unwrap_or("UTC").to_string();
    Zone::Iana(name, tz)
}

/// `IANAZone.create(name)`, when the name is a zone the tz database knows.
fn iana(name: &str) -> Option<Zone> {
    jiff::tz::db().get(name).ok().map(|tz| Zone::Iana(name.to_string(), tz))
}

static SPECIFIER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^utc(?:([+-][0-9]{1,2})(?::([0-9]{2}))?)?$").unwrap());

/// luxon's `normalizeZone` for a string, `None` for an invalid zone.
pub fn normalize(input: &str) -> Option<Zone> {
    let lowered = input.to_lowercase();
    match lowered.as_str() {
        "default" | "local" | "system" => return Some(system_zone()),
        "utc" | "gmt" => return Some(Zone::UTC),
        _ => {}
    }
    if let Some(caps) = SPECIFIER.captures(&lowered) {
        // `signedOffset(r[1], r[2])`, a `-0` hour keeps the minutes negative.
        let hour_text = caps.get(1).map_or("", |m| m.as_str());
        let hours: f64 = hour_text.parse::<i32>().map(f64::from).unwrap_or(0.0);
        let minutes: f64 = caps.get(2).and_then(|m| m.as_str().parse::<i32>().ok()).map(f64::from).unwrap_or(0.0);
        let negative = hours < 0.0 || hour_text.starts_with('-');
        return Some(Zone::Fixed(hours * 60.0 + if negative { -minutes } else { minutes }));
    }
    iana(input)
}

/// the fields of a `DateTime`, `toObject()`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Civil {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
    pub millisecond: i64,
}

/// a valid luxon `DateTime`, an invalid one is `None` wherever it can occur.
#[derive(Clone, Debug)]
pub struct DateTime {
    pub ts: i64,
    pub zone: Zone,
    pub offset: f64,
    pub c: Civil,
}

const DAY_MS: i64 = 86_400_000;

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

fn is_leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

pub fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `objToLocalTS`, the fields read as utc.
fn local_ts(c: &Civil) -> i64 {
    days_from_civil(c.year, c.month, c.day) * DAY_MS
        + c.hour * 3_600_000
        + c.minute * 60_000
        + c.second * 1000
        + c.millisecond
}

/// `tsToObj(ts, offset)`.
fn ts_to_obj(ts: i64, offset: f64) -> Civil {
    let local = (ts as f64 + offset * 60_000.0).trunc() as i64;
    let days = local.div_euclid(DAY_MS);
    let ms = local.rem_euclid(DAY_MS);
    let (year, month, day) = civil_from_days(days);
    Civil {
        year,
        month,
        day,
        hour: ms / 3_600_000,
        minute: ms / 60_000 % 60,
        second: ms / 1000 % 60,
        millisecond: ms % 1000,
    }
}

/// `fixOffset(localTS, o, tz)`.
fn fix_offset(local: i64, o: f64, zone: &Zone) -> (i64, f64) {
    let mut guess = local - (o * 60_000.0) as i64;
    let o2 = zone.offset(guess);
    if o == o2 {
        return (guess, o);
    }
    guess -= ((o2 - o) * 60_000.0) as i64;
    let o3 = zone.offset(guess);
    if o2 == o3 {
        return (guess, o2);
    }
    (local - (o2.min(o3) * 60_000.0) as i64, o2.max(o3))
}

fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

impl DateTime {
    fn at(ts: i64, zone: Zone) -> Self {
        let offset = zone.offset(ts);
        Self { ts, c: ts_to_obj(ts, offset), zone, offset }
    }

    /// `DateTime.fromMillis(ts, { zone })`.
    pub fn from_millis(ts: i64, zone: Zone) -> Self {
        Self::at(ts, zone)
    }

    /// `DateTime.fromObject(obj, { zone })` for a complete gregorian object, `None` when invalid.
    pub fn from_object(c: Civil, zone: Zone) -> Option<Self> {
        let valid_date = (1..=12).contains(&c.month) && c.day >= 1 && c.day <= days_in_month(c.year, c.month);
        let valid_hour =
            (0..=23).contains(&c.hour) || (c.hour == 24 && c.minute == 0 && c.second == 0 && c.millisecond == 0);
        let valid_time = valid_hour
            && (0..=59).contains(&c.minute)
            && (0..=59).contains(&c.second)
            && (0..=999).contains(&c.millisecond);
        if !valid_date || !valid_time {
            return None;
        }
        let provisional = zone.offset(now());
        let (ts, offset) = fix_offset(local_ts(&c), provisional, &zone);
        let c = ts_to_obj(ts, offset);
        Some(Self { ts, zone, offset, c })
    }

    /// `setZone(zone, { keepLocalTime })`.
    pub fn set_zone(&self, zone: Zone, keep_local_time: bool) -> Self {
        if zone.equals(&self.zone) {
            return self.clone();
        }
        let ts = if keep_local_time { fix_offset(local_ts(&self.c), zone.offset(self.ts), &zone).0 } else { self.ts };
        Self::at(ts, zone)
    }

    /// `setZone(name, ...)` through luxon's zone normalization, `None` for an invalid zone.
    pub fn set_zone_named(&self, name: &str, keep_local_time: bool) -> Option<Self> {
        normalize(name).map(|zone| self.set_zone(zone, keep_local_time))
    }

    /// `toUnixInteger()`.
    pub fn to_unix_integer(&self) -> i64 {
        self.ts.div_euclid(1000)
    }

    /// `weekday`, 1 for monday.
    pub fn weekday(&self) -> i64 {
        (days_from_civil(self.c.year, self.c.month, self.c.day) + 3).rem_euclid(7) + 1
    }
}

impl DateTime {
    /// the iso week number of the local date, luxon's `weekNumber`.
    pub fn week_number(&self) -> i64 {
        let ordinal = days_from_civil(self.c.year, self.c.month, self.c.day) - days_from_civil(self.c.year, 1, 1) + 1;
        let weekday = self.weekday();
        let week = (ordinal - weekday + 10).div_euclid(7);
        let weeks_in = |year: i64| {
            let p = |y: i64| (y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400)).rem_euclid(7);
            if p(year) == 4 || p(year - 1) == 3 { 53 } else { 52 }
        };
        if week < 1 {
            weeks_in(self.c.year - 1)
        } else if week > weeks_in(self.c.year) {
            1
        } else {
            week
        }
    }

    /// `toFormat(token)` in en-US for one token of the storage template set.
    pub fn format_token(&self, token: &str) -> String {
        let c = &self.c;
        let hour12 = if c.hour % 12 == 0 { 12 } else { c.hour % 12 };
        match token {
            "s" => c.second.to_string(),
            "ss" => format!("{:02}", c.second),
            "SSS" => format!("{:03}", c.millisecond),
            "m" => c.minute.to_string(),
            "mm" => format!("{:02}", c.minute),
            "d" => c.day.to_string(),
            "dd" => format!("{:02}", c.day),
            "W" => self.week_number().to_string(),
            "WW" => format!("{:02}", self.week_number()),
            "h" => hour12.to_string(),
            "hh" => format!("{hour12:02}"),
            "H" => c.hour.to_string(),
            "HH" => format!("{:02}", c.hour),
            "y" => c.year.to_string(),
            "yy" => {
                let year = c.year.to_string();
                format!("{:0>2}", &year[year.len().saturating_sub(2)..])
            }
            "M" => c.month.to_string(),
            "MM" => format!("{:02}", c.month),
            "MMM" => MONTHS_SHORT[(c.month - 1) as usize].to_string(),
            "MMMM" => MONTHS_LONG[(c.month - 1) as usize].to_string(),
            other => other.to_string(),
        }
    }
}

// `fromFormat`.

const MONTHS_SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_LONG: [&str; 12] = [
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
const WEEKDAYS_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

#[derive(Clone, Copy)]
enum Unit {
    Year,
    Month,
    MonthShort,
    MonthLong,
    Day,
    Hour,
    Hour12,
    Minute,
    Second,
    Fraction,
    WeekdayShort,
    Meridiem,
}

/// a compiled luxon format: the anchored, case insensitive regex luxon builds and the unit of
/// each group.
struct Format {
    regex: Regex,
    /// the unit of each capture group, `None` for literals.
    groups: Vec<Option<Unit>>,
}

fn names(list: &[&str]) -> String {
    list.join("|")
}

fn compile(fmt: &str) -> Format {
    let mut source = String::from("(?i)^");
    let mut groups = Vec::new();
    let chars: Vec<char> = fmt.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            // a quoted literal.
            let end = chars[i + 1..].iter().position(|&ch| ch == '\'').map_or(chars.len(), |p| i + 1 + p);
            source.push('(');
            source.push_str(&regex::escape(&chars[i + 1..end].iter().collect::<String>()));
            source.push(')');
            groups.push(None);
            i = end + 1;
            continue;
        }
        if c.is_ascii_alphabetic() {
            let run = chars[i..].iter().take_while(|&&ch| ch == c).count();
            let token: String = chars[i..i + run].iter().collect();
            let (pattern, unit) = match token.as_str() {
                "y" => ("[0-9]{1,6}".to_string(), Unit::Year),
                "M" => ("[0-9][0-9]?".to_string(), Unit::Month),
                "MM" => ("[0-9][0-9]".to_string(), Unit::Month),
                "MMM" => (names(&MONTHS_SHORT), Unit::MonthShort),
                "MMMM" => (names(&MONTHS_LONG), Unit::MonthLong),
                "d" => ("[0-9][0-9]?".to_string(), Unit::Day),
                "dd" => ("[0-9][0-9]".to_string(), Unit::Day),
                "HH" => ("[0-9][0-9]".to_string(), Unit::Hour),
                "h" => ("[0-9][0-9]?".to_string(), Unit::Hour12),
                "mm" => ("[0-9][0-9]".to_string(), Unit::Minute),
                "ss" => ("[0-9][0-9]".to_string(), Unit::Second),
                "u" => ("[0-9]{1,9}".to_string(), Unit::Fraction),
                "ccc" => (names(&WEEKDAYS_SHORT), Unit::WeekdayShort),
                "a" => ("AM|PM".to_string(), Unit::Meridiem),
                other => panic!("unsupported luxon token {other}"),
            };
            source.push('(');
            source.push_str(&pattern);
            source.push(')');
            groups.push(Some(unit));
            i += run;
            continue;
        }
        // luxon lets a space literal match a no-break space too.
        source.push('(');
        let literal = if c == ' ' { "[ \u{a0}]".to_string() } else { regex::escape(&c.to_string()) };
        source.push_str(&literal);
        source.push(')');
        groups.push(None);
        i += 1;
    }
    source.push('$');
    Format { regex: Regex::new(&source).expect("luxon format regex"), groups }
}

static FORMATS: LazyLock<std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<Format>>>> =
    LazyLock::new(Default::default);

fn format(fmt: &str) -> std::sync::Arc<Format> {
    let mut cache = FORMATS.lock().expect("format cache");
    cache.entry(fmt.to_string()).or_insert_with(|| std::sync::Arc::new(compile(fmt))).clone()
}

fn index_of(list: &[&str], value: &str) -> i64 {
    list.iter().position(|name| name.eq_ignore_ascii_case(value)).map_or(0, |i| i as i64 + 1)
}

/// `DateTime.fromFormat(text, fmt, { zone, setZone: true })` for formats without zone tokens,
/// `None` when invalid.
pub fn from_format(text: &str, fmt: &str, zone: Zone) -> Option<DateTime> {
    let format = format(fmt);
    let caps = format.regex.captures(text)?;
    let unit_values = format
        .groups
        .iter()
        .zip(caps.iter().skip(1))
        .filter_map(|(unit, value)| unit.map(|unit| (unit, value.map_or("", |m| m.as_str()))));

    let (mut year, mut month, mut day) = (None, None, None);
    let (mut hour, mut minute, mut second, mut millisecond) = (None, None, None, None);
    let mut meridiem = None;
    let mut weekday = None;
    for (unit, value) in unit_values {
        let int = || value.parse::<i64>().ok();
        match unit {
            Unit::Year => year = int(),
            Unit::Month => month = int(),
            Unit::MonthShort => month = Some(index_of(&MONTHS_SHORT, value)),
            Unit::MonthLong => month = Some(index_of(&MONTHS_LONG, value)),
            Unit::Day => day = int(),
            Unit::Hour | Unit::Hour12 => hour = int(),
            Unit::Minute => minute = int(),
            Unit::Second => second = int(),
            // `parseMillis`, `Math.floor(parseFloat("0." + fraction) * 1000)`.
            Unit::Fraction => {
                millisecond = format!("0.{value}").parse::<f64>().ok().map(|f| (f * 1000.0).floor() as i64);
            }
            Unit::WeekdayShort => weekday = Some(index_of(&WEEKDAYS_SHORT, value)),
            Unit::Meridiem => meridiem = Some(value.eq_ignore_ascii_case("PM")),
        }
    }
    if let (Some(pm), Some(h)) = (meridiem, hour) {
        if h < 12 && pm {
            hour = Some(h + 12);
        } else if h == 12 && !pm {
            hour = Some(0);
        }
    }

    // `fromObject`: units larger than the first one parsed come from now in the zone, smaller
    // ones default to their minimum.
    let today = ts_to_obj(now(), zone.offset(now()));
    let parsed = [year, month, day, hour, minute, second, millisecond];
    let current = [today.year, today.month, today.day, today.hour, today.minute, today.second, today.millisecond];
    let defaults = [0, 1, 1, 0, 0, 0, 0];
    let mut found = false;
    let mut fields = [0i64; 7];
    for i in 0..7 {
        fields[i] = match parsed[i] {
            Some(value) => {
                found = true;
                value
            }
            None if found => defaults[i],
            None => current[i],
        };
    }
    let [year, month, day, hour, minute, second, millisecond] = fields;
    let civil = Civil { year, month, day, hour, minute, second, millisecond };
    let dt = DateTime::from_object(civil, zone)?;
    if let Some(weekday) = weekday
        && weekday != dt.weekday()
    {
        return None;
    }
    Some(dt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_names_follow_luxon() {
        assert_eq!(Zone::UTC.name(), "UTC");
        assert_eq!(Zone::Fixed(120.0).name(), "UTC+2");
        assert_eq!(Zone::Fixed(330.0).name(), "UTC+5:30");
        assert_eq!(Zone::Fixed(-210.0).name(), "UTC-3:30");
        assert_eq!(normalize("UTC+2").unwrap().name(), "UTC+2");
        assert_eq!(normalize("utc-5:30").map(|z| z.offset(0)), Some(-330.0));
        assert_eq!(normalize("Europe/Paris").unwrap().name(), "Europe/Paris");
        assert!(normalize("Nowhere/Zone").is_none());
    }

    #[test]
    fn parses_formats_in_a_zone() {
        let dt = from_format("2021:11:03 08:05:29.12", "y:MM:dd HH:mm:ss.u", Zone::Fixed(60.0)).unwrap();
        assert_eq!(dt.c, Civil { year: 2021, month: 11, day: 3, hour: 8, minute: 5, second: 29, millisecond: 120 });
        assert_eq!(dt.ts, 1_635_923_129_120);
        assert!(from_format("2021:02:30 08:05:29", "y:MM:dd HH:mm:ss", Zone::UTC).is_none());
        assert!(from_format("2021:1:03 08:05:29", "y:MM:dd HH:mm:ss", Zone::UTC).is_none());
        let paris = normalize("Europe/Paris").unwrap();
        assert_eq!(from_format("2021-07-01 12:00", "y-M-d HH:mm", paris).unwrap().offset, 120.0);
        let loose = from_format("Thu Oct 13 00:12:27 2016", "ccc MMM d HH:mm:ss y", Zone::UNSET).unwrap();
        assert_eq!((loose.c.month, loose.c.day), (10, 13));
        assert!(from_format("Fri Oct 13 00:12:27 2016", "ccc MMM d HH:mm:ss y", Zone::UNSET).is_none());
        let pm = from_format("17 Jun 2025 09:29:01 PM", "d MMM y h:mm:ss a", Zone::UNSET).unwrap();
        assert_eq!(pm.c.hour, 21);
    }

    #[test]
    fn formats_storage_template_tokens() {
        let dt = from_format("2021-01-03 21:07:09.5", "y-MM-dd HH:mm:ss.u", Zone::UTC).unwrap();
        let tokens: Vec<String> = [
            "y", "yy", "M", "MM", "MMM", "MMMM", "d", "dd", "W", "WW", "h", "hh", "H", "HH", "m", "mm", "s", "ss",
            "SSS",
        ]
        .iter()
        .map(|t| dt.format_token(t))
        .collect();
        assert_eq!(tokens.join(" "), "2021 21 1 01 Jan January 3 03 53 53 9 09 21 21 7 07 9 09 500");
        let week1 = from_format("2021-01-04 00:00", "y-MM-dd HH:mm", Zone::UTC).unwrap();
        assert_eq!(week1.week_number(), 1);
    }

    #[test]
    fn keeps_local_time_across_zones() {
        let dt = from_format("2021:11:03 08:05:29", "y:MM:dd HH:mm:ss", Zone::UNSET).unwrap();
        let utc = dt.set_zone(Zone::UTC, true);
        assert_eq!(utc.c.hour, 8);
        assert_eq!(utc.ts, 1_635_926_729_000);
        let moved = utc.set_zone(Zone::Fixed(120.0), false);
        assert_eq!((moved.c.hour, moved.ts), (10, utc.ts));
    }
}
