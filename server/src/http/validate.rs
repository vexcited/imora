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
