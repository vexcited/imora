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
    let mut source = source.to_lowercase();
    if let Some((_, expanded)) = PRESETS.iter().find(|(name, _)| *name == source) {
        source = (*expanded).to_string();
    }

    let alias = Regex::new("[a-z]{1,3}").unwrap();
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
    for (index, (unit, low, high, default)) in UNITS.iter().enumerate() {
        let value = index.checked_sub(offset).and_then(|i| fields.get(i)).copied().unwrap_or(default);
        parse_field(value, unit, *low, *high)?;
    }
    Ok(())
}

fn parse_field(value: &str, unit: &str, low: u32, high: u32) -> Result<(), String> {
    for field in value.split(',') {
        if field.find('*').is_some_and(|index| index != 0) {
            return Err(format!("Field ({field}) has an invalid wildcard expression"));
        }
    }
    let value = value.replace('*', &format!("{low}-{high}"));
    let range = Regex::new(r"^(\d+)(?:-(\d+))?(?:/(\d+))?$").unwrap();
    for part in value.split(',') {
        let Some(captures) = range.captures(part) else {
            return Err(format!("Field ({unit}) cannot be parsed"));
        };
        let number = |text: &str| text.parse::<f64>().unwrap_or(f64::INFINITY);
        let lower = number(&captures[1]);
        let upper = captures.get(2).map(|m| number(m.as_str()));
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
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate;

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
}
