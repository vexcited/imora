//! gallery's structured search `filter`, validated like its zod schema so a bad tree fails with
//! the same issues. a valid tree is then refused, the fork never runs the structured search.

use serde_json::{Value, json};

use crate::http::validate::{invalid_datetime, invalid_type_issue, too_small_issue, uuid_issue};

const ASSET_TYPES: [&str; 4] = ["IMAGE", "VIDEO", "AUDIO", "OTHER"];
const VISIBILITIES: [&str; 4] = ["archive", "timeline", "hidden", "locked"];

/// an issue and whether it aborts the refinements of the objects around it.
pub struct Issue {
    pub value: Value,
    pub aborts: bool,
}

#[derive(Clone, Copy)]
enum Scalar {
    Uuid,
    Text,
    Text1,
    Number,
    Date,
    Bool,
    Enum(&'static [&'static str]),
}

#[derive(Clone, Copy)]
enum Field {
    Scalar(Scalar, bool),
    List(Scalar),
}

use Field::{List, Scalar as One};
use Scalar::*;

/// a `nonEmptyPartial` filter object, or a plain one whose fields are all required.
struct Shape {
    fields: &'static [(&'static str, Field)],
    non_empty: bool,
}

const ID: Shape = Shape { fields: &[("eq", One(Uuid, false)), ("ne", One(Uuid, false))], non_empty: true };
const ID_NULLABLE: Shape = Shape { fields: &[("eq", One(Uuid, true)), ("ne", One(Uuid, true))], non_empty: true };
const IDS: Shape = Shape { fields: &[("any", List(Uuid)), ("all", List(Uuid)), ("none", List(Uuid))], non_empty: true };
const STRING: Shape = Shape {
    fields: &[("eq", One(Text, false)), ("ne", One(Text, false)), ("in", List(Text)), ("notIn", List(Text))],
    non_empty: true,
};
const STRING_NULLABLE: Shape = Shape {
    fields: &[("eq", One(Text, true)), ("ne", One(Text, true)), ("in", List(Text)), ("notIn", List(Text))],
    non_empty: true,
};
const STRING_PATTERN: Shape = Shape {
    fields: &[
        ("eq", One(Text, true)),
        ("ne", One(Text, true)),
        ("in", List(Text)),
        ("notIn", List(Text)),
        ("like", One(Text1, false)),
        ("notLike", One(Text1, false)),
        ("startsWith", One(Text1, false)),
        ("endsWith", One(Text1, false)),
    ],
    non_empty: true,
};
const NUMBER: Shape = Shape {
    fields: &[
        ("eq", One(Number, false)),
        ("ne", One(Number, false)),
        ("lt", One(Number, false)),
        ("lte", One(Number, false)),
        ("gt", One(Number, false)),
        ("gte", One(Number, false)),
        ("in", List(Number)),
        ("notIn", List(Number)),
    ],
    non_empty: true,
};
const NUMBER_NULLABLE: Shape = Shape {
    fields: &[
        ("eq", One(Number, true)),
        ("ne", One(Number, true)),
        ("lt", One(Number, false)),
        ("lte", One(Number, false)),
        ("gt", One(Number, false)),
        ("gte", One(Number, false)),
        ("in", List(Number)),
        ("notIn", List(Number)),
    ],
    non_empty: true,
};
const DATE: Shape = Shape {
    fields: &[
        ("eq", One(Date, false)),
        ("ne", One(Date, false)),
        ("gt", One(Date, false)),
        ("gte", One(Date, false)),
        ("lt", One(Date, false)),
        ("lte", One(Date, false)),
    ],
    non_empty: true,
};
const DATE_NULLABLE: Shape = Shape {
    fields: &[
        ("eq", One(Date, true)),
        ("ne", One(Date, true)),
        ("gt", One(Date, false)),
        ("gte", One(Date, false)),
        ("lt", One(Date, false)),
        ("lte", One(Date, false)),
    ],
    non_empty: true,
};
const TYPE: Shape = Shape {
    fields: &[
        ("eq", One(Enum(&ASSET_TYPES), false)),
        ("ne", One(Enum(&ASSET_TYPES), false)),
        ("in", List(Enum(&ASSET_TYPES))),
        ("notIn", List(Enum(&ASSET_TYPES))),
    ],
    non_empty: true,
};
const VISIBILITY: Shape = Shape {
    fields: &[
        ("eq", One(Enum(&VISIBILITIES), false)),
        ("ne", One(Enum(&VISIBILITIES), false)),
        ("in", List(Enum(&VISIBILITIES))),
        ("notIn", List(Enum(&VISIBILITIES))),
    ],
    non_empty: true,
};
/// `BoolFilter` and `StringSimilarityFilter` are plain objects with a required field.
const BOOL: Shape = Shape { fields: &[("eq", One(Bool, false))], non_empty: false };
const SIMILARITY: Shape = Shape { fields: &[("matches", One(Text1, false))], non_empty: false };

