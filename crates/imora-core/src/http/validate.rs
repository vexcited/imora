//! request validation producing the same issues as the zod 4 schemas of gallery,
//! so clients see identical `Validation failed` responses.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use imora_js as js;

use crate::error::ApiError;

const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// `z.uuid()`, any version and the nil and max uuids.
const UUID_ANY_PATTERN: &str = "/^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[1-8][0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}|00000000-0000-0000-0000-000000000000|ffffffff-ffff-ffff-ffff-ffffffffffff)$/";
static UUID_ANY: Uuid8 = Uuid8 { versions: b'1'..=b'8', nil_and_max: true };
static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[\p{L}\p{M}\p{N}.!#$%&'*+/=?^_`{|}~-]+@[\p{L}\p{N}](?:[\p{L}\p{M}\p{N}-]{0,61}[\p{L}\p{M}\p{N}])?(?:\.[\p{L}\p{N}](?:[\p{L}\p{M}\p{N}-]{0,61}[\p{L}\p{M}\p{N}])?)*$").unwrap()
});
const EMAIL_PATTERN: &str = r"/^[\p{L}\p{M}\p{N}.!#$%&'*+/=?^_`{|}~-]+@[\p{L}\p{N}](?:[\p{L}\p{M}\p{N}-]{0,61}[\p{L}\p{M}\p{N}])?(?:\.[\p{L}\p{N}](?:[\p{L}\p{M}\p{N}-]{0,61}[\p{L}\p{M}\p{N}])?)*$/u";

/// zod's uuid patterns, `^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-V[0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}$`
/// with the version digit `V` in `versions`, checked byte by byte: a bulk request holds hundreds.
struct Uuid8 {
    versions: std::ops::RangeInclusive<u8>,
    /// `z.uuid()` also takes the nil and max uuids, lowercase.
    nil_and_max: bool,
}

impl Uuid8 {
    fn is_match(&self, value: &str) -> bool {
        let bytes = value.as_bytes();
        if bytes.len() != 36 {
            return false;
        }
        if self.nil_and_max
            && (value == "00000000-0000-0000-0000-000000000000" || value == "ffffffff-ffff-ffff-ffff-ffffffffffff")
        {
            return true;
        }
        bytes.iter().enumerate().all(|(i, &b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => self.versions.contains(&b),
            19 => matches!(b, b'8' | b'9' | b'a' | b'b' | b'A' | b'B'),
            _ => b.is_ascii_hexdigit(),
        })
    }
}

/// the patterns `regex_string` checks, compiled once each: compiling costs far more than matching.
fn cached_regex(pattern: &str) -> Regex {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: LazyLock<Mutex<HashMap<String, Regex>>> = LazyLock::new(Default::default);
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // a `Regex` clone shares its compiled program.
    cache.entry(pattern.to_owned()).or_insert_with(|| Regex::new(pattern).expect("valid pattern")).clone()
}

static PIN_CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{6}$").unwrap());
const PIN_CODE_PATTERN: &str = r"/^\d{6}$/";

static UUID_V4: Uuid8 = Uuid8 { versions: b'4'..=b'4', nil_and_max: false };
const UUID_V4_PATTERN: &str =
    r"/^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-4[0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12})$/";

static UUID_V7: Uuid8 = Uuid8 { versions: b'7'..=b'7', nil_and_max: false };
const UUID_V7_PATTERN: &str =
    r"/^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-7[0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12})$/";

/// the type name zod reports for a value, `None` being `undefined`.
fn type_name(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

/// the result of javascript `typeof`, used by gallery's custom email message.
fn type_of(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null | Value::Array(_) | Value::Object(_)) => "object",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
    }
}

fn invalid_type(expected: &str, path: Value, value: Option<&Value>) -> Value {
    json!({
        "expected": expected,
        "code": "invalid_type",
        "path": path,
        "message": format!("Invalid input: expected {expected}, received {}", type_name(value))})
}

fn invalid_format(format: &str, pattern: &str, path: Value, message: String) -> Value {
    json!({
        "origin": "string",
        "code": "invalid_format",
        "format": format,
        "pattern": pattern,
        "path": path,
        "message": message})
}

fn too_small(origin: &str, minimum: impl Into<Value>, path: Value) -> Value {
    let minimum = minimum.into();
    let message = match origin {
        "string" => format!("Too small: expected string to have >={minimum} characters"),
        "array" => format!("Too small: expected array to have >={minimum} items"),
        _ => format!("Too small: expected {origin} to be >={minimum}"),
    };
    json!({
        "origin": origin,
        "code": "too_small",
        "minimum": minimum,
        "inclusive": true,
        "path": path,
        "message": message})
}

/// the pieces other schema validators build issues from.
pub fn invalid_type_issue(expected: &str, path: Value, value: Option<&Value>) -> Value {
    invalid_type(expected, path, value)
}

pub fn too_small_issue(origin: &str, minimum: impl Into<Value>, path: Value) -> Value {
    too_small(origin, minimum, path)
}

pub fn uuid_issue(path: Value) -> Value {
    invalid_format("uuid", UUID_V4_PATTERN, path, "Invalid UUID".into())
}

pub fn is_uuid_v4(value: &str) -> bool {
    UUID_V4.is_match(value)
}

/// the issue `isoDatetimeToDate` reports for a value, `None` when it is a valid datetime.
pub fn invalid_datetime(value: &Value, path: Value) -> Option<Value> {
    let message = format!("Invalid input: expected ISO 8601 datetime string, received {}", type_of(Some(value)));
    match value {
        Value::String(text) if DATETIME.is_match(text) => None,
        Value::String(_) => Some(invalid_format("datetime", DATETIME_PATTERN, path, message)),
        other => {
            let mut issue = invalid_type("string", path, Some(other));
            issue["message"] = message.into();
            Some(issue)
        }
    }
}

pub fn failed(issues: Vec<Value>) -> ApiError {
    ApiError::validation(issues)
}

/// validates the object fields of a request payload, in schema order.
pub struct Validator<'a> {
    map: &'a Map<String, Value>,
    issues: Vec<Value>,
    /// the path of the object being validated, for nested schemas.
    prefix: Vec<Value>,
}

