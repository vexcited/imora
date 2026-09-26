//! request validation producing the same issues as the zod 4 schemas of gallery,
//! so clients see identical `Validation failed` responses.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::error::ApiError;

const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[\p{L}\p{M}\p{N}.!#$%&'*+/=?^_`{|}~-]+@[\p{L}\p{N}](?:[\p{L}\p{M}\p{N}-]{0,61}[\p{L}\p{M}\p{N}])?(?:\.[\p{L}\p{N}](?:[\p{L}\p{M}\p{N}-]{0,61}[\p{L}\p{M}\p{N}])?)*$").unwrap()
});
const EMAIL_PATTERN: &str = r"/^[\p{L}\p{M}\p{N}.!#$%&'*+/=?^_`{|}~-]+@[\p{L}\p{N}](?:[\p{L}\p{M}\p{N}-]{0,61}[\p{L}\p{M}\p{N}])?(?:\.[\p{L}\p{N}](?:[\p{L}\p{M}\p{N}-]{0,61}[\p{L}\p{M}\p{N}])?)*$/u";

static PIN_CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{6}$").unwrap());
const PIN_CODE_PATTERN: &str = r"/^\d{6}$/";

static UUID_V4: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-4[0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12})$").unwrap()
});
const UUID_V4_PATTERN: &str =
    r"/^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-4[0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12})$/";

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
        "message": format!("Invalid input: expected {expected}, received {}", type_name(value)),
    })
}

fn invalid_format(format: &str, pattern: &str, path: Value, message: String) -> Value {
    json!({
        "origin": "string",
        "code": "invalid_format",
        "format": format,
        "pattern": pattern,
        "path": path,
        "message": message,
    })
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
        "message": message,
    })
}

pub fn failed(issues: Vec<Value>) -> ApiError {
    ApiError::validation(issues)
}

/// validates the object fields of a request payload, in schema order.
pub struct Validator<'a> {
    map: &'a Map<String, Value>,
    issues: Vec<Value>,
}

impl<'a> Validator<'a> {
    fn field(&self, key: &str) -> Option<&'a Value> {
        self.map.get(key)
    }

    fn path(key: &str) -> Value {
        json!([key])
    }

    fn string_value(&mut self, key: &str, optional: bool) -> Option<String> {
        match self.field(key) {
            None if optional => None,
            Some(Value::String(value)) => Some(value.clone()),
            other => {
                self.issues.push(invalid_type("string", Self::path(key), other));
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
            self.issues.push(too_small("string", min, Self::path(key)));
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
                self.issues.push(invalid_format("email", EMAIL_PATTERN, Self::path(key), message));
                String::new()
            }
            other => {
                let mut issue = invalid_type("string", Self::path(key), other);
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
            self.issues.push(invalid_format("regex", PIN_CODE_PATTERN, Self::path(key), message));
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
                self.issues.push(invalid_type("boolean", Self::path(key), other));
                None
            }
        }
    }

    /// `z.int().min(min).optional()`.
    pub fn optional_int_min(&mut self, key: &str, min: i64) -> Option<i64> {
        let value = self.field(key)?;
        let Some(number) = value.as_f64() else {
            self.issues.push(invalid_type("number", Self::path(key), Some(value)));
            return None;
        };

        if number.fract() != 0.0 {
            self.issues.push(json!({
                "expected": "int",
                "format": "safeint",
                "code": "invalid_type",
                "path": Self::path(key),
                "message": "Invalid input: expected int, received number",
            }));
            return None;
        }

        if number > MAX_SAFE_INTEGER {
            self.issues.push(json!({
                "code": "too_big",
                "maximum": MAX_SAFE_INTEGER as i64,
                "note": "Integers must be within the safe integer range.",
                "origin": "int",
                "inclusive": true,
                "path": Self::path(key),
                "message": format!("Too big: expected int to be <={}", MAX_SAFE_INTEGER as i64),
            }));
        } else if number < -MAX_SAFE_INTEGER {
            self.issues.push(json!({
                "code": "too_small",
                "minimum": -(MAX_SAFE_INTEGER as i64),
                "note": "Integers must be within the safe integer range.",
                "origin": "int",
                "inclusive": true,
                "path": Self::path(key),
                "message": format!("Too small: expected int to be >=-{}", MAX_SAFE_INTEGER as i64),
            }));
        }

        // zod keeps checking the minimum after the safe integer range.
        let number = number as i64;
        if number < min {
            self.issues.push(too_small("number", min, Self::path(key)));
        }
        Some(number)
    }

    /// `z.array(z.enum(values)).min(1)`, optional when `optional` is set.
    pub fn enum_array(&mut self, key: &str, values: &[&str], optional: bool) -> Option<Vec<String>> {
        let items = match self.field(key) {
            None if optional => return None,
            Some(Value::Array(items)) => items,
            other => {
                self.issues.push(invalid_type("array", Self::path(key), other));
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
                        "message": format!("Invalid option: expected one of {options}"),
                    }));
                }
            }
        }

        if items.is_empty() {
            self.issues.push(too_small("array", 1, Self::path(key)));
        }
        Some(result)
    }
}

