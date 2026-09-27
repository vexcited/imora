//! the lodash helpers gallery stores its config and preferences with, dotted paths included.

use serde_json::{Map, Value};

/// gallery's `getKeysDeep`: the dotted paths of every leaf, arrays count as leaves and so do
/// empty objects when `empty_objects_as_leaves` is set.
pub fn keys_deep(target: &Value, empty_objects_as_leaves: bool) -> Vec<String> {
    let mut out = Vec::new();
    collect(target, &mut Vec::new(), empty_objects_as_leaves, &mut out);
    out
}

fn collect(target: &Value, path: &mut Vec<String>, empty_leaves: bool, out: &mut Vec<String>) {
    let Value::Object(map) = target else { return };
    for (key, value) in map {
        path.push(key.clone());
        match value {
            Value::Object(inner) if empty_leaves && inner.is_empty() => out.push(path.join(".")),
            Value::Object(_) => collect(value, path, empty_leaves, out),
            _ => out.push(path.join(".")),
        }
        path.pop();
    }
}

/// `_.get(object, "a.b.c")`.
pub fn get<'a>(target: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(target, |value, key| match value {
        Value::Object(map) => map.get(key),
        Value::Array(items) => key.parse::<usize>().ok().and_then(|i| items.get(i)),
        _ => None,
    })
}

/// `_.set(object, "a.b.c", value)`, replacing anything in the way with objects.
pub fn set(target: &mut Value, path: &str, value: Value) {
    let keys: Vec<&str> = path.split('.').collect();
    let mut current = target;
    for key in &keys[..keys.len() - 1] {
        if !current.is_object() {
            *current = Value::Object(Map::new());
        }
        current = current.as_object_mut().unwrap().entry((*key).to_string()).or_insert(Value::Object(Map::new()));
        if !current.is_object() && !current.is_array() {
            *current = Value::Object(Map::new());
        }
    }
    if let Value::Array(items) = current {
        if let Ok(index) = keys[keys.len() - 1].parse::<usize>() {
            if index >= items.len() {
                items.resize(index + 1, Value::Null);
            }
            items[index] = value;
        }
        return;
    }
    if !current.is_object() {
        *current = Value::Object(Map::new());
    }
    current.as_object_mut().unwrap().insert(keys[keys.len() - 1].to_string(), value);
}

/// `_.isEqual`, numbers compared by value.
pub fn is_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| is_equal(a, b)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(key, value)| y.get(key).is_some_and(|other| is_equal(value, other)))
        }
        _ => a == b,
    }
}

/// the part of `value` that differs from `defaults`, what gallery stores for the config and
/// preferences. empty values and values equal to their default are left out.
pub fn difference(value: &Value, defaults: &Value, empty_objects_as_leaves: bool) -> Value {
    let mut partial = Value::Object(Map::new());
    for path in keys_deep(defaults, empty_objects_as_leaves) {
        let Some(new) = get(value, &path) else { continue };
        if new.is_null() || new.as_str() == Some("") {
            continue;
        }
        if get(defaults, &path).is_some_and(|old| is_equal(old, new)) {
            continue;
        }
        set(&mut partial, &path, new.clone());
    }
    partial
}

/// `defaults` with every leaf of `partial` written over it.
pub fn merge(defaults: &Value, partial: &Value) -> Value {
    let mut merged = defaults.clone();
    for path in keys_deep(partial, false) {
        if let Some(value) = get(partial, &path) {
            set(&mut merged, &path, value.clone());
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn stores_only_what_differs() {
        let defaults = json!({ "a": { "b": 1, "c": [1, 2] }, "d": {}, "e": "x" });
        let value = json!({ "a": { "b": 1.0, "c": [1, 3] }, "d": { "k": true }, "e": "" });
        assert_eq!(difference(&value, &defaults, true), json!({ "a": { "c": [1, 3] }, "d": { "k": true } }));
        assert_eq!(merge(&defaults, &json!({ "d": { "k": false } }))["d"], json!({ "k": false }));
    }
}