impl<'a> Validator<'a> {
    fn field(&self, key: &str) -> Option<&'a Value> {
        self.map.get(key)
    }

    /// the value at `key`, for validators written by hand.
    pub fn raw_field(&self, key: &str) -> Option<Value> {
        self.field(key).cloned()
    }

    /// an issue built by hand, kept in order with the others.
    pub fn push_issue(&mut self, issue: Value) {
        self.issues.push(issue);
    }

    pub fn path(&self, key: &str) -> Value {
        self.path_to(&[key.into()])
    }

    fn path_to(&self, segments: &[Value]) -> Value {
        Value::Array(self.prefix.iter().chain(segments).cloned().collect())
    }

    fn string_value(&mut self, key: &str, optional: bool) -> Option<String> {
        match self.field(key) {
            None if optional => None,
            Some(Value::String(value)) => Some(value.clone()),
            other => {
                self.issues.push(invalid_type("string", self.path(key), other));
                None
            }
        }
    }

    pub fn string(&mut self, key: &str) -> String {
        self.string_value(key, false).unwrap_or_default()
    }

    pub fn optional_string(&mut self, key: &str) -> Option<String> {
        self.string_value(key, true)
    }

    pub fn string_min(&mut self, key: &str, min: usize) -> String {
        let value = self.string_value(key, false).unwrap_or_default();
        if self.field(key).is_some_and(Value::is_string) && value.encode_utf16().count() < min {
            self.issues.push(too_small("string", min, self.path(key)));
        }
        value
    }

    /// gallery's `toEmail`: a unicode aware email, lowercased.
    pub fn email(&mut self, key: &str) -> String {
        let value = self.field(key);
        let message = format!("Invalid input: expected email, received {}", type_of(value));

        match value {
            Some(Value::String(email)) if EMAIL.is_match(email) => email.to_lowercase(),
            Some(Value::String(_)) => {
                self.issues.push(invalid_format("email", EMAIL_PATTERN, self.path(key), message));
                String::new()
            }
            other => {
                let mut issue = invalid_type("string", self.path(key), other);
                issue["message"] = message.into();
                self.issues.push(issue);
                String::new()
            }
        }
    }

    fn pin_code_value(&mut self, key: &str, optional: bool) -> Option<String> {
        let value = self.string_value(key, optional)?;
        if !PIN_CODE.is_match(&value) {
            let message = format!("Invalid string: must match pattern {PIN_CODE_PATTERN}");
            self.issues.push(invalid_format("regex", PIN_CODE_PATTERN, self.path(key), message));
        }
        Some(value)
    }

    pub fn pin_code(&mut self, key: &str) -> String {
        self.pin_code_value(key, false).unwrap_or_default()
    }

    pub fn optional_pin_code(&mut self, key: &str) -> Option<String> {
        self.pin_code_value(key, true)
    }

    pub fn optional_bool(&mut self, key: &str) -> Option<bool> {
        match self.field(key) {
            None => None,
            Some(Value::Bool(value)) => Some(*value),
            other => {
                self.issues.push(invalid_type("boolean", self.path(key), other));
                None
            }
        }
    }

    /// `z.int().min(min).optional()`.
    pub fn optional_int_min(&mut self, key: &str, min: i64) -> Option<i64> {
        let value = self.field(key)?;
        let Some(number) = value.as_f64() else {
            self.issues.push(invalid_type("number", self.path(key), Some(value)));
            return None;
        };

        if number.fract() != 0.0 {
            self.issues.push(json!({
                "expected": "int",
                "format": "safeint",
                "code": "invalid_type",
                "path": self.path(key),
                "message": "Invalid input: expected int, received number"}));
            return None;
        }

        if number > MAX_SAFE_INTEGER {
            self.issues.push(json!({
                "code": "too_big",
                "maximum": MAX_SAFE_INTEGER as i64,
                "note": "Integers must be within the safe integer range.",
                "origin": "int",
                "inclusive": true,
                "path": self.path(key),
                "message": format!("Too big: expected int to be <={}", MAX_SAFE_INTEGER as i64)}));
        } else if number < -MAX_SAFE_INTEGER {
            self.issues.push(json!({
                "code": "too_small",
                "minimum": -(MAX_SAFE_INTEGER as i64),
                "note": "Integers must be within the safe integer range.",
                "origin": "int",
                "inclusive": true,
                "path": self.path(key),
                "message": format!("Too small: expected int to be >=-{}", MAX_SAFE_INTEGER as i64)}));
        }

        // zod keeps checking the minimum after the safe integer range.
        let number = number as i64;
        if number < min {
            self.issues.push(too_small("number", min, self.path(key)));
        }
        Some(number)
    }

    /// `z.array(z.enum(values)).min(1)`, optional when `optional` is set.
    pub fn enum_array(&mut self, key: &str, values: &[&str], optional: bool) -> Option<Vec<String>> {
        let items = match self.field(key) {
            None if optional => return None,
            Some(Value::Array(items)) => items,
            other => {
                self.issues.push(invalid_type("array", self.path(key), other));
                return None;
            }
        };

        let mut result = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            match item.as_str().filter(|item| values.contains(item)) {
                Some(item) => result.push(item.to_string()),
                None => {
                    let options = values.iter().map(|v| format!("\"{v}\"")).collect::<Vec<_>>().join("|");
                    self.issues.push(json!({
                        "code": "invalid_value",
                        "values": values,
                        "path": [key, index],
                        "message": format!("Invalid option: expected one of {options}")}));
                }
            }
        }

        if items.is_empty() {
            self.issues.push(too_small("array", 1, self.path(key)));
        }
        Some(result)
    }
}

fn enum_issue(values: &[&str], path: Value) -> Value {
    let options = values.iter().map(|v| format!("\"{v}\"")).collect::<Vec<_>>().join("|");
    json!({
        "code": "invalid_value",
        "values": values,
        "path": path,
        "message": format!("Invalid option: expected one of {options}")})
}

fn custom(path: Value, message: &str) -> Value {
    json!({ "code": "custom", "path": path, "message": message })
}

/// an issue pushed from a zod transform, which keeps the message before the path.
fn transform_issue(path: Value, message: &str) -> Value {
    json!({ "code": "custom", "message": message, "path": path })
}

