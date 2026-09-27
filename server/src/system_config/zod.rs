//! runs gallery's admin config schema, dumped from its compiled zod by
//! `dev/gallery-config-schema.mjs`, and answers like zod v4: the parsed output in
//! schema order with defaults filled in, or the issues in the order zod reports them.

use serde_json::{Map, Number, Value, json};

use super::cron;
use crate::http::validate::js_number;

const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
const FLOAT32_MAX: f64 = 3.402_823_466_385_288_6e38;

struct Issue {
    value: Value,
    /// type and option issues stop the refinements of the schemas around them.
    blocking: bool,
}

#[derive(Default)]
pub struct Parser {
    issues: Vec<Issue>,
}

/// `typeof`, what gallery's custom messages print.
fn type_of(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null | Value::Array(_) | Value::Object(_)) => "object",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
    }
}

/// the type name zod's default messages print.
fn type_name(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
    }
}

/// a number the way javascript prints it, integers without a fraction.
pub fn js_value(number: f64) -> Value {
    if number.fract() == 0.0 && number.abs() < 1e21 {
        Value::from(number as i64)
    } else {
        Number::from_f64(number).map_or(Value::Null, Value::Number)
    }
}

fn js_display(number: &Value) -> String {
    match number.as_f64() {
        Some(n) if n.fract() == 0.0 && n.abs() < 1e21 => format!("{}", n as i64),
        Some(n) => format!("{n}"),
        None => number.to_string(),
    }
}

/// `Number(value)` for the json values a body can hold.
fn js_number_of(value: Option<&Value>) -> f64 {
    match value {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => js_number(s),
        Some(Value::Array(items)) => match items.as_slice() {
            [] => 0.0,
            [single] if !single.is_object() => js_number_of(Some(single)),
            _ => f64::NAN,
        },
        Some(Value::Object(_)) => f64::NAN,
    }
}

impl Parser {
    fn push(&mut self, blocking: bool, value: Value) {
        self.issues.push(Issue { value, blocking });
    }

    fn invalid_type(&mut self, expected: &str, input: Option<&Value>, path: &[Value], message: Option<&str>) {
        let message = match message {
            Some(template) => template.replace("<type>", type_of(input)),
            None => format!("Invalid input: expected {expected}, received {}", type_name(input)),
        };
        self.push(true, json!({ "expected": expected, "code": "invalid_type", "path": path, "message": message }));
    }

    pub fn into_issues(self) -> Vec<Value> {
        self.issues.into_iter().map(|issue| issue.value).collect()
    }

    pub fn has_issues(&self) -> bool {
        !self.issues.is_empty()
    }

    /// parses `input` against `node`, `None` in and out standing for `undefined`.
    pub fn parse(&mut self, node: &Value, input: Option<&Value>, path: &[Value]) -> Option<Value> {
        match node["type"].as_str().unwrap_or_default() {
            "object" => self.object(node, input, path),
            "string" => self.string(node, input, path),
            "number" => self.number(node, input, path),
            "boolean" => match input {
                Some(Value::Bool(b)) => Some(Value::Bool(*b)),
                other => {
                    self.invalid_type("boolean", other, path, None);
                    None
                }
            },
            "enum" => {
                let values = node["values"].as_array().cloned().unwrap_or_default();
                let found = input.filter(|value| values.iter().any(|v| same(v, value)));
                if found.is_none() {
                    let options: Vec<String> =
                        values.iter().map(|v| if v.is_string() { v.to_string() } else { js_display(v) }).collect();
                    let message = format!("Invalid option: expected one of {}", options.join("|"));
                    self.push(
                        true,
                        json!({ "code": "invalid_value", "values": values, "path": path, "message": message }),
                    );
                }
                found.cloned()
            }
            "array" => self.array(node, input, path),
            "record" => match input {
                Some(Value::Object(map)) => {
                    let mut out = Map::new();
                    for (key, value) in map {
                        let child = [path, &[Value::from(key.as_str())]].concat();
                        if let Some(parsed) = self.parse(&node["value"], Some(value), &child) {
                            out.insert(key.clone(), parsed);
                        }
                    }
                    Some(Value::Object(out))
                }
                other => {
                    self.invalid_type("record", other, path, None);
                    None
                }
            },
            "nullable" => match input {
                Some(Value::Null) => Some(Value::Null),
                other => self.parse(&node["inner"], other, path),
            },
            "optional" => input.and_then(|value| self.parse(&node["inner"], Some(value), path)),
            "default" => match input {
                None => Some(node["default"].clone()),
                other => self.parse(&node["inner"], other, path),
            },
            "nonoptional" => self.parse(&node["inner"], input, path),
            "pipe" => {
                let before = self.issues.len();
                let middle = self.parse(&node["in"], input, path);
                if self.issues[before..].iter().any(|issue| issue.blocking) {
                    return None;
                }
                self.parse(&node["out"], middle.as_ref(), path)
            }
            // `configBool`: the strings "true" and "false" become booleans, anything else passes.
            "transform" => match input {
                Some(Value::String(s)) if s == "true" => Some(Value::Bool(true)),
                Some(Value::String(s)) if s == "false" => Some(Value::Bool(false)),
                other => other.cloned(),
            },
            other => {
                tracing::error!("unsupported config schema node {other}");
                input.cloned()
            }
        }
    }

