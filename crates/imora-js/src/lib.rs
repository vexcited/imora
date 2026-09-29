//! javascript semantics that gallery's answers depend on, so imora's come out byte for byte the same:
//! how numbers print and parse, `JSON.stringify`, `Date`, `String(value)`, and ports of the lodash
//! and luxon helpers gallery uses.

pub mod lodash;
pub mod luxon;

use jiff::Timestamp;
use serde_json::Value;

/// `Number.prototype.toString()`: plain digits between 1e-7 and 1e21, the shortest exponent form
/// otherwise, `-0` as `0`.
#[must_use]
pub fn number_to_string(number: f64) -> String {
    ryu_js::Buffer::new().format(number).to_owned()
}

/// `Math.round`, halves go up.
#[must_use]
pub fn round(x: f64) -> f64 {
    let floor = x.floor();
    if x - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// a number as json the way it leaves a javascript program, safe integers without a fraction.
#[must_use]
pub fn number_value(x: f64) -> Value {
    const MAX_SAFE: f64 = 9_007_199_254_740_992.0;
    if x.is_finite() && x.fract() == 0.0 && x.abs() < MAX_SAFE {
        #[expect(clippy::cast_possible_truncation, reason = "a safe integer fits an i64 exactly")]
        Value::from(x as i64)
    } else {
        serde_json::Number::from_f64(x).map_or(Value::Null, Value::Number)
    }
}

/// `Number(string)`, the `StringToNumber` grammar: trimmed, empty is zero, hex, octal and binary
/// prefixes, `Infinity`, and decimal literals only.
#[must_use]
pub fn parse_number(text: &str) -> f64 {
    // plain decimals, most of what gallery's inputs hold, skip the trimming and radix prefixes.
    let bytes = text.as_bytes();
    if let (Some(&first), Some(&last)) = (bytes.first(), bytes.last())
        && (first.is_ascii_digit() || first == b'-' || first == b'.')
        && last.is_ascii_digit()
        && !(first == b'0' && bytes.get(1).is_some_and(u8::is_ascii_alphabetic))
    {
        let (sign, unsigned) = if first == b'-' { (-1.0, &text[1..]) } else { (1.0, text) };
        if is_decimal_literal(unsigned) {
            return unsigned.parse::<f64>().map_or(f64::NAN, |value| sign * value);
        }
    }
    let trimmed = text.trim_matches(is_space);
    if trimmed.is_empty() {
        return 0.0;
    }
    let radix = |prefix: [&str; 2], radix: u32| {
        prefix.iter().find_map(|p| trimmed.strip_prefix(p)).map(|digits| {
            if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
                return f64::NAN;
            }
            digits.chars().fold(0.0, |acc, c| acc * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0)))
        })
    };
    if let Some(value) = radix(["0x", "0X"], 16).or_else(|| radix(["0o", "0O"], 8)).or_else(|| radix(["0b", "0B"], 2)) {
        return value;
    }
    let (sign, unsigned) = match trimmed.as_bytes()[0] {
        b'+' => (1.0, &trimmed[1..]),
        b'-' => (-1.0, &trimmed[1..]),
        _ => (1.0, trimmed),
    };
    if unsigned == "Infinity" {
        return sign * f64::INFINITY;
    }
    if !is_decimal_literal(unsigned) {
        return f64::NAN;
    }
    unsigned.parse::<f64>().map_or(f64::NAN, |value| sign * value)
}

/// `StrUnsignedDecimalLiteral` without `Infinity`.
fn is_decimal_literal(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    let digits = |i: &mut usize| {
        let start = *i;
        while *i < bytes.len() && bytes[*i].is_ascii_digit() {
            *i += 1;
        }
        *i - start
    };
    let mut mantissa = digits(&mut i);
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        mantissa += digits(&mut i);
    }
    if mantissa == 0 {
        return false;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        if digits(&mut i) == 0 {
            return false;
        }
    }
    i == bytes.len()
}