/// validators for query strings, where every value is a string or an array of them.
impl Validator<'_> {
    /// `z.enum(values).optional()`, any non member input is an invalid option.
    pub fn optional_enum(&mut self, key: &str, values: &[&str]) -> Option<String> {
        match self.field(key)? {
            Value::String(value) if values.contains(&value.as_str()) => Some(value.clone()),
            _ => {
                self.issues.push(enum_issue(values, self.path(key)));
                None
            }
        }
    }

    /// gallery's `stringToBool`, `z.stringbool` accepting exactly `true` and `false`.
    pub fn optional_stringbool(&mut self, key: &str) -> Option<bool> {
        match self.field(key)? {
            Value::String(value) if value == "true" => Some(true),
            Value::String(value) if value == "false" => Some(false),
            Value::String(_) => {
                self.issues.push(json!({
                    "code": "invalid_value",
                    "expected": "stringbool",
                    "values": ["true", "false"],
                    "path": self.path(key),
                    "message": "Invalid option: expected one of \"true\"|\"false\""}));
                None
            }
            other => {
                self.issues.push(invalid_type("string", self.path(key), Some(other)));
                None
            }
        }
    }

    fn uuid_value(&mut self, value: Option<&Value>, path: Value) -> Option<uuid::Uuid> {
        match value {
            Some(Value::String(value)) if UUID_V4.is_match(value) => value.parse().ok(),
            Some(Value::String(_)) => {
                self.issues.push(invalid_format("uuid", UUID_V4_PATTERN, path, "Invalid UUID".into()));
                None
            }
            other => {
                self.issues.push(invalid_type("string", path, other));
                None
            }
        }
    }

    /// `z.uuidv7()`.
    pub fn uuid_v7(&mut self, key: &str) -> Uuid {
        let path = self.path(key);
        match self.field(key) {
            Some(Value::String(value)) if UUID_V7.is_match(value) => value.parse().unwrap_or_default(),
            Some(Value::String(_)) => {
                self.issues.push(invalid_format("uuid", UUID_V7_PATTERN, path, "Invalid UUID".into()));
                Uuid::default()
            }
            other => {
                let other = other.cloned();
                self.issues.push(invalid_type("string", path, other.as_ref()));
                Uuid::default()
            }
        }
    }

    /// `z.uuidv4().optional()`.
    pub fn optional_uuid(&mut self, key: &str) -> Option<uuid::Uuid> {
        let value = self.field(key)?;
        self.uuid_value(Some(value), self.path(key))
    }

    /// `z.preprocess(toArray, z.array(z.uuidv4())).optional()`.
    pub fn optional_uuid_array(&mut self, key: &str) -> Option<Vec<uuid::Uuid>> {
        let items = match self.field(key)? {
            Value::Array(items) => items.iter().collect::<Vec<_>>(),
            value => vec![value],
        };
        let ids: Vec<_> = items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| self.uuid_value(Some(item), self.path_to(&[key.into(), i.into()])))
            .collect();
        (ids.len() == items.len()).then_some(ids)
    }

    /// `z.preprocess(toArray, z.array(z.string().regex(pattern))).optional()`.
    pub fn optional_regex_array(&mut self, key: &str, regex: &Regex, pattern: &str) -> Option<Vec<String>> {
        let items = match self.field(key)? {
            Value::Array(items) => items.iter().collect::<Vec<_>>(),
            value => vec![value],
        };
        let mut result = Vec::new();
        for (index, item) in items.iter().enumerate() {
            match item {
                Value::String(value) if regex.is_match(value) => result.push(value.clone()),
                Value::String(_) => {
                    let message = format!("Invalid string: must match pattern {pattern}");
                    self.issues.push(invalid_format(
                        "regex",
                        pattern,
                        self.path_to(&[key.into(), index.into()]),
                        message,
                    ));
                }
                other => {
                    self.issues.push(invalid_type("string", self.path_to(&[key.into(), index.into()]), Some(other)))
                }
            }
        }
        (result.len() == items.len()).then_some(result)
    }

    /// `z.preprocess(toArray, z.array(z.string()))`.
    /// `z.array(z.enum(values))`, empty lists allowed.
    pub fn enum_list(&mut self, key: &str, values: &[&str], optional: bool) -> Option<Vec<String>> {
        let items = match self.field(key) {
            None if optional => return None,
            Some(Value::Array(items)) => items,
            other => {
                self.issues.push(invalid_type("array", self.path(key), other));
                return None;
            }
        };
        let mut result = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            match item.as_str().filter(|item| values.contains(item)) {
                Some(item) => result.push(item.to_string()),
                None => {
                    let options = values.iter().map(|v| format!("\"{v}\"")).collect::<Vec<_>>().join("|");
                    self.issues.push(json!({
                        "code": "invalid_value",
                        "values": values,
                        "path": self.path_to(&[key.into(), index.into()]),
                        "message": format!("Invalid option: expected one of {options}")}));
                }
            }
        }
        Some(result)
    }

    /// `z.array(z.string()).max(max)`: element types first, then the length.
    pub fn string_list_max(&mut self, key: &str, max: usize) -> Vec<String> {
        let items = match self.field(key) {
            Some(Value::Array(items)) => items,
            other => {
                self.issues.push(invalid_type("array", self.path(key), other));
                return Vec::new();
            }
        };
        let mut result = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            match item.as_str() {
                Some(text) => result.push(text.to_owned()),
                None => {
                    self.issues.push(invalid_type("string", self.path_to(&[key.into(), index.into()]), Some(item)));
                }
            }
        }
        if items.len() > max {
            self.issues.push(json!({
                "origin": "array",
                "code": "too_big",
                "maximum": max,
                "inclusive": true,
                "path": self.path(key),
                "message": format!("Too big: expected array to have <={max} items")}));
        }
        result
    }

    pub fn string_array(&mut self, key: &str) -> Vec<String> {
        match self.field(key) {
            Some(Value::Array(items)) => items.iter().filter_map(|i| i.as_str().map(str::to_string)).collect(),
            Some(Value::String(value)) => vec![value.clone()],
            other => {
                self.issues.push(invalid_type("array", self.path(key), other));
                Vec::new()
            }
        }
    }

    /// gallery's `boundedTextFilter`, at most 200 code points.
    pub fn optional_bounded_text(&mut self, key: &str) -> Option<String> {
        let value = self.optional_string(key)?;
        if value.chars().count() > 200 {
            self.issues.push(custom(self.path(key), "Filter must be at most 200 characters"));
        }
        Some(value)
    }

    /// `z.coerce.number().int().min(min)`, for a value that is always present like a path parameter.
    pub fn coerced_int(&mut self, key: &str, min: i64) -> Option<i64> {
        let before = self.issues.len();
        let value = self.optional_coerced_int(key, min, i64::MAX);
        (self.issues.len() == before).then_some(value).flatten()
    }

    /// `z.string().regex(pattern, { error: message })`, the pattern printed like a javascript regex.
    pub fn regex_string(&mut self, key: &str, pattern: &str, message: &str) -> Option<String> {
        let value = self.string_value(key, false)?;
        if cached_regex(pattern).is_match(&value) {
            return Some(value);
        }
        self.issues.push(invalid_format("regex", &format!("/{pattern}/"), self.path(key), message.to_string()));
        None
    }

    /// `z.coerce.number().int().min(min).max(max).optional()`.
    pub fn optional_coerced_int(&mut self, key: &str, min: i64, max: i64) -> Option<i64> {
        self.coerced_int_value(key, Some(min), max)
    }

    /// `z.coerce.number().int().positive().optional()`.
    pub fn optional_coerced_positive_int(&mut self, key: &str) -> Option<i64> {
        self.coerced_int_value(key, None, i64::MAX)
    }

    /// a coerced int at least `min`, or above zero without one.
    fn coerced_int_value(&mut self, key: &str, min: Option<i64>, max: i64) -> Option<i64> {
        let value = self.field(key)?;
        // `Number(array)` goes through `String(array)`, which joins the items with commas.
        let text = match value {
            Value::Array(items) => items.iter().map(|i| i.as_str().unwrap_or_default()).collect::<Vec<_>>().join(","),
            other => other.as_str().unwrap_or_default().to_string(),
        };
        let number = js::parse_number(&text);
        let path = self.path(key);

        if number.is_nan() || number.is_infinite() {
            let received = if number.is_nan() { "NaN" } else { "Infinity" };
            self.issues.push(json!({
                "expected": "number",
                "code": "invalid_type",
                "received": received,
                "path": path,
                "message": format!("Invalid input: expected number, received {}", if number.is_nan() { "NaN" } else { "number" })}));
            return None;
        }

        if number.fract() != 0.0 {
            self.issues.push(json!({
                "expected": "int",
                "format": "safeint",
                "code": "invalid_type",
                "path": path,
                "message": "Invalid input: expected int, received number"}));
            return None;
        }

        let safe = MAX_SAFE_INTEGER as i64;
        if number > MAX_SAFE_INTEGER {
            self.issues.push(json!({
                "code": "too_big",
                "maximum": safe,
                "note": "Integers must be within the safe integer range.",
                "origin": "int",
                "inclusive": true,
                "path": path,
                "message": format!("Too big: expected int to be <={safe}")}));
        } else if number < -MAX_SAFE_INTEGER {
            self.issues.push(json!({
                "code": "too_small",
                "minimum": -safe,
                "note": "Integers must be within the safe integer range.",
                "origin": "int",
                "inclusive": true,
                "path": path,
                "message": format!("Too small: expected int to be >=-{safe}")}));
        }

        if let Some(min) = min
            && number < min as f64
        {
            self.issues.push(too_small("number", min, path));
        } else if min.is_none() && number <= 0.0 {
            self.issues.push(json!({
                "origin": "number",
                "code": "too_small",
                "minimum": 0,
                "inclusive": false,
                "path": path,
                "message": "Too small: expected number to be >0"}));
        } else if number > max as f64 {
            self.issues.push(json!({
                "origin": "number",
                "code": "too_big",
                "maximum": max,
                "inclusive": true,
                "path": path,
                "message": format!("Too big: expected number to be <={max}")}));
        }
        Some(number as i64)
    }

    /// `z.coerce.number().min(min).max(max)`, `.optional()` when `optional`. a missing required value
    /// is `Number(undefined)`, so NaN like any text that is not a number.
    pub fn coerced_number(&mut self, key: &str, min: f64, max: f64, optional: bool) -> Option<f64> {
        let value = self.field(key);
        if value.is_none() && optional {
            return None;
        }
        let text = match value {
            None => "undefined".to_string(),
            // `Number(array)` goes through `String(array)`, which joins the items with commas.
            Some(Value::Array(items)) => {
                items.iter().map(|i| i.as_str().unwrap_or_default()).collect::<Vec<_>>().join(",")
            }
            Some(other) => other.as_str().unwrap_or_default().to_string(),
        };
        let number = js::parse_number(&text);
        let path = self.path(key);
        if number.is_nan() || number.is_infinite() {
            let received = if number.is_nan() { "NaN" } else { "Infinity" };
            self.issues.push(json!({
                "expected": "number",
                "code": "invalid_type",
                "received": received,
                "path": path,
                "message": format!("Invalid input: expected number, received {}", if number.is_nan() { "NaN" } else { "number" })}));
            return None;
        }
        let js = |n: f64| if n.fract() == 0.0 { json!(n as i64) } else { json!(n) };
        if number < min {
            self.issues.push(too_small("number", js(min), path));
        } else if number > max {
            self.issues.push(json!({
                "origin": "number",
                "code": "too_big",
                "maximum": js(max),
                "inclusive": true,
                "path": path,
                "message": format!("Too big: expected number to be <={}", js(max))}));
        }
        Some(number)
    }

    /// the timeline `bbox` query parameter, `west,south,east,north`.
    pub fn optional_bbox(&mut self, key: &str) -> Option<[f64; 4]> {
        let value = self.optional_string(key)?;
        let parts: Vec<&str> = value.split(',').collect();
        if parts.len() != 4 {
            self.issues.push(transform_issue(
                self.path(key),
                "bbox must have 4 comma-separated numbers: west,south,east,north",
            ));
            return None;
        }

        let numbers: Vec<f64> = parts.iter().map(|part| js::parse_number(part)).collect();
        if numbers.iter().any(|n| n.is_nan()) {
            self.issues.push(transform_issue(self.path(key), "bbox parts must be valid numbers"));
            return None;
        }

        let before = self.issues.len();
        for (name, number, limit) in [
            ("west", numbers[0], 180.0),
            ("south", numbers[1], 90.0),
            ("east", numbers[2], 180.0),
            ("north", numbers[3], 90.0),
        ] {
            let path = self.path_to(&[key.into(), name.into()]);
            if number.is_infinite() {
                self.issues.push(json!({
                    "expected": "number",
                    "code": "invalid_type",
                    "received": "Infinity",
                    "path": path,
                    "message": "Invalid input: expected number, received number"}));
            } else if number < -limit {
                self.issues.push(json!({
                    "origin": "number",
                    "code": "too_small",
                    "minimum": -limit as i64,
                    "inclusive": true,
                    "path": path,
                    "message": format!("Too small: expected number to be >=-{limit}")}));
            } else if number > limit {
                self.issues.push(json!({
                    "origin": "number",
                    "code": "too_big",
                    "maximum": limit as i64,
                    "inclusive": true,
                    "path": path,
                    "message": format!("Too big: expected number to be <={limit}")}));
            }
        }

        // zod still runs the refinement when a coordinate is out of range.
        if numbers[3] < numbers[1] {
            self.issues.push(custom(
                self.path_to(&[key.into(), "north".into()]),
                "North latitude must be greater than or equal to south latitude",
            ));
        }
        (self.issues.len() == before).then(|| [numbers[0], numbers[1], numbers[2], numbers[3]])
    }
}

