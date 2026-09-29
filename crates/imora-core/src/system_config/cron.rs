//! `validateCronExpression` from the npm `cron` package gallery validates with, so bad
//! expressions fail with the same messages.

use regex::Regex;

const UNITS: [(&str, u32, u32, &str); 6] = [
    ("second", 0, 59, "0"),
    ("minute", 0, 59, "*"),
    ("hour", 0, 23, "*"),
    ("dayOfMonth", 1, 31, "*"),
    ("month", 1, 12, "*"),
    ("dayOfWeek", 0, 7, "*"),
];

const PRESETS: [(&str, &str); 9] = [
    ("@yearly", "0 0 0 1 1 *"),
    ("@monthly", "0 0 0 1 * *"),
    ("@weekly", "0 0 0 * * 0"),
    ("@daily", "0 0 0 * * *"),
    ("@hourly", "0 0 * * * *"),
    ("@minutely", "0 * * * * *"),
    ("@secondly", "* * * * * *"),
    ("@weekdays", "0 0 0 * * 1-5"),
    ("@weekends", "0 0 0 * * 0,6"),
];

const ALIASES: [(&str, u32); 19] = [
    ("jan", 1),
    ("feb", 2),
    ("mar", 3),
    ("apr", 4),
    ("may", 5),
    ("jun", 6),
    ("jul", 7),
    ("aug", 8),
    ("sep", 9),
    ("oct", 10),
    ("nov", 11),
    ("dec", 12),
    ("sun", 0),
    ("mon", 1),
    ("tue", 2),
    ("wed", 3),
    ("thu", 4),
    ("fri", 5),
    ("sat", 6),
];

/// `CronTime._parse`, the error message of the first thing that does not parse.
pub fn validate(source: &str) -> Result<(), String> {
    parse(source).map(|_| ())
}

/// the values each field allows, indexed by value. day of week 7 folds into 0 like the package.
pub struct Schedule {
    fields: [Vec<bool>; 6],
}

impl Schedule {
    fn has(&self, field: usize, value: i64) -> bool {
        usize::try_from(value).ok().and_then(|index| self.fields[field].get(index).copied()).unwrap_or(false)
    }

    fn restricted(&self, field: usize) -> bool {
        let (low, high) = (UNITS[field].1 as usize, UNITS[field].2 as usize);
        let high = if field == 5 { 6 } else { high };
        self.fields[field][low..=high].iter().any(|allowed| !allowed)
    }

    /// whether the schedule ticks during the minute of `time`, at any of its seconds. the day rule
    /// is `_getNextDateFrom`'s: when both day fields are restricted, either one matching is enough.
    pub fn fires_in_minute(&self, time: &jiff::Zoned) -> bool {
        let (day, weekday) = (i64::from(time.day()), i64::from(time.weekday().to_sunday_zero_offset()));
        let skip_day = (!self.has(3, day) && self.restricted(3) && !(self.has(5, weekday) && self.restricted(5)))
            || (!self.has(5, weekday) && self.restricted(5) && !(self.has(3, day) && self.restricted(3)));
        self.fields[0].iter().any(|allowed| *allowed)
            && self.has(1, i64::from(time.minute()))
            && self.has(2, i64::from(time.hour()))
            && self.has(4, i64::from(time.month()))
            && !skip_day
    }
}

/// `CronTime._parse`: presets, aliases, then each field, missing seconds default to 0.
pub fn parse(source: &str) -> Result<Schedule, String> {
    let mut source = source.to_lowercase();
    if let Some((_, expanded)) = PRESETS.iter().find(|(name, _)| *name == source) {
        source = (*expanded).to_string();
    }

    static ALIAS: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| Regex::new("[a-z]{1,3}").unwrap());
    let alias = &*ALIAS;
    let mut replaced = String::new();
    let mut last = 0;
    for found in alias.find_iter(&source) {
        let value = ALIASES
            .iter()
            .find(|(name, _)| *name == found.as_str())
            .ok_or_else(|| format!("Unknown alias: {}", found.as_str()))?
            .1;
        replaced.push_str(&source[last..found.start()]);
        replaced.push_str(&value.to_string());
        last = found.end();
    }
    replaced.push_str(&source[last..]);

    // javascript's `\s` and `trim` both follow the unicode white space set.
    let fields: Vec<&str> = replaced.split_whitespace().collect();
    let fields = if fields.is_empty() { vec![""] } else { fields };
    if fields.len() < UNITS.len() - 1 {
        return Err("Too few fields".into());
    }
    if fields.len() > UNITS.len() {
        return Err("Too many fields".into());
    }

    let offset = UNITS.len() - fields.len();
    let mut parsed: [Vec<bool>; 6] = Default::default();
    for (index, (unit, low, high, default)) in UNITS.iter().enumerate() {
        let value = index.checked_sub(offset).and_then(|i| fields.get(i)).copied().unwrap_or(default);
        parsed[index] = parse_field(value, unit, *low, *high)?;
    }
    Ok(Schedule { fields: parsed })
}