/// `searchFilterBranchShape`, in declaration order.
const BRANCH: [(&str, &Shape); 31] = [
    ("id", &ID),
    ("libraryId", &ID_NULLABLE),
    ("type", &TYPE),
    ("visibility", &VISIBILITY),
    ("isFavorite", &BOOL),
    ("isMotion", &BOOL),
    ("isOffline", &BOOL),
    ("isEncoded", &BOOL),
    ("hasAlbums", &BOOL),
    ("hasPeople", &BOOL),
    ("hasTags", &BOOL),
    ("city", &STRING_NULLABLE),
    ("state", &STRING_NULLABLE),
    ("country", &STRING_NULLABLE),
    ("make", &STRING_NULLABLE),
    ("model", &STRING_NULLABLE),
    ("lensModel", &STRING_NULLABLE),
    ("description", &STRING_PATTERN),
    ("originalFileName", &STRING_PATTERN),
    ("originalPath", &STRING_PATTERN),
    ("ocr", &SIMILARITY),
    ("rating", &NUMBER_NULLABLE),
    ("fileSizeInBytes", &NUMBER),
    ("takenAt", &DATE),
    ("createdAt", &DATE),
    ("updatedAt", &DATE),
    ("trashedAt", &DATE_NULLABLE),
    ("personIds", &IDS),
    ("tagIds", &IDS),
    ("albumIds", &IDS),
    ("checksum", &STRING),
];
const ENCODED_VIDEO_PATH: (&str, &Shape) = ("encodedVideoPath", &STRING);

fn with_path(path: &[Value], key: impl Into<Value>) -> Vec<Value> {
    let mut path = path.to_vec();
    path.push(key.into());
    path
}

fn push(issues: &mut Vec<Issue>, value: Value, aborts: bool) {
    issues.push(Issue { value, aborts });
}

fn scalar(issues: &mut Vec<Issue>, kind: Scalar, value: &Value, path: Vec<Value>) {
    let path_value = Value::Array(path);
    match (kind, value) {
        (Uuid, Value::String(text)) => {
            if !crate::http::validate::is_uuid_v4(text) {
                push(issues, uuid_issue(path_value), false);
            }
        }
        (Text, Value::String(_)) | (Number, Value::Number(_)) | (Bool, Value::Bool(_)) => {}
        (Text1, Value::String(text)) => {
            if text.encode_utf16().count() < 1 {
                push(issues, too_small_issue("string", 1, path_value), false);
            }
        }
        (Date, value) => {
            if let Some(issue) = invalid_datetime(value, path_value) {
                let aborts = issue["code"] == "invalid_type";
                push(issues, issue, aborts);
            }
        }
        (Enum(values), Value::String(text)) if values.contains(&text.as_str()) => {}
        (Enum(values), _) => {
            let options = values.iter().map(|v| format!("\"{v}\"")).collect::<Vec<_>>().join("|");
            let issue = json!({
                "code": "invalid_value",
                "values": values,
                "path": path_value,
                "message": format!("Invalid option: expected one of {options}"),
            });
            push(issues, issue, true);
        }
        (Uuid | Text | Text1, other) => push(issues, invalid_type_issue("string", path_value, Some(other)), true),
        (Number, other) => push(issues, invalid_type_issue("number", path_value, Some(other)), true),
        (Bool, other) => push(issues, invalid_type_issue("boolean", path_value, Some(other)), true),
    }
}