/// javascript `Number(string)`: trimmed, empty is zero, with hex, octal and binary prefixes.
pub fn js_number(input: &str) -> f64 {
    let trimmed = input.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if trimmed.is_empty() {
        return 0.0;
    }

    for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(digits) = trimmed.strip_prefix(prefix) {
            return if !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix)) {
                digits.chars().fold(0.0, |n, c| n * f64::from(radix) + f64::from(c.to_digit(radix).unwrap()))
            } else {
                f64::NAN
            };
        }
    }

    let unsigned = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if unsigned == "Infinity" {
        return if trimmed.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY };
    }

    // rust also accepts `inf` and `nan` spellings, javascript only plain decimals.
    let decimal = unsigned.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
        && unsigned.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '.');
    if decimal { trimmed.parse().unwrap_or(f64::NAN) } else { f64::NAN }
}

fn enum_issue(values: &[&str], path: Value) -> Value {
    let options = values.iter().map(|v| format!("\"{v}\"")).collect::<Vec<_>>().join("|");
    json!({
        "code": "invalid_value",
        "values": values,
        "path": path,
        "message": format!("Invalid option: expected one of {options}"),
    })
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
                self.issues.push(enum_issue(values, Self::path(key)));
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
                    "path": Self::path(key),
                    "message": "Invalid option: expected one of \"true\"|\"false\"",
                }));
                None
            }
            other => {
                self.issues.push(invalid_type("string", Self::path(key), Some(other)));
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

    /// `z.uuidv4().optional()`.
    pub fn optional_uuid(&mut self, key: &str) -> Option<uuid::Uuid> {
        let value = self.field(key)?;
        self.uuid_value(Some(value), Self::path(key))
    }

    /// `z.preprocess(toArray, z.array(z.uuidv4())).optional()`.
    pub fn optional_uuid_array(&mut self, key: &str) -> Option<Vec<uuid::Uuid>> {
        let items = match self.field(key)? {
            Value::Array(items) => items.iter().collect::<Vec<_>>(),
            value => vec![value],
        };
        let ids: Vec<_> =
            items.iter().enumerate().filter_map(|(i, item)| self.uuid_value(Some(item), json!([key, i]))).collect();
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
                    self.issues.push(invalid_format("regex", pattern, json!([key, index]), message));
                }
                other => self.issues.push(invalid_type("string", json!([key, index]), Some(other))),
            }
        }
        (result.len() == items.len()).then_some(result)
    }

    /// `z.preprocess(toArray, z.array(z.string()))`.
    pub fn string_array(&mut self, key: &str) -> Vec<String> {
        match self.field(key) {
            Some(Value::Array(items)) => items.iter().filter_map(|i| i.as_str().map(str::to_string)).collect(),
            Some(Value::String(value)) => vec![value.clone()],
            other => {
                self.issues.push(invalid_type("array", Self::path(key), other));
                Vec::new()
            }
        }
    }

    /// gallery's `boundedTextFilter`, at most 200 code points.
    pub fn optional_bounded_text(&mut self, key: &str) -> Option<String> {
        let value = self.optional_string(key)?;
        if value.chars().count() > 200 {
            self.issues.push(custom(Self::path(key), "Filter must be at most 200 characters"));
        }
        Some(value)
    }

    /// `z.coerce.number().int().min(min).max(max).optional()`.
    pub fn optional_coerced_int(&mut self, key: &str, min: i64, max: i64) -> Option<i64> {
        let value = self.field(key)?;
        // `Number(array)` goes through `String(array)`, which joins the items with commas.
        let text = match value {
            Value::Array(items) => items.iter().map(|i| i.as_str().unwrap_or_default()).collect::<Vec<_>>().join(","),
            other => other.as_str().unwrap_or_default().to_string(),
        };
        let number = js_number(&text);
        let path = Self::path(key);

        if number.is_nan() || number.is_infinite() {
            let received = if number.is_nan() { "NaN" } else { "Infinity" };
            self.issues.push(json!({
                "expected": "number",
                "code": "invalid_type",
                "received": received,
                "path": path,
                "message": format!("Invalid input: expected number, received {}", if number.is_nan() { "NaN" } else { "number" }),
            }));
            return None;
        }

        if number.fract() != 0.0 {
            self.issues.push(json!({
                "expected": "int",
                "format": "safeint",
                "code": "invalid_type",
                "path": path,
                "message": "Invalid input: expected int, received number",
            }));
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
                "message": format!("Too big: expected int to be <={safe}"),
            }));
        } else if number < -MAX_SAFE_INTEGER {
            self.issues.push(json!({
                "code": "too_small",
                "minimum": -safe,
                "note": "Integers must be within the safe integer range.",
                "origin": "int",
                "inclusive": true,
                "path": path,
                "message": format!("Too small: expected int to be >=-{safe}"),
            }));
        }

        if number < min as f64 {
            self.issues.push(too_small("number", min, path));
        } else if number > max as f64 {
            self.issues.push(json!({
                "origin": "number",
                "code": "too_big",
                "maximum": max,
                "inclusive": true,
                "path": path,
                "message": format!("Too big: expected number to be <={max}"),
            }));
        }
        Some(number as i64)
    }

    /// the timeline `bbox` query parameter, `west,south,east,north`.
    pub fn optional_bbox(&mut self, key: &str) -> Option<[f64; 4]> {
        let value = self.optional_string(key)?;
        let parts: Vec<&str> = value.split(',').collect();
        if parts.len() != 4 {
            self.issues.push(transform_issue(
                Self::path(key),
                "bbox must have 4 comma-separated numbers: west,south,east,north",
            ));
            return None;
        }

        let numbers: Vec<f64> = parts.iter().map(|part| js_number(part)).collect();
        if numbers.iter().any(|n| n.is_nan()) {
            self.issues.push(transform_issue(Self::path(key), "bbox parts must be valid numbers"));
            return None;
        }

        let before = self.issues.len();
        for (name, number, limit) in [
            ("west", numbers[0], 180.0),
            ("south", numbers[1], 90.0),
            ("east", numbers[2], 180.0),
            ("north", numbers[3], 90.0),
        ] {
            let path = json!([key, name]);
            if number.is_infinite() {
                self.issues.push(json!({
                    "expected": "number",
                    "code": "invalid_type",
                    "received": "Infinity",
                    "path": path,
                    "message": "Invalid input: expected number, received number",
                }));
            } else if number < -limit {
                self.issues.push(json!({
                    "origin": "number",
                    "code": "too_small",
                    "minimum": -limit as i64,
                    "inclusive": true,
                    "path": path,
                    "message": format!("Too small: expected number to be >=-{limit}"),
                }));
            } else if number > limit {
                self.issues.push(json!({
                    "origin": "number",
                    "code": "too_big",
                    "maximum": limit as i64,
                    "inclusive": true,
                    "path": path,
                    "message": format!("Too big: expected number to be <={limit}"),
                }));
            }
        }

        // zod still runs the refinement when a coordinate is out of range.
        if numbers[3] < numbers[1] {
            self.issues
                .push(custom(json!([key, "north"]), "North latitude must be greater than or equal to south latitude"));
        }
        (self.issues.len() == before).then(|| [numbers[0], numbers[1], numbers[2], numbers[3]])
    }
}

/// validates a query string, keys gallery does not declare are dropped like zod does.
pub fn parse_query<T: Dto>(query: &Map<String, Value>) -> Result<T, ApiError> {
    let mut validator = Validator { map: query, issues: Vec::new() };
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

    let mut validator = Validator { map, issues: Vec::new() };
    let dto = T::validate(&mut validator);

    if validator.issues.is_empty() { Ok(dto) } else { Err(failed(validator.issues)) }
}

/// validates a `:id` path parameter like gallery's `UUIDParamDto`.
pub fn uuid_param(value: &str) -> Result<uuid::Uuid, ApiError> {
    if UUID_V4.is_match(value) {
        if let Ok(id) = value.parse() {
            return Ok(id);
        }
    }

    Err(failed(vec![invalid_format("uuid", UUID_V4_PATTERN, json!(["id"]), "Invalid UUID".into())]))
}

#[cfg(test)]
mod tests {
    use super::*;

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