const DATETIME_PATTERN: &str = r"/^(?:(?:\d\d[2468][048]|\d\d[13579][26]|\d\d0[48]|[02468][048]00|[13579][26]00)-02-29|\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\d|30)|(?:02)-(?:0[1-9]|1\d|2[0-8])))T(?:(?:[01]\d|2[0-3]):[0-5]\d(?::[0-5]\d(?:\.\d+)?)?(?:Z|([+-](?:[01]\d|2[0-3]):[0-5]\d)))$/";
const DATE_PATTERN: &str = r"/^(?:(?:\d\d[2468][048]|\d\d[13579][26]|\d\d0[48]|[02468][048]00|[13579][26]00)-02-29|\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\d|30)|(?:02)-(?:0[1-9]|1\d|2[0-8])))$/";
static DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&DATE_PATTERN[1..DATE_PATTERN.len() - 1]).unwrap());
static DATETIME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&DATETIME_PATTERN[1..DATETIME_PATTERN.len() - 1]).unwrap());

/// validators for request bodies beyond flat strings and numbers.
impl Validator<'_> {
    /// zod skips object refinements once a type or option check failed.
    pub fn has_aborting_issue(&self) -> bool {
        self.issues
            .iter()
            .any(|issue| matches!(issue["code"].as_str(), Some("invalid_type" | "invalid_value" | "unrecognized_keys")))
    }

    pub fn refine(&mut self, key: &str, valid: bool, message: &str) {
        if !valid {
            let path = self.path(key);
            self.issues.push(custom(path, message));
        }
    }

    pub fn uuid(&mut self, key: &str) -> Uuid {
        let value = self.field(key);
        let path = self.path(key);
        self.uuid_value(value, path).unwrap_or_default()
    }

    /// `z.enum(values)`, a missing value is an invalid option too.
    pub fn enum_value(&mut self, key: &str, values: &[&str]) -> String {
        match self.field(key) {
            Some(Value::String(value)) if values.contains(&value.as_str()) => value.clone(),
            _ => {
                let path = self.path(key);
                self.issues.push(enum_issue(values, path));
                String::new()
            }
        }
    }

    /// `z.string().nullable().transform(empty to null).optional()`, the outer option is presence.
    pub fn optional_nullable_string(&mut self, key: &str) -> Option<Option<String>> {
        match self.field(key)? {
            Value::Null => Some(None),
            Value::String(value) if value.is_empty() => Some(None),
            Value::String(value) => Some(Some(value.clone())),
            other => {
                let path = self.path(key);
                self.issues.push(invalid_type("string", path, Some(other)));
                None
            }
        }
    }

    /// `z.preprocess(split commas, z.array(z.uuidv4())).nonoptional()`, for form posts.
    pub fn split_uuid_list(&mut self, key: &str) -> Option<Vec<Uuid>> {
        let items: Vec<Value> = match self.field(key) {
            Some(Value::String(text)) => text.split(',').map(|part| Value::String(part.into())).collect(),
            Some(Value::Array(items)) => items.clone(),
            other => {
                let path = self.path(key);
                self.issues.push(invalid_type("array", path, other));
                return None;
            }
        };
        let mut ids = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            // the path is only needed to report an issue, which valid ids never do.
            if let Value::String(text) = item
                && UUID_V4.is_match(text)
                && let Ok(id) = text.parse()
            {
                ids.push(id);
                continue;
            }
            let path = self.path_to(&[key.into(), index.into()]);
            if let Some(id) = self.uuid_value(Some(item), path) {
                ids.push(id);
            }
        }
        Some(ids)
    }

    /// `z.preprocess("true"/"false" to booleans, z.boolean()).optional()`.
    pub fn preprocessed_bool(&mut self, key: &str) -> Option<bool> {
        match self.field(key)? {
            Value::String(text) if text == "true" => Some(true),
            Value::String(text) if text == "false" => Some(false),
            _ => self.optional_bool(key),
        }
    }

    /// an object `.refine(check, { message })`, reported on the object itself.
    pub fn refine_root(&mut self, valid: bool, message: &str) {
        if !valid {
            let path = self.path_to(&[]);
            self.issues.push(custom(path, message));
        }
    }

    /// whether any issue was reported, a `pipe` only continues once everything passed.
    pub fn has_issues(&self) -> bool {
        !self.issues.is_empty()
    }

    /// `z.number().gt(gt).max(max).optional()`.
    pub fn optional_number_gt(&mut self, key: &str, gt: f64, max: f64) -> Option<f64> {
        let value = self.field(key)?;
        let path = self.path(key);
        let Some(number) = value.as_f64() else {
            self.issues.push(invalid_type("number", path, Some(value)));
            return None;
        };
        let js = |n: f64| if n.fract() == 0.0 { json!(n as i64) } else { json!(n) };
        if number <= gt {
            self.issues.push(json!({
                "origin": "number",
                "code": "too_small",
                "minimum": js(gt),
                "inclusive": false,
                "path": path,
                "message": format!("Too small: expected number to be >{}", js(gt))}));
        } else if number > max {
            self.issues.push(json!({
                "origin": "number",
                "code": "too_big",
                "maximum": js(max),
                "inclusive": true,
                "path": path,
                "message": format!("Too big: expected number to be <={}", js(max))}));
        }
        Some(number)
    }

    /// `z.int().min(min).max(max)`, required.
    pub fn int_range(&mut self, key: &str, min: i64, max: i64) -> Option<i64> {
        match self.field(key) {
            Some(value) => self.int_value(key, value, Some(min), Some(max)),
            None => {
                let path = self.path(key);
                self.issues.push(invalid_type("number", path, None));
                None
            }
        }
    }

    /// `z.array(z.uuid())` of any version with `.min(min).max(max)`, optional when `optional`.
    pub fn any_uuid_list(&mut self, key: &str, optional: bool, min: usize, max: usize) -> Option<Vec<Uuid>> {
        let items = match self.field(key) {
            None if optional => return None,
            Some(Value::Array(items)) => items,
            other => {
                let path = self.path(key);
                self.issues.push(invalid_type("array", path, other));
                return None;
            }
        };
        let mut ids = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            match item {
                Value::String(value) if UUID_ANY.is_match(value) => ids.extend(value.parse::<Uuid>().ok()),
                Value::String(_) => {
                    let path = self.path_to(&[key.into(), index.into()]);
                    self.issues.push(invalid_format("uuid", UUID_ANY_PATTERN, path, "Invalid UUID".into()))
                }
                other => {
                    let path = self.path_to(&[key.into(), index.into()]);
                    self.issues.push(invalid_type("string", path, Some(other)))
                }
            }
        }
        self.refine_min_items(key, min);
        self.refine_max_items(key, max);
        Some(ids)
    }

    /// `.strict()`: keys the schema does not know are unrecognized, after the other checks.
    pub fn refine_strict(&mut self, known: &[&str]) {
        let keys: Vec<String> = self.map.keys().filter(|key| !known.contains(&key.as_str())).cloned().collect();
        if keys.is_empty() {
            return;
        }
        let quoted: Vec<String> = keys.iter().map(|key| Value::String(key.clone()).to_string()).collect();
        let plural = if keys.len() > 1 { "s" } else { "" };
        let path = Value::Array(self.prefix.clone());
        self.issues.push(json!({
            "code": "unrecognized_keys",
            "keys": keys,
            "path": path,
            "message": format!("Unrecognized key{plural}: {}", quoted.join(", "))}));
    }

    /// `z.number().min(min).max(max).optional()`.
    pub fn optional_number_range(&mut self, key: &str, min: f64, max: f64) -> Option<f64> {
        let value = self.field(key)?;
        let path = self.path(key);
        let Some(number) = value.as_f64() else {
            self.issues.push(invalid_type("number", path, Some(value)));
            return None;
        };
        if number < min {
            self.issues.push(too_small("number", min as i64, path));
        } else if number > max {
            self.issues.push(json!({
                "origin": "number",
                "code": "too_big",
                "maximum": max as i64,
                "inclusive": true,
                "path": path,
                "message": format!("Too big: expected number to be <={max}")}));
        }
        Some(number)
    }

    /// the checks of `z.int()` with optional bounds, `None` when the value is not an integer.
    fn int_value(&mut self, key: &str, value: &Value, min: Option<i64>, max: Option<i64>) -> Option<i64> {
        let path = self.path(key);
        let Some(number) = value.as_f64() else {
            self.issues.push(invalid_type("number", path, Some(value)));
            return None;
        };
        if number.fract() != 0.0 {
            self.issues.push(json!({
                "expected": "int",
                "format": "safeint",
                "code": "invalid_type",
                "path": path,
                "message": "Invalid input: expected int, received number"}));
            return None;
        }
        let safe = MAX_SAFE_INTEGER as i64;
        if number > MAX_SAFE_INTEGER {
            self.issues.push(json!({
                "code": "too_big",
                "maximum": safe,
                "note": "Integers must be within the safe integer range.",
                "origin": "int",
                "inclusive": true,
                "path": path,
                "message": format!("Too big: expected int to be <={safe}")}));
        } else if number < -MAX_SAFE_INTEGER {
            self.issues.push(json!({
                "code": "too_small",
                "minimum": -safe,
                "note": "Integers must be within the safe integer range.",
                "origin": "int",
                "inclusive": true,
                "path": path,
                "message": format!("Too small: expected int to be >=-{safe}")}));
        }
        if let Some(min) = min.filter(|min| number < *min as f64) {
            self.issues.push(too_small("number", min, path.clone()));
        }
        if let Some(max) = max.filter(|max| number > *max as f64) {
            self.issues.push(json!({
                "origin": "number",
                "code": "too_big",
                "maximum": max,
                "inclusive": true,
                "path": path,
                "message": format!("Too big: expected number to be <={max}")}));
        }
        Some(number as i64)
    }

    /// `z.int().optional()`.
    pub fn optional_int(&mut self, key: &str) -> Option<i64> {
        let value = self.field(key)?;
        self.int_value(key, value, None, None)
    }

    /// `z.int()`, required.
    pub fn int(&mut self, key: &str) -> i64 {
        match self.field(key) {
            Some(value) => self.int_value(key, value, None, None).unwrap_or_default(),
            None => {
                let path = self.path(key);
                self.issues.push(invalid_type("number", path, None));
                0
            }
        }
    }

    /// `z.boolean()`, required.
    pub fn bool(&mut self, key: &str) -> bool {
        match self.field(key) {
            Some(Value::Bool(value)) => *value,
            other => {
                let path = self.path(key);
                self.issues.push(invalid_type("boolean", path, other));
                false
            }
        }
    }

    /// `z.int().min(min).max(max).nullish()`, the outer option is presence.
    pub fn optional_nullable_int_range(&mut self, key: &str, min: i64, max: i64) -> Option<Option<i64>> {
        match self.field(key)? {
            Value::Null => Some(None),
            value => self.int_value(key, value, Some(min), Some(max)).map(Some),
        }
    }

    /// `z.uuidv4().nullish()`, the outer option is presence.
    pub fn optional_nullable_uuid(&mut self, key: &str) -> Option<Option<Uuid>> {
        match self.field(key)? {
            Value::Null => Some(None),
            value => {
                let path = self.path(key);
                self.uuid_value(Some(value), path).map(Some)
            }
        }
    }

    /// the raw value of a field, for refinements that look at the input.
    pub fn raw(&self, key: &str) -> Option<&Value> {
        self.field(key)
    }

    /// an object level issue from `ctx.addIssue(message)` in a `superRefine`.
    pub fn refine_object(&mut self, valid: bool, message: &str) {
        if !valid {
            let path = self.path_to(&[]);
            self.issues.push(json!({ "message": message, "code": "custom", "path": path }));
        }
    }

    /// `z.string().nullable().optional()`, the outer option is presence.
    pub fn optional_raw_nullable_string(&mut self, key: &str) -> Option<Option<String>> {
        match self.field(key)? {
            Value::Null => Some(None),
            Value::String(value) => Some(Some(value.clone())),
            other => {
                let path = self.path(key);
                self.issues.push(invalid_type("string", path, Some(other)));
                None
            }
        }
    }

    /// `isoDatetimeToDate.nullish()`, the outer option is presence.
    pub fn optional_nullable_iso_datetime(&mut self, key: &str) -> Option<Option<String>> {
        match self.field(key)? {
            Value::Null => Some(None),
            _ => self.optional_iso_datetime(key).map(Some),
        }
    }

    /// gallery's `hexColor.nullable().optional()`, a hex color given a leading `#`.
    pub fn optional_hex_color(&mut self, key: &str) -> Option<Option<String>> {
        const PATTERN: &str = "/^#?([0-9A-Fa-f]{3}|[0-9A-Fa-f]{4}|[0-9A-Fa-f]{6}|[0-9A-Fa-f]{8})$/";
        static HEX: LazyLock<Regex> =
            LazyLock::new(|| Regex::new("^#?([0-9A-Fa-f]{3}|[0-9A-Fa-f]{4}|[0-9A-Fa-f]{6}|[0-9A-Fa-f]{8})$").unwrap());
        match self.field(key)? {
            Value::Null => Some(None),
            Value::String(value) if HEX.is_match(value) => {
                Some(Some(if value.starts_with('#') { value.clone() } else { format!("#{value}") }))
            }
            Value::String(_) => {
                let message = format!("Invalid string: must match pattern {PATTERN}");
                let path = self.path(key);
                self.issues.push(invalid_format("regex", PATTERN, path, message));
                None
            }
            other => {
                let path = self.path(key);
                self.issues.push(invalid_type("string", path, Some(other)));
                None
            }
        }
    }

    /// the person `birthDate`: any string or null, refined to not be in the future the way
    /// `new Date(value) <= new Date()` reads it, so an unparsable date fails the refinement too.
    pub fn optional_birth_date(&mut self, key: &str) -> Option<Option<String>> {
        let value = match self.field(key)? {
            Value::Null => return Some(None),
            Value::String(value) => value.clone(),
            other => {
                let path = self.path(key);
                self.issues.push(invalid_type("string", path, Some(other)));
                return None;
            }
        };
        if !value.is_empty() && !js_date_not_future(&value) {
            let path = self.path(key);
            self.issues.push(custom(path, "Birth date cannot be in the future"));
        }
        Some(Some(value))
    }

    /// gallery's `isoDatetimeToDate`, an iso datetime with an offset.
    pub fn optional_iso_datetime(&mut self, key: &str) -> Option<String> {
        let value = self.field(key)?;
        let path = self.path(key);
        let message = format!("Invalid input: expected ISO 8601 datetime string, received {}", type_of(Some(value)));
        match value {
            Value::String(text) if DATETIME.is_match(text) => Some(text.clone()),
            Value::String(_) => {
                self.issues.push(invalid_format("datetime", DATETIME_PATTERN, path, message));
                None
            }
            other => {
                let mut issue = invalid_type("string", path, Some(other));
                issue["message"] = message.into();
                self.issues.push(issue);
                None
            }
        }
    }

    /// gallery's required `isoDatetimeToDate`, a missing value is reported like any other type.
    pub fn iso_datetime(&mut self, key: &str) -> String {
        if self.field(key).is_none() {
            let path = self.path(key);
            let mut issue = invalid_type("string", path, None);
            issue["message"] = "Invalid input: expected ISO 8601 datetime string, received undefined".into();
            self.issues.push(issue);
            return String::new();
        }
        self.optional_iso_datetime(key).unwrap_or_default()
    }

    /// gallery's `isoDateToDate`, a `YYYY-MM-DD` calendar date.
    pub fn optional_iso_date(&mut self, key: &str) -> Option<String> {
        let value = self.field(key)?;
        let path = self.path(key);
        let message =
            format!("Invalid input: expected ISO date string (YYYY-MM-DD), received {}", type_of(Some(value)));
        match value {
            Value::String(text) if DATE.is_match(text) => Some(text.clone()),
            Value::String(_) => {
                self.issues.push(invalid_format("date", DATE_PATTERN, path, message));
                None
            }
            other => {
                let mut issue = invalid_type("string", path, Some(other));
                issue["message"] = message.into();
                self.issues.push(issue);
                None
            }
        }
    }

    /// `z.record(z.string(), z.unknown())`.
    pub fn record(&mut self, key: &str) -> Map<String, Value> {
        match self.field(key) {
            Some(Value::Object(map)) => map.clone(),
            other => {
                let path = self.path(key);
                self.issues.push(invalid_type("record", path, other));
                Map::new()
            }
        }
    }

    /// an object `.refine(check, { path })`, reported at a nested path.
    pub fn refine_at(&mut self, segments: &[Value], valid: bool, message: &str) {
        if !valid {
            let path = self.path_to(segments);
            self.issues.push(custom(path, message));
        }
    }

    /// `JsonParsed.pipe(z.array(object)).optional()`: a string is parsed as json first.
    pub fn optional_json_object_list<T>(&mut self, key: &str, item: impl FnMut(&mut Validator) -> T) -> Option<Vec<T>> {
        let value = self.field(key)?.clone();
        let parsed = match value {
            Value::String(text) => match serde_json::from_str::<Value>(&text) {
                Ok(parsed) => parsed,
                Err(_) => {
                    let path = self.path(key);
                    self.issues.push(transform_issue(path, "Invalid input: expected JSON string, received string"));
                    return None;
                }
            },
            other => other,
        };
        let mut map = Map::new();
        map.insert(key.to_string(), parsed);
        let mut nested = Validator { map: &map, issues: Vec::new(), prefix: self.prefix.clone() };
        let result = nested.object_list(key, false, 0, item);
        self.issues.extend(nested.issues);
        result
    }

    /// `z.array(z.uuidv4())`, optional when `optional` is set.
    pub fn uuid_list(&mut self, key: &str, optional: bool) -> Option<Vec<Uuid>> {
        let items = match self.field(key) {
            None if optional => return None,
            Some(Value::Array(items)) => items,
            other => {
                let path = self.path(key);
                self.issues.push(invalid_type("array", path, other));
                return None;
            }
        };
        let mut ids = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            // the path is only needed to report an issue, which valid ids never do.
            if let Value::String(text) = item
                && UUID_V4.is_match(text)
                && let Ok(id) = text.parse()
            {
                ids.push(id);
                continue;
            }
            let path = self.path_to(&[key.into(), index.into()]);
            if let Some(id) = self.uuid_value(Some(item), path) {
                ids.push(id);
            }
        }
        Some(ids)
    }

    /// `z.array(z.uuidv4()).min(min)`. like zod, the minimum still runs after a type error on any value
    /// with a `length`: a string counts its utf-16 units, other objects compare their `length` key.
    pub fn uuid_list_min(&mut self, key: &str, min: usize) -> Option<Vec<Uuid>> {
        let value = self.field(key).cloned();
        let ids = self.uuid_list(key, false);
        let short = match &value {
            Some(Value::Array(items)) => (items.len() < min).then_some("array"),
            Some(Value::String(text)) => (text.encode_utf16().count() < min).then_some("string"),
            Some(Value::Object(object)) => match object.get("length") {
                None | Some(Value::Null) => None,
                Some(length) => (!length.as_f64().is_some_and(|l| l >= min as f64)).then_some("unknown"),
            },
            _ => None,
        };
        if let Some(origin) = short {
            let path = self.path(key);
            self.issues.push(too_small(origin, min, path));
        }
        ids
    }

    /// gallery's `toEmail.optional()`, lowercased.
    pub fn optional_email(&mut self, key: &str) -> Option<String> {
        self.field(key)?;
        Some(self.email(key))
    }

    /// `z.enum(values).nullish()`, the outer option is presence.
    pub fn optional_nullable_enum(&mut self, key: &str, values: &[&str]) -> Option<Option<String>> {
        match self.field(key)? {
            Value::Null => Some(None),
            _ => Some(Some(self.enum_value(key, values))),
        }
    }

    /// `z.string().regex(pinCodeRegex).nullable().optional()`.
    pub fn optional_nullable_pin_code(&mut self, key: &str) -> Option<Option<String>> {
        match self.field(key)? {
            Value::Null => Some(None),
            _ => self.optional_pin_code(key).map(Some),
        }
    }

    /// the whole object being validated, for schemas checked outside this validator.
    pub fn input(&self) -> Value {
        Value::Object(self.map.clone())
    }

    /// issues found by another schema validator, in order.
    pub fn extend_issues(&mut self, issues: impl IntoIterator<Item = Value>) {
        self.issues.extend(issues);
    }

    /// `z.int().min(min).max(max).optional()`.
    pub fn optional_int_range(&mut self, key: &str, min: i64, max: i64) -> Option<i64> {
        let value = self.field(key)?;
        self.int_value(key, value, Some(min), Some(max))
    }

    /// `z.string().trim().optional()`.
    pub fn optional_trimmed_string(&mut self, key: &str) -> Option<String> {
        self.optional_string(key).map(|value| js::trim(&value).to_string())
    }

    /// `boundedTextFilter(z.string().trim()).optional()`, trimmed before the bound.
    pub fn optional_trimmed_bounded_text(&mut self, key: &str) -> Option<String> {
        let value = self.optional_trimmed_string(key)?;
        if value.chars().count() > 200 {
            self.issues.push(custom(self.path(key), "Filter must be at most 200 characters"));
        }
        Some(value)
    }

    /// `z.string().min(min).optional()`.
    pub fn optional_string_min(&mut self, key: &str, min: usize) -> Option<String> {
        let value = self.optional_string(key)?;
        if value.encode_utf16().count() < min {
            self.issues.push(too_small("string", min, self.path(key)));
        }
        Some(value)
    }

    /// `z.array(z.string().regex(pattern)).optional()`, a body array without preprocessing.
    pub fn optional_regex_list(&mut self, key: &str, regex: &Regex, pattern: &str) -> Option<Vec<String>> {
        match self.field(key)? {
            Value::Array(_) => self.optional_regex_array(key, regex, pattern),
            other => {
                self.issues.push(invalid_type("array", self.path(key), Some(other)));
                None
            }
        }
    }

    /// `z.array(z.uuidv4()).nullish()`, the outer option is presence.
    pub fn optional_nullable_uuid_list(&mut self, key: &str) -> Option<Option<Vec<Uuid>>> {
        match self.field(key)? {
            Value::Null => Some(None),
            _ => self.uuid_list(key, true).map(Some),
        }
    }

    /// a nested object schema, validated with paths below `key`.
    pub fn object<T>(&mut self, key: &str, item: impl FnOnce(&mut Validator) -> T) -> Option<T> {
        let prefix = match self.path(key) {
            Value::Array(segments) => segments,
            _ => unreachable!(),
        };
        match self.field(key) {
            Some(Value::Object(map)) => {
                let mut nested = Validator { map, issues: Vec::new(), prefix };
                let result = item(&mut nested);
                self.issues.extend(nested.issues);
                Some(result)
            }
            other => {
                self.issues.push(invalid_type("object", Value::Array(prefix), other));
                None
            }
        }
    }

    /// `z.array(...).max(max)`, checked once the items were read.
    /// `.min(n)` on an array, checked once its items are.
    pub fn refine_min_items(&mut self, key: &str, min: usize) {
        if let Some(Value::Array(items)) = self.field(key)
            && items.len() < min
        {
            let path = self.path(key);
            self.issues.push(json!({
                "origin": "array",
                "code": "too_small",
                "minimum": min,
                "inclusive": true,
                "path": path,
                "message": format!("Too small: expected array to have >={min} items")}));
        }
    }

    pub fn refine_max_items(&mut self, key: &str, max: usize) {
        if let Some(Value::Array(items)) = self.field(key)
            && items.len() > max
        {
            let path = self.path(key);
            self.issues.push(json!({
                "origin": "array",
                "code": "too_big",
                "maximum": max,
                "inclusive": true,
                "path": path,
                "message": format!("Too big: expected array to have <={max} items")}));
        }
    }

    pub fn object_list<T>(
        &mut self,
        key: &str,
        optional: bool,
        min: usize,
        mut item: impl FnMut(&mut Validator) -> T,
    ) -> Option<Vec<T>> {
        let items = match self.field(key) {
            None if optional => return None,
            Some(Value::Array(items)) => items,
            other => {
                let path = self.path(key);
                self.issues.push(invalid_type("array", path, other));
                return None;
            }
        };

        let mut result = Vec::with_capacity(items.len());
        for (index, value) in items.iter().enumerate() {
            let prefix = match self.path_to(&[key.into(), index.into()]) {
                Value::Array(segments) => segments,
                _ => unreachable!(),
            };
            match value {
                Value::Object(map) => {
                    let mut nested = Validator { map, issues: Vec::new(), prefix };
                    result.push(item(&mut nested));
                    self.issues.extend(nested.issues);
                }
                other => self.issues.push(invalid_type("object", Value::Array(prefix), Some(other))),
            }
        }
        if items.len() < min {
            let path = self.path(key);
            self.issues.push(too_small("array", min, path));
        }
        Some(result)
    }
}