fn field(issues: &mut Vec<Issue>, field: Field, value: Option<&Value>, path: Vec<Value>) {
    match field {
        One(kind, nullable) => match value {
            None => {}
            Some(Value::Null) if nullable => {}
            Some(value) => scalar(issues, kind, value, path),
        },
        List(kind) => match value {
            None => {}
            Some(Value::Array(items)) => {
                for (index, item) in items.iter().enumerate() {
                    scalar(issues, kind, item, with_path(&path, index));
                }
                if items.is_empty() {
                    push(issues, too_small_issue("array", 1, Value::Array(path)), false);
                }
            }
            Some(other) => push(issues, invalid_type_issue("array", Value::Array(path), Some(other)), true),
        },
    }
}

/// a filter object like `IdFilter`, its unknown keys are stripped.
fn shape(issues: &mut Vec<Issue>, shape: &Shape, value: &Value, path: Vec<Value>) {
    let Value::Object(map) = value else {
        push(issues, invalid_type_issue("object", Value::Array(path), Some(value)), true);
        return;
    };
    let mut own = Vec::new();
    for (key, kind) in shape.fields {
        let value = map.get(*key);
        // a plain object's fields are required, the partial ones optional.
        if !shape.non_empty && value.is_none() {
            let expected = match kind {
                One(Bool, _) => "boolean",
                _ => "string",
            };
            push(&mut own, invalid_type_issue(expected, Value::Array(with_path(&path, *key)), None), true);
            continue;
        }
        field(&mut own, *kind, value, with_path(&path, *key));
    }
    if shape.non_empty && !own.iter().any(|issue| issue.aborts) {
        let present = shape.fields.iter().any(|(key, _)| map.contains_key(*key));
        if !present {
            let names = shape.fields.iter().map(|(key, _)| *key).collect::<Vec<_>>().join(", ");
            let message = format!("At least one of the following fields is required: {names}");
            push(&mut own, json!({ "code": "custom", "path": path, "message": message }), false);
        }
    }
    issues.extend(own);
}

/// a strict branch object, `or` only allowed at the top.
fn branch(issues: &mut Vec<Issue>, value: &Value, path: Vec<Value>, top: bool) {
    let Value::Object(map) = value else {
        push(issues, invalid_type_issue("object", Value::Array(path), Some(value)), true);
        return;
    };
    let mut own = Vec::new();
    for (key, schema) in BRANCH.iter().chain([&ENCODED_VIDEO_PATH]) {
        if let Some(value) = map.get(*key) {
            shape(&mut own, schema, value, with_path(&path, *key));
        }
    }
    if top && let Some(or) = map.get("or") {
        let or_path = with_path(&path, "or");
        match or {
            Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    branch(&mut own, item, with_path(&or_path, index), false);
                }
                if items.is_empty() {
                    push(&mut own, too_small_issue("array", 1, Value::Array(or_path)), false);
                }
            }
            other => push(&mut own, invalid_type_issue("array", Value::Array(or_path), Some(other)), true),
        }
    }
    let known =
        |key: &str| key == ENCODED_VIDEO_PATH.0 || BRANCH.iter().any(|(k, _)| *k == key) || (top && key == "or");
    let unknown: Vec<&String> = map.keys().filter(|key| !known(key)).collect();
    if !unknown.is_empty() {
        let names = unknown.iter().map(|k| format!("\"{k}\"")).collect::<Vec<_>>().join(", ");
        let message = if unknown.len() == 1 {
            format!("Unrecognized key: {names}")
        } else {
            format!("Unrecognized keys: {names}")
        };
        push(&mut own, json!({ "code": "unrecognized_keys", "keys": unknown, "path": path, "message": message }), true);
    }
    if !top && !own.iter().any(|issue| issue.aborts) {
        let present = map.iter().any(|(key, _)| known(key));
        if !present {
            let message = "At least one filter condition is required";
            push(&mut own, json!({ "code": "custom", "path": path, "message": message }), false);
        }
    }
    issues.extend(own);
}

/// the issues of a `filter` value, in the order zod reports them.
pub fn validate(value: &Value) -> Vec<Issue> {
    let mut issues = Vec::new();
    branch(&mut issues, value, vec!["filter".into()], true);
    issues
}