/// `String.prototype.length`, in utf-16 code units.
#[must_use]
pub fn len16(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// `str.padEnd(length)` with spaces, `length` goes through `ToLength`.
#[must_use]
pub fn pad_end(text: &str, length: f64) -> String {
    let target = if length.is_nan() || length <= 0.0 { 0 } else { length.min(1e9) as usize };
    let current = len16(text);
    let mut out = text.to_string();
    if current < target {
        out.push_str(&" ".repeat(target - current));
    }
    out
}

/// `ToInt32`.
#[must_use]
pub fn to_int32(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    value.trunc().rem_euclid(4_294_967_296.0) as u32 as i32
}

/// `ToUint16`.
#[must_use]
pub fn to_uint16(value: f64) -> u16 {
    if !value.is_finite() {
        return 0;
    }
    value.trunc().rem_euclid(65_536.0) as u16
}

/// `String.fromCharCode` of one unit, a lone surrogate turns into U+FFFD like it does once encoded as utf-8.
#[must_use]
pub fn from_char_code(unit: u16) -> char {
    char::from_u32(u32::from(unit)).unwrap_or('\u{fffd}')
}

/// javascript's whitespace and line terminators: unicode `White_Space` without U+0085, plus the bom.
#[must_use]
pub fn is_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// `String.prototype.trim`.
#[must_use]
pub fn trim(input: &str) -> &str {
    input.trim_matches(is_space)
}

/// `String.prototype.trimStart`.
#[must_use]
pub fn trim_start(input: &str) -> &str {
    input.trim_start_matches(is_space)
}

/// `String(value)` for a json value.
#[must_use]
pub fn to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "null".into(),
        Value::Array(items) => items
            .iter()
            .map(|item| if item.is_null() { String::new() } else { to_string(item) })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
        Value::Number(n) => number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::Bool(b) => b.to_string(),
    }
}

/// `encodeURIComponent`: everything but letters, digits and `-_.!~*'()` percent encoded as utf-8.
#[must_use]
pub fn encode_uri_component(value: &str) -> String {
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

    const COMPONENT: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'!')
        .remove(b'~')
        .remove(b'*')
        .remove(b'\'')
        .remove(b'(')
        .remove(b')');
    utf8_percent_encode(value, COMPONENT).to_string()
}

/// `serde_json`'s output with numbers printed the way `JSON.stringify` prints them. that makes it
/// byte for byte `JSON.stringify`'s: both escape `"`, `\\` and the c0 controls alike, with the same
/// short forms and lowercase `\u00xx`, and leave everything else as it is. integers keep their
/// digits, floats print like `Number.prototype.toString()`, non-finite ones as `null`.
#[derive(Clone, Copy, Debug, Default)]
pub struct JsFormatter;

impl serde_json::ser::Formatter for JsFormatter {
    fn write_f64<W: ?Sized + std::io::Write>(&mut self, writer: &mut W, value: f64) -> std::io::Result<()> {
        writer.write_all(ryu_js::Buffer::new().format(value).as_bytes())
    }

    fn write_f32<W: ?Sized + std::io::Write>(&mut self, writer: &mut W, value: f32) -> std::io::Result<()> {
        self.write_f64(writer, f64::from(value))
    }
}

/// `JSON.stringify` of anything serializable, into `writer`.
///
/// # Errors
///
/// what writing to `writer` or serializing `value` fails with.
pub fn to_writer<W: std::io::Write, T: ?Sized + serde::Serialize>(writer: W, value: &T) -> serde_json::Result<()> {
    value.serialize(&mut serde_json::Serializer::with_formatter(writer, JsFormatter))
}

/// `JSON.stringify` of anything serializable.
///
/// # Errors
///
/// what serializing `value` fails with, such as a map with keys that are not strings.
pub fn to_vec<T: ?Sized + serde::Serialize>(value: &T) -> serde_json::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(128);
    to_writer(&mut out, value)?;
    Ok(out)
}

/// `JSON.stringify` of a json value.
#[must_use]
pub fn stringify(value: &Value) -> String {
    // a `Value` always serializes, into utf-8.
    String::from_utf8(to_vec(value).unwrap_or_default()).unwrap_or_default()
}