/// validates a query string, keys gallery does not declare are dropped like zod does.
pub fn parse_query<T: Dto>(query: &Map<String, Value>) -> Result<T, ApiError> {
    let mut validator = Validator { map: query, issues: Vec::new(), prefix: Vec::new() };
    let dto = T::validate(&mut validator);
    if validator.issues.is_empty() { Ok(dto) } else { Err(failed(validator.issues)) }
}

/// a request payload schema, fields are read in the order gallery declares them.
pub trait Dto: Sized {
    fn validate(v: &mut Validator) -> Self;
}

/// validates `input`, `None` standing for an absent body like javascript `undefined`.
pub fn parse<T: Dto>(input: Option<&Value>) -> Result<T, ApiError> {
    let Some(Value::Object(map)) = input else {
        return Err(failed(vec![invalid_type("object", json!([]), input)]));
    };

    let mut validator = Validator { map, issues: Vec::new(), prefix: Vec::new() };
    let dto = T::validate(&mut validator);

    if validator.issues.is_empty() { Ok(dto) } else { Err(failed(validator.issues)) }
}

/// validates a `:id` path parameter like gallery's `UUIDParamDto`.
pub fn uuid_param(value: &str) -> Result<uuid::Uuid, ApiError> {
    if UUID_V4.is_match(value)
        && let Ok(id) = value.parse()
    {
        return Ok(id);
    }

    Err(failed(vec![invalid_format("uuid", UUID_V4_PATTERN, json!(["id"]), "Invalid UUID".into())]))
}