fn parse_field(value: &str, unit: &str, low: u32, high: u32) -> Result<Vec<bool>, String> {
    for field in value.split(',') {
        if field.find('*').is_some_and(|index| index != 0) {
            return Err(format!("Field ({field}) has an invalid wildcard expression"));
        }
    }
    let value = value.replace('*', &format!("{low}-{high}"));
    static RANGE: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"^(\d+)(?:-(\d+))?(?:/(\d+))?$").unwrap());
    let range = &*RANGE;
    let mut allowed = vec![false; high as usize + 1];
    for part in value.split(',') {
        let Some(captures) = range.captures(part) else {
            return Err(format!("Field ({unit}) cannot be parsed"));
        };
        let number = |text: &str| text.parse::<f64>().unwrap_or(f64::INFINITY);
        let lower = number(&captures[1]);
        let upper = captures.get(2).map(|m| number(m.as_str()));
        let step_defined = captures.get(3).is_some();
        let step = captures.get(3).map_or(1.0, |m| number(m.as_str()));
        if step == 0.0 {
            return Err(format!("Field ({unit}) has a step of zero"));
        }
        if upper.is_some_and(|upper| lower > upper) {
            return Err(format!("Field ({unit}) has an invalid range"));
        }
        let (low, high) = (f64::from(low), f64::from(high));
        let out_of_range = lower < low || upper.is_some_and(|u| u > high) || (upper.is_none() && lower > high);
        if out_of_range {
            return Err(format!("Field value ({value}) is out of range"));
        }
        let lower = lower.trunc().abs().max(low).min(high);
        let upper = match upper {
            Some(upper) => upper.trunc().abs().min(high),
            None if step_defined => high,
            None => lower,
        };
        let mut pointer = lower;
        loop {
            allowed[pointer as usize] = true;
            pointer += step;
            if pointer > upper {
                break;
            }
        }
        if unit == "dayOfWeek" {
            if !allowed[0] && allowed[7] {
                allowed[0] = true;
            }
            allowed[7] = false;
        }
    }
    Ok(allowed)
}

#[cfg(test)]
mod tests {
    use super::{parse, validate};

    #[test]
    fn matches_the_cron_package_messages() {
        assert_eq!(validate("0 02 * * *"), Ok(()));
        assert_eq!(validate("@daily"), Ok(()));
        assert_eq!(validate("0 2 * * MON"), Ok(()));
        assert_eq!(validate("1,2-3 * * * *"), Ok(()));
        assert_eq!(validate("bad").unwrap_err(), "Unknown alias: bad");
        assert_eq!(validate("a*/2 * * * *").unwrap_err(), "Unknown alias: a");
        assert_eq!(validate("* * *").unwrap_err(), "Too few fields");
        assert_eq!(validate("").unwrap_err(), "Too few fields");
        assert_eq!(validate("0 0 * * * * *").unwrap_err(), "Too many fields");
        assert_eq!(validate("0 0 0 1 13 *").unwrap_err(), "Field value (13) is out of range");
        assert_eq!(validate("5-1 * * * *").unwrap_err(), "Field (minute) has an invalid range");
        assert_eq!(validate("*/0 * * * *").unwrap_err(), "Field (minute) has a step of zero");
        assert_eq!(validate("1* * * * *").unwrap_err(), "Field (1*) has an invalid wildcard expression");
        assert_eq!(validate("1-2-3 * * * *").unwrap_err(), "Field (minute) cannot be parsed");
    }

    fn at(text: &str) -> jiff::Zoned {
        format!("{text}[UTC]").parse().unwrap()
    }

    #[test]
    fn fires_like_the_cron_package() {
        let daily = parse("0 03 * * *").unwrap();
        assert!(daily.fires_in_minute(&at("2026-09-28T03:00:00")));
        assert!(!daily.fires_in_minute(&at("2026-09-28T03:01:00")));
        // the 1st or a monday, either day field is enough when both are set.
        let either = parse("0 0 1 * 1").unwrap();
        assert!(either.fires_in_minute(&at("2026-09-28T00:00:00")));
        assert!(either.fires_in_minute(&at("2026-10-01T00:00:00")));
        assert!(!either.fires_in_minute(&at("2026-09-29T00:00:00")));
        // 7 is sunday, a step without an end runs to the maximum.
        assert!(parse("0 12 * * 7").unwrap().fires_in_minute(&at("2026-09-27T12:00:00")));
        let steps = parse("5/20 * * * *").unwrap();
        assert!(
            steps.fires_in_minute(&at("2026-09-27T12:45:00")) && !steps.fires_in_minute(&at("2026-09-27T12:00:00"))
        );
        assert!(parse("@hourly").unwrap().fires_in_minute(&at("2026-09-27T12:00:00")));
    }
}