    fn object(&mut self, node: &Value, input: Option<&Value>, path: &[Value]) -> Option<Value> {
        let Some(Value::Object(map)) = input else {
            self.invalid_type("object", input, path, None);
            return None;
        };
        let mut out = Map::new();
        for (key, child) in node["shape"].as_object().into_iter().flatten() {
            let child_path = [path, &[Value::from(key.as_str())]].concat();
            if let Some(value) = self.parse(child, map.get(key), &child_path) {
                out.insert(key.clone(), value);
            }
        }
        Some(Value::Object(out))
    }

    fn string(&mut self, node: &Value, input: Option<&Value>, path: &[Value]) -> Option<Value> {
        let message = node["message"].as_str();
        let Some(Value::String(text)) = input else {
            self.invalid_type("string", input, path, message);
            return None;
        };
        match node["format"].as_str() {
            Some("url") if !is_url(text) => {
                self.push(
                    false,
                    json!({ "code": "invalid_format", "format": "url", "path": path, "message": "Invalid URL" }),
                );
            }
            Some("time") => {
                let valid = regex::Regex::new(r"^(?:[01]\d|2[0-3]):[0-5]\d$").unwrap().is_match(text);
                if !valid {
                    self.push(
                        false,
                        json!({
                            "origin": "string",
                            "code": "invalid_format",
                            "format": "time",
                            "pattern": node["pattern"],
                            "path": path,
                            "message": message.unwrap_or_default().replace("<type>", "string"),
                        }),
                    );
                }
            }
            _ => {}
        }
        for check in node["checks"].as_array().into_iter().flatten() {
            match (check["check"].as_str(), check["kind"].as_str()) {
                (Some("min_length"), _) => {
                    let minimum = check["minimum"].as_u64().unwrap_or(0);
                    if (text.encode_utf16().count() as u64) < minimum {
                        self.push(
                            false,
                            json!({
                                "origin": "string",
                                "code": "too_small",
                                "minimum": minimum,
                                "inclusive": true,
                                "path": path,
                                "message": format!("Too small: expected string to have >={minimum} characters"),
                            }),
                        );
                    }
                }
                (Some("custom"), Some("empty_or_url")) => {
                    if !text.is_empty() && !is_url(text) {
                        self.push(false, json!({ "code": "custom", "path": path, "message": check["message"] }));
                    }
                }
                (Some("custom"), Some("cron")) => {
                    if let Err(error) = cron::validate(text) {
                        let message = format!("Invalid cron expression. {error}");
                        self.push(false, json!({ "code": "custom", "message": message, "path": path }));
                    }
                }
                _ => {}
            }
        }
        Some(Value::String(text.clone()))
    }

    fn number(&mut self, node: &Value, input: Option<&Value>, path: &[Value]) -> Option<Value> {
        let number = if node["coerce"] == true {
            js_number_of(input)
        } else {
            match input {
                Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
                other => {
                    self.invalid_type("number", other, path, None);
                    return None;
                }
            }
        };
        if number.is_nan() || number.is_infinite() {
            let received = if number.is_nan() { "NaN" } else { "Infinity" };
            let shown = if number.is_nan() { "NaN" } else { "number" };
            self.push(
                true,
                json!({
                    "expected": "number",
                    "code": "invalid_type",
                    "received": received,
                    "path": path,
                    "message": format!("Invalid input: expected number, received {shown}"),
                }),
            );
            return None;
        }

        let format = node["format"].as_str();
        if let Some(format) = format {
            self.number_format(format, number, path);
        }
        for check in node["checks"].as_array().into_iter().flatten() {
            let value = &check["value"];
            let limit = value.as_f64().unwrap_or(0.0);
            match check["check"].as_str() {
                Some("number_format") if format.is_none() => {
                    self.number_format(check["format"].as_str().unwrap_or_default(), number, path)
                }
                Some("greater_than") if number < limit => self.push(
                    false,
                    json!({
                        "origin": "number",
                        "code": "too_small",
                        "minimum": value,
                        "inclusive": true,
                        "path": path,
                        "message": format!("Too small: expected number to be >={}", js_display(value)),
                    }),
                ),
                Some("less_than") if number > limit => self.push(
                    false,
                    json!({
                        "origin": "number",
                        "code": "too_big",
                        "maximum": value,
                        "inclusive": true,
                        "path": path,
                        "message": format!("Too big: expected number to be <={}", js_display(value)),
                    }),
                ),
                _ => {}
            }
        }
        Some(js_value(number))
    }