/// `JSON.stringify(JSON.parse(text))` in one pass, for json text without duplicate keys such as
/// postgres's `json_build_object` output: whitespace is dropped, strings without escapes are copied
/// as they are, escaped strings are decoded and quoted again, and numbers are printed like
/// [`to_writer`] prints them. fails where `JSON.parse` would on the tokens, it does not check
/// that brackets, commas and colons are in a valid order.
///
/// # Errors
///
/// a malformed string or number, a raw control character in a string, or a stray byte.
pub fn restringify(text: &str) -> Result<String, serde_json::Error> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        match byte {
            b' ' | b'\t' | b'\n' | b'\r' => index += 1,
            b'{' | b'}' | b'[' | b']' | b',' | b':' => {
                out.push(byte);
                index += 1;
            }
            b'"' => {
                let end = string_end(bytes, index + 1);
                let token = &text[index..end.min(bytes.len())];
                let body = &bytes[index + 1..end.saturating_sub(1).max(index + 1)];
                if end <= bytes.len() && !body.contains(&b'\\') && body.iter().all(|&b| b >= 0x20) {
                    out.extend_from_slice(token.as_bytes());
                } else {
                    let decoded: String = serde_json::from_str(token)?;
                    to_writer(&mut out, &decoded)?;
                }
                index = end;
            }
            b't' | b'f' | b'n' => {
                let word: &[u8] = match byte {
                    b't' => b"true",
                    b'f' => b"false",
                    _ => b"null",
                };
                if !bytes[index..].starts_with(word) {
                    return Err(stray(text, index));
                }
                out.extend_from_slice(word);
                index += word.len();
            }
            b'-' | b'0'..=b'9' => {
                let length = bytes[index..]
                    .iter()
                    .position(|b| !matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
                    .unwrap_or(bytes.len() - index);
                let number: serde_json::Number = serde_json::from_str(&text[index..index + length])?;
                to_writer(&mut out, &number)?;
                index += length;
            }
            _ => return Err(stray(text, index)),
        }
    }
    // only valid utf-8 went in: tokens are copied whole or written as ascii.
    Ok(String::from_utf8(out).unwrap_or_default())
}

/// the index just past the `"` closing the string whose content starts at `start`, or one past the
/// end of `bytes` when it never closes.
fn string_end(bytes: &[u8], start: usize) -> usize {
    let mut index = start;
    while let Some(offset) = memchr::memchr2(b'"', b'\\', &bytes[index..]) {
        index += offset;
        if bytes[index] == b'"' {
            return index + 1;
        }
        index += 2;
    }
    bytes.len() + 1
}

/// the error `JSON.parse` would give for the byte at `index`, as serde_json words it.
fn stray(text: &str, index: usize) -> serde_json::Error {
    serde_json::from_str::<Value>(&text[index..])
        .err()
        .unwrap_or_else(|| serde_json::from_str::<Value>("?").unwrap_err())
}

/// `Date.prototype.toISOString()`, millisecond precision and a `Z`.
#[must_use]
pub fn iso(timestamp: Timestamp) -> String {
    let dt = jiff::tz::Offset::UTC.to_datetime(timestamp);
    let year = dt.year();
    if !(0..=9999).contains(&year) {
        // the extended `+yyyyyy` years go through jiff's formatter.
        return timestamp.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    }
    let mut out = [0u8; 24];
    let mut put = |at: usize, value: i32, width: usize| {
        let mut value = value;
        for i in (0..width).rev() {
            out[at + i] = b'0' + (value % 10) as u8;
            value /= 10;
        }
    };
    put(0, i32::from(year), 4);
    put(5, i32::from(dt.month()), 2);
    put(8, i32::from(dt.day()), 2);
    put(11, i32::from(dt.hour()), 2);
    put(14, i32::from(dt.minute()), 2);
    put(17, i32::from(dt.second()), 2);
    put(20, i32::from(dt.millisecond()), 3);
    for (at, byte) in [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':'), (19, b'.'), (23, b'Z')] {
        out[at] = byte;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `new Date(input).toISOString()` for the iso formats javascript parses, date times without an
/// offset read in the local time zone.
#[must_use]
pub fn parse_date(input: &str) -> Option<String> {
    use std::sync::LazyLock;

    use jiff::{civil::DateTime, tz::TimeZone};
    use regex::Regex;

    static DATE_ONLY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d{4})(?:-(\d{2})(?:-(\d{2}))?)?$").expect("valid regex"));
    if let Some(captures) = DATE_ONLY.captures(input) {
        let month = captures.get(2).map_or("01", |m| m.as_str());
        let day = captures.get(3).map_or("01", |m| m.as_str());
        let timestamp: Timestamp = format!("{}-{month}-{day}T00:00:00Z", &captures[1]).parse().ok()?;
        return Some(iso(timestamp));
    }

    let normalized = input.replacen(' ', "T", 1);
    if let Ok(timestamp) = normalized.parse::<Timestamp>() {
        return Some(iso(timestamp));
    }
    let local: DateTime = normalized.parse().ok()?;
    let timestamp = local.to_zoned(TimeZone::system()).ok()?.timestamp();
    Some(iso(timestamp))
}