/// whether javascript's `new Date(value)` is a valid date no later than now, for the date only and
/// date time forms `Date.parse` guarantees.
fn js_date_not_future(value: &str) -> bool {
    static DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{4})(?:-(\d{2})(?:-(\d{2}))?)?$").unwrap());
    let now = jiff::Timestamp::now();
    if let Some(captures) = DATE.captures(value) {
        let number = |i: usize, default: i16| captures.get(i).map_or(Some(default), |m| m.as_str().parse().ok());
        let (Some(year), Some(month), Some(day)) = (number(1, 1), number(2, 1), number(3, 1)) else {
            return false;
        };
        // date only forms are utc midnight.
        return jiff::civil::Date::new(year, month as i8, day as i8)
            .and_then(|date| date.to_zoned(jiff::tz::TimeZone::UTC))
            .is_ok_and(|date| date.timestamp() <= now);
    }
    value.parse::<jiff::Timestamp>().is_ok_and(|t| t <= now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_matchers_agree_with_zod_patterns() {
        let patterns = [
            (
                &UUID_ANY,
                r"^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[1-8][0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}|00000000-0000-0000-0000-000000000000|ffffffff-ffff-ffff-ffff-ffffffffffff)$",
            ),
            (&UUID_V4, r"^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-4[0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12})$"),
            (&UUID_V7, r"^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-7[0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12})$"),
        ];
        let base = "0b2c4d6e-8f10-4a12-9b14-16c18d20e222";
        let mut inputs: Vec<String> = vec![
            base.into(),
            base.to_uppercase(),
            "00000000-0000-0000-0000-000000000000".into(),
            "ffffffff-ffff-ffff-ffff-ffffffffffff".into(),
            "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF".into(),
            String::new(),
            format!("{base}\n"),
            format!(" {base}"),
            "é".repeat(36),
        ];
        // every character of the alphabet at every position of the base uuid.
        for i in 0..36 {
            for c in "0123456789abcdefABCDEFgG-xZ7 é".chars() {
                let mut chars: Vec<char> = base.chars().collect();
                chars[i] = c;
                inputs.push(chars.into_iter().collect());
            }
        }
        for (matcher, pattern) in patterns {
            let regex = Regex::new(pattern).unwrap();
            for input in &inputs {
                assert_eq!(matcher.is_match(input), regex.is_match(input), "{pattern} on {input:?}");
            }
        }
    }

    struct Login {
        email: String,
        password: String,
    }

    impl Dto for Login {
        fn validate(v: &mut Validator) -> Self {
            Self { email: v.email("email"), password: v.string("password") }
        }
    }

    fn issues<T: Dto>(input: Option<Value>) -> Value {
        match parse::<T>(input.as_ref()) {
            Ok(_) => Value::Null,
            Err(error) => error.errors.unwrap(),
        }
    }

    #[test]
    fn reports_zod_issues() {
        assert_eq!(
            issues::<Login>(None).to_string(),
            r#"[{"expected":"object","code":"invalid_type","path":[],"message":"Invalid input: expected object, received undefined"}]"#
        );
        assert_eq!(
            issues::<Login>(Some(json!({ "email": 5, "password": true }))).to_string(),
            r#"[{"expected":"string","code":"invalid_type","path":["email"],"message":"Invalid input: expected email, received number"},{"expected":"string","code":"invalid_type","path":["password"],"message":"Invalid input: expected string, received boolean"}]"#
        );

        let parsed = parse::<Login>(Some(&json!({ "email": "Me@Example.com", "password": "x" }))).unwrap();
        assert_eq!((parsed.email.as_str(), parsed.password.as_str()), ("me@example.com", "x"));
    }

    #[test]
    fn validates_uuid_params() {
        assert!(uuid_param("0712d619-0404-4c9b-917d-342e07845f22").is_ok());
        let error = uuid_param("nope").unwrap_err();
        assert_eq!(error.errors.unwrap()[0]["message"], "Invalid UUID");
    }
}