    fn number_format(&mut self, format: &str, number: f64, path: &[Value]) {
        match format {
            "safeint" if number.fract() != 0.0 => self.push(
                false,
                json!({
                    "expected": "int",
                    "format": "safeint",
                    "code": "invalid_type",
                    "path": path,
                    "message": "Invalid input: expected int, received number",
                }),
            ),
            "safeint" if number > MAX_SAFE_INTEGER => self.push(
                false,
                json!({
                    "code": "too_big",
                    "maximum": MAX_SAFE_INTEGER as i64,
                    "note": "Integers must be within the safe integer range.",
                    "origin": "int",
                    "inclusive": true,
                    "path": path,
                    "message": "Too big: expected int to be <=9007199254740991",
                }),
            ),
            "safeint" if number < -MAX_SAFE_INTEGER => self.push(
                false,
                json!({
                    "code": "too_small",
                    "minimum": -(MAX_SAFE_INTEGER as i64),
                    "note": "Integers must be within the safe integer range.",
                    "origin": "int",
                    "inclusive": true,
                    "path": path,
                    "message": "Too small: expected int to be >=-9007199254740991",
                }),
            ),
            "float32" if number > FLOAT32_MAX => self.push(
                false,
                json!({
                    "origin": "number",
                    "code": "too_big",
                    "maximum": FLOAT32_MAX,
                    "inclusive": true,
                    "path": path,
                    "message": "Too big: expected number to be <=3.4028234663852886e+38",
                }),
            ),
            "float32" if number < -FLOAT32_MAX => self.push(
                false,
                json!({
                    "origin": "number",
                    "code": "too_small",
                    "minimum": -FLOAT32_MAX,
                    "inclusive": true,
                    "path": path,
                    "message": "Too small: expected number to be >=-3.4028234663852886e+38",
                }),
            ),
            _ => {}
        }
    }

    fn array(&mut self, node: &Value, input: Option<&Value>, path: &[Value]) -> Option<Value> {
        let Some(Value::Array(items)) = input else {
            self.invalid_type("array", input, path, None);
            return None;
        };
        let before = self.issues.len();
        let mut out = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let child = [path, &[Value::from(index)]].concat();
            if let Some(value) = self.parse(&node["element"], Some(item), &child) {
                out.push(value);
            }
        }
        let blocked = self.issues[before..].iter().any(|issue| issue.blocking);
        for check in node["checks"].as_array().into_iter().flatten() {
            match (check["check"].as_str(), check["kind"].as_str()) {
                (Some("min_length"), _) => {
                    let minimum = check["minimum"].as_u64().unwrap_or(0);
                    if (items.len() as u64) < minimum {
                        self.push(
                            false,
                            json!({
                                "origin": "array",
                                "code": "too_small",
                                "minimum": minimum,
                                "inclusive": true,
                                "path": path,
                                "message": format!("Too small: expected array to have >={minimum} items"),
                            }),
                        );
                    }
                }
                (Some("custom"), Some("unique_names")) if !blocked => {
                    let mut names: Vec<&Value> = out.iter().map(|item| &item["name"]).collect();
                    let count = names.len();
                    names.sort_by_key(|name| name.to_string());
                    names.dedup();
                    if names.len() != count {
                        self.push(false, json!({ "code": "custom", "path": path, "message": check["message"] }));
                    }
                }
                _ => {}
            }
        }
        Some(Value::Array(out))
    }
}

/// strict equality of two json values, numbers compared by value.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

/// zod's `z.url()`: whatever the whatwg url parser accepts.
pub fn is_url(text: &str) -> bool {
    url::Url::parse(text).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(node: Value, input: Value) -> (Option<Value>, Vec<Value>) {
        let mut parser = Parser::default();
        let out = parser.parse(&node, Some(&input), &[]);
        (out, parser.into_issues())
    }

    #[test]
    fn coerces_like_javascript_number() {
        let node = json!({ "type": "number", "coerce": true, "checks": [
            { "check": "number_format", "format": "safeint" },
            { "check": "greater_than", "value": 0, "inclusive": true },
            { "check": "less_than", "value": 51, "inclusive": true }
        ]});
        assert_eq!(run(node.clone(), json!(" 7 ")).0, Some(json!(7)));
        assert_eq!(run(node.clone(), json!(true)).0, Some(json!(1)));
        assert_eq!(run(node.clone(), json!([])).0, Some(json!(0)));
        let (_, issues) = run(node.clone(), json!({}));
        assert_eq!(issues[0]["received"], "NaN");
        let (_, issues) = run(node, json!(-1.5));
        assert_eq!(issues.len(), 2, "the int format does not stop the minimum check");
    }

    #[test]
    fn prints_numeric_enum_options_without_quotes() {
        let (_, issues) = run(json!({ "type": "enum", "values": [480, 720] }), json!("480"));
        assert_eq!(issues[0]["message"], "Invalid option: expected one of 480|720");
        let (_, issues) = run(json!({ "type": "enum", "values": ["a", "b"] }), json!(1));
        assert_eq!(issues[0]["message"], "Invalid option: expected one of \"a\"|\"b\"");
    }

    #[test]
    fn config_bool_accepts_the_two_strings_only() {
        let node = json!({ "type": "nonoptional", "inner": { "type": "pipe",
            "in": { "type": "transform", "kind": "stringbool" }, "out": { "type": "boolean" } } });
        assert_eq!(run(node.clone(), json!("true")).0, Some(json!(true)));
        assert_eq!(run(node, json!("TRUE")).1[0]["message"], "Invalid input: expected boolean, received string");
    }
}