#[cfg(test)]
mod tests {
    /// `restringify` gives the bytes the parse then stringify path gives, on every token kind.
    #[test]
    fn restringify_matches_parse_then_stringify() {
        let cases = [
            r#"{"id" : "a", "n" : 1, "f" : 1.50, "e" : 1e21, "z" : -0, "neg" : -12, "big" : 18446744073709551615}"#,
            r#"{"s" : "caf\u00e9 \"q\" \\ \/ \t\u0001\ud83d\ude00", "raw" : "é ü 😀", "empty" : ""}"#,
            r#"[true, false, null, [ ], { }, 0.1, 2.5e-7, 123456789012345678901234567890, -1.0e+2]"#,
            r#"{"nested" : {"a" : [1, {"b" : null}]}, "k\"ey" : 3}"#,
            "  \n\t[1 ,\r\n 2]  ",
        ];
        for case in cases {
            let expected = stringify(&serde_json::from_str::<Value>(case).unwrap());
            assert_eq!(restringify(case).unwrap(), expected, "{case}");
        }
        for bad in ["[1, x]", "\"open", "\"a\u{1}b\"", "[tru]", "[1.]"] {
            assert!(restringify(bad).is_err(), "{bad:?}");
        }
    }

    /// real sync rows, as postgres prints them.
    #[test]
    fn restringify_sync_rows() {
        let rows = {
            let file =
                std::fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/../../bench/fixtures/sync-rows.txt.gz"))
                    .expect("fixture");
            std::io::read_to_string(flate2::read::GzDecoder::new(file)).expect("gzip")
        };
        for row in rows.lines() {
            assert_eq!(restringify(row).unwrap(), stringify(&serde_json::from_str::<Value>(row).unwrap()));
        }
    }

    use super::*;

    #[test]
    fn strings_escape_like_serde_json() {
        let mut text: String = (0u8..0x80).map(char::from).collect();
        text.push_str("é漢字😀\u{2028}\u{2029}\"\\/");
        let value = Value::String(text.clone());
        assert_eq!(stringify(&value), serde_json::to_string(&text).unwrap());
        assert_eq!(
            stringify(&serde_json::json!({"a\n": [1, -2.5, null, true, "x"]})),
            r#"{"a\n":[1,-2.5,null,true,"x"]}"#
        );
    }

    #[test]
    fn random_strings_escape_like_serde_json() {
        let alphabet: Vec<char> = "ab\"\\\n\t\u{0}\u{1f}\u{7f}é😀 ".chars().collect();
        let mut state = 7u64;
        for _ in 0..5000 {
            let mut text = String::new();
            for _ in 0..(state % 40) {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                text.push(alphabet[(state >> 33) as usize % alphabet.len()]);
            }
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            assert_eq!(stringify(&Value::String(text.clone())), serde_json::to_string(&text).unwrap());
        }
    }

    #[test]
    fn iso_matches_strftime() {
        for ms in [
            0i64,
            1,
            999,
            86_399_999,
            1_727_000_000_123,
            253_402_207_199_999,
            -62_167_219_200_000,
            -1,
            -62_167_219_200_001,
        ] {
            let t = Timestamp::from_millisecond(ms).unwrap();
            assert_eq!(iso(t), t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(), "{ms}");
        }
    }

    #[test]
    fn parse_number_fast_path_agrees() {
        for text in
            ["0", "12", "-3.5", ".5", "-.5", "1e3", "1e", "1.", "0x10", "-0x10", "0b1", "01", "-0", "1_0", "12abc", "٣"]
        {
            let slow = {
                let t = text.trim_matches(is_space);
                t.parse::<f64>().ok()
            };
            let fast = parse_number(text);
            // the fast path only answers plain decimals, which rust's parser reads the same way.
            if let Some(slow) = slow.filter(|_| is_decimal_literal(text.trim_start_matches('-'))) {
                assert_eq!(fast.to_bits(), slow.to_bits(), "{text}");
            }
        }
        assert!(parse_number("0x10") == 16.0 && parse_number("-0x10").is_nan() && parse_number("1_0").is_nan());
    }

    #[test]
    fn prints_numbers_like_javascript() {
        let cases = [
            (1.0, "1"),
            (1.5, "1.5"),
            (13.59, "13.59"),
            (-120.0, "-120"),
            (0.000001, "0.000001"),
            (0.0000001, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (1e21, "1e+21"),
            (1e20, "100000000000000000000"),
            (123.456, "123.456"),
            (123456789012345680000.0, "123456789012345680000"),
            (1.2345e25, "1.2345e+25"),
            (-0.5, "-0.5"),
            (-0.0, "0"),
            (48.8566, "48.8566"),
            (0.1 + 0.2, "0.30000000000000004"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
        ];
        for (number, expected) in cases {
            assert_eq!(number_to_string(number), expected, "{number}");
        }
    }

    #[test]
    fn spaces_are_javascript_whitespace() {
        let javascript =
            "\t\n\u{b}\u{c}\r \u{a0}\u{1680}\u{2000}\u{2005}\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}";
        assert!(javascript.chars().all(is_space));
        assert!(!is_space('\u{85}') && !is_space('\u{200b}') && !is_space('a'));
    }

    #[test]
    fn formats_dates_like_to_iso_string() {
        let ts: Timestamp = "2026-09-25T23:49:00.369654Z".parse().unwrap();
        assert_eq!(iso(ts), "2026-09-25T23:49:00.369Z");
        let ts: Timestamp = "2026-09-25T23:49:00Z".parse().unwrap();
        assert_eq!(iso(ts), "2026-09-25T23:49:00.000Z");
    }

    #[test]
    fn encodes_uri_components() {
        assert_eq!(encode_uri_component("my photo (1).jpg"), "my%20photo%20(1).jpg");
        assert_eq!(encode_uri_component("é/a?b=c&d"), "%C3%A9%2Fa%3Fb%3Dc%26d");
    }

    #[test]
    fn parses_numbers_like_javascript() {
        for (text, expected) in [
            ("1", 1.0),
            (" 7 ", 7.0),
            ("0x10", 16.0),
            ("1e2", 100.0),
            ("-2", -2.0),
            ("2.5", 2.5),
            (".5", 0.5),
            ("5.", 5.0),
            ("", 0.0),
            ("\u{a0}3\n", 3.0),
            ("-Infinity", f64::NEG_INFINITY),
            ("0b11", 3.0),
        ] {
            assert_eq!(parse_number(text), expected, "{text:?}");
        }
        for text in ["abc", "1e", "-0x10", "1 2", "infinity", "inf", "NaN", ".", "0x", "\u{85}1"] {
            assert!(parse_number(text).is_nan(), "{text:?}");
        }
    }

    #[test]
    fn converts_to_integers_like_javascript() {
        assert_eq!(to_int32(4_294_967_297.0), 1);
        assert_eq!(to_int32(-1.5), -1);
        assert_eq!(to_uint16(-1.0), 65535);
        assert_eq!(len16("a😀"), 3);
        assert_eq!(pad_end("ab", 4.0), "ab  ");
    }

    #[test]
    fn rounds_halves_up() {
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(2.5), 3.0);
    }

    #[test]
    fn stringifies_like_javascript() {
        let value = serde_json::json!({ "a": [1, 1.5, 1e21, "é\"", null, true], "b": {} });
        assert_eq!(stringify(&value), r#"{"a":[1,1.5,1e+21,"é\"",null,true],"b":{}}"#);
    }
}
