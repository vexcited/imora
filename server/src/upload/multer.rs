//! multer 2.2 with gallery's `FileUploadInterceptor` storage: text fields are appended
//! to the body, files go through a filter and are streamed to disk with their sha1.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use axum::{body::Body, http::HeaderMap};
use futures_util::StreamExt;
use serde_json::{Map, Value};
use sha1::{Digest, Sha1};
use tokio::io::AsyncWriteExt;

use super::busboy::{self, Event, Multipart};
use crate::error::ApiError;

/// a file part as gallery's `fileFilter` and storage see it.
pub struct FileInfo {
    pub field: String,
    /// `mapToUploadFile(file).originalName`: the latin1 name read back as utf-8.
    pub original_name: String,
}

pub struct UploadedFile {
    pub original_name: String,
    pub path: PathBuf,
    pub size: u64,
    pub checksum: Option<[u8; 20]>,
}

/// `req.files` with multer's `OBJECT` strategy.
pub type Files = HashMap<String, Vec<UploadedFile>>;

/// what a route does with each accepted file part.
pub trait Storage {
    /// `fileFilter`: an error rejects the whole request.
    fn filter(&mut self, body: &Map<String, Value>, file: &FileInfo) -> Result<(), ApiError>;
    /// `_handleFile`: where the file is written, `Err` rejects the request.
    fn destination(&mut self, body: &Map<String, Value>, file: &FileInfo) -> Result<PathBuf, ApiError>;
    /// whether the file is hashed, gallery only hashes `assetData`.
    fn hashes(&self, file: &FileInfo) -> bool;
}

pub struct Form {
    pub body: Map<String, Value>,
    pub files: Files,
}

fn multer_error(message: &str, field: Option<&str>) -> ApiError {
    match field {
        Some(field) => ApiError::bad_request(format!("{message} - {field}")),
        None => ApiError::bad_request(message),
    }
}

/// `transformException` for busboy's errors, the others stay plain errors.
fn busboy_error(message: &'static str) -> ApiError {
    match message {
        busboy::BOUNDARY_NOT_FOUND => ApiError::bad_request(message),
        busboy::MALFORMED_PART_HEADER | busboy::UNEXPECTED_END_OF_FORM => {
            ApiError::bad_request(format!("Multipart: {message}"))
        }
        _ => ApiError::internal(message),
    }
}

/// `type-is`: whether express sees a multipart body, parsed with media-typer.
pub fn is_multipart(headers: &HeaderMap) -> bool {
    let has_body = headers.contains_key("transfer-encoding")
        || headers
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| !crate::http::validate::js_number(v).is_nan());
    if !has_body {
        return false;
    }
    let Some(value) = headers.get("content-type").map(|v| busboy::latin1(v.as_bytes())) else {
        return false;
    };
    media_type(&value).is_some_and(|(kind, _)| kind == "multipart")
}

fn is_media_token(c: char) -> bool {
    c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c)
}

fn is_type_name(value: &str, dot: bool, plus: bool) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else { return false };
    if !first.is_ascii_alphanumeric() || value.chars().count() > 127 {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || "!#$&^_-".contains(c) || (dot && c == '.') || (plus && c == '+'))
}

/// media-typer 0.3 `parse` then `format` without parameters, `None` where either throws.
fn media_type(value: &str) -> Option<(String, String)> {
    if value.is_empty() {
        return None;
    }
    let index = value.find(';');
    let head = index.map_or(value, |i| &value[..i]);
    let lower = head.to_lowercase();
    let trimmed = lower.trim_matches(' ');
    let (kind, subtype) = trimmed.split_once('/')?;
    if !is_type_name(kind, false, false) || !is_type_name(subtype, true, true) {
        return None;
    }

    if let Some(mut i) = index {
        let rest: Vec<char> = value.chars().collect();
        let mut i_chars = value[..i].chars().count();
        while i_chars < rest.len() {
            // `; *token *= *(quoted|token) *`
            if rest[i_chars] != ';' {
                return None;
            }
            let mut j = i_chars + 1;
            while j < rest.len() && rest[j] == ' ' {
                j += 1;
            }
            let name_start = j;
            while j < rest.len() && is_media_token(rest[j]) {
                j += 1;
            }
            if j == name_start {
                return None;
            }
            while j < rest.len() && rest[j] == ' ' {
                j += 1;
            }
            if j >= rest.len() || rest[j] != '=' {
                return None;
            }
            j += 1;
            while j < rest.len() && rest[j] == ' ' {
                j += 1;
            }
            if j < rest.len() && rest[j] == '"' {
                j += 1;
                loop {
                    let c = *rest.get(j)?;
                    if c == '"' {
                        j += 1;
                        break;
                    }
                    if c == '\\' {
                        let next = *rest.get(j + 1)?;
                        if !(' '..='~').contains(&next) {
                            return None;
                        }
                        j += 2;
                        continue;
                    }
                    let code = u32::from(c);
                    if !(code == 0x20
                        || code == 0x21
                        || (0x23..=0x5b).contains(&code)
                        || (0x5d..=0x7e).contains(&code)
                        || (0x80..=0xff).contains(&code))
                    {
                        return None;
                    }
                    j += 1;
                }
            } else {
                let value_start = j;
                while j < rest.len() && is_media_token(rest[j]) {
                    j += 1;
                }
                if j == value_start {
                    return None;
                }
            }
            while j < rest.len() && rest[j] == ' ' {
                j += 1;
            }
            i_chars = j;
        }
        i = i_chars;
        let _ = i;
    }

    let (subtype, suffix) = match subtype.rfind('+') {
        Some(i) => (&subtype[..i], Some(&subtype[i + 1..])),
        None => (subtype, None),
    };
    if !is_type_name(subtype, true, false) || suffix.is_some_and(|s| !is_type_name(s, false, false)) {
        return None;
    }
    Some((kind.to_string(), subtype.to_string()))
}

/// append-field: `a[b][0]` style names build nested values, repeats become arrays.
pub fn append_field(store: &mut Map<String, Value>, key: &str, value: Value) {
    enum Step {
        Object(String),
        Array(usize),
    }
    struct Path {
        steps: Vec<Step>,
        append: bool,
    }

    fn parse(key: &str) -> Path {
        let failure = || Path { steps: vec![Step::Object(key.to_string())], append: false };
        let first = key.split('[').next().unwrap_or_default();
        if first.is_empty() {
            return failure();
        }
        let mut steps = vec![Step::Object(first.to_string())];
        let mut rest = &key[first.len()..];
        let mut append = false;
        while !rest.is_empty() {
            if rest.starts_with("[]") {
                if rest.len() != 2 {
                    return failure();
                }
                append = true;
                break;
            }
            let Some(inner) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) else {
                return failure();
            };
            let (segment, tail) = inner;
            if segment.is_empty() {
                return failure();
            }
            if segment.bytes().all(|b| b.is_ascii_digit()) {
                steps.push(Step::Array(segment.parse().unwrap_or(usize::MAX)));
            } else {
                steps.push(Step::Object(segment.to_string()));
            }
            rest = tail;
        }
        Path { steps, append }
    }

    fn set_last(slot: &mut Value, append: bool, value: Value) {
        if slot.is_null() {
            *slot = if append { Value::Array(vec![value]) } else { value };
        } else if let Value::Array(items) = slot {
            items.push(value);
        } else if let Value::Object(map) = slot {
            set_last(map.entry(String::new()).or_insert(Value::Null), false, value);
        } else {
            let old = slot.take();
            *slot = Value::Array(vec![old, value]);
        }
    }

    let path = parse(key);
    let mut root = Value::Object(std::mem::take(store));
    let mut slot = &mut root;
    for (i, step) in path.steps.iter().enumerate() {
        let next_is_array = matches!(path.steps.get(i + 1), Some(Step::Array(_)));
        let last = i + 1 == path.steps.len();
        let child = match (slot, step) {
            (Value::Object(map), Step::Object(name)) => map.entry(name.clone()).or_insert(Value::Null),
            (Value::Object(map), Step::Array(index)) => map.entry(index.to_string()).or_insert(Value::Null),
            (Value::Array(items), Step::Array(index)) => {
                if items.len() <= *index {
                    items.resize(index + 1, Value::Null);
                }
                &mut items[*index]
            }
            (other, step) => {
                let key = match step {
                    Step::Object(name) => name.clone(),
                    Step::Array(index) => index.to_string(),
                };
                let map = other.as_object_mut().expect("containers are objects or arrays");
                map.entry(key).or_insert(Value::Null)
            }
        };
        if last {
            set_last(child, path.append, value);
            break;
        }
        if child.is_null() {
            *child = if next_is_array { Value::Array(Vec::new()) } else { Value::Object(Map::new()) };
        } else if let Value::Array(items) = child {
            if !next_is_array {
                let map: Map<String, Value> = std::mem::take(items)
                    .into_iter()
                    .enumerate()
                    .filter(|(_, item)| !item.is_null())
                    .map(|(i, item)| (i.to_string(), item))
                    .collect();
                *child = Value::Object(map);
            }
        } else if !child.is_object() {
            let mut map = Map::new();
            map.insert(String::new(), child.take());
            *child = Value::Object(map);
        }
        slot = child;
    }
    if let Value::Object(map) = root {
        *store = map;
    }
}

struct Pending {
    file: tokio::fs::File,
    info: FileInfo,
    path: PathBuf,
    size: u64,
    hash: Option<Sha1>,
}

async fn remove_all(files: &Files, extra: Option<&Path>) {
    for file in files.values().flatten() {
        let _ = tokio::fs::remove_file(&file.path).await;
    }
    if let Some(path) = extra {
        let _ = tokio::fs::remove_file(path).await;
    }
}

/// runs multer over the body when it is multipart, `None` when multer skips the request.
/// `fields` lists the accepted file fields with their `maxCount`.
pub async fn parse(
    headers: &HeaderMap,
    body: Body,
    fields: &[(&str, usize)],
    storage: &mut impl Storage,
) -> Result<Option<Form>, ApiError> {
    if !is_multipart(headers) {
        return Ok(None);
    }

    let content_type = headers.get("content-type").map(|v| busboy::latin1(v.as_bytes())).unwrap_or_default();
    let Some(parsed) = busboy::parse_content_type(&content_type) else {
        return Err(ApiError::internal("Malformed content type"));
    };
    if !(parsed.kind == "multipart" && parsed.subtype == "form-data") {
        return Err(ApiError::internal(format!("Unsupported content type: {content_type}")));
    }
    let mut parser = Multipart::new(&parsed).map_err(busboy_error)?;

    let mut left: HashMap<&str, usize> = fields.iter().copied().collect();
    let mut form = Form { body: Map::new(), files: Files::new() };
    let mut current: Option<Pending> = None;
    // a file multer resumes without storing, its bytes are dropped.
    let mut draining = false;
    let mut failure: Option<ApiError> = None;

    let mut stream = body.into_data_stream();
    let mut ended = false;
    while !ended {
        let events = match stream.next().await {
            Some(Ok(chunk)) => {
                if failure.is_some() {
                    continue;
                }
                parser.write(&chunk)
            }
            Some(Err(error)) => {
                // the client went away: multer drops the files it wrote.
                if let Some(pending) = current.take() {
                    let _ = tokio::fs::remove_file(&pending.path).await;
                }
                remove_all(&form.files, None).await;
                return Err(ApiError::internal(format!("Request aborted: {error}")));
            }
            None => {
                ended = true;
                if failure.is_some() {
                    break;
                }
                parser.finish()
            }
        };

        for event in events {
            if failure.is_some() {
                break;
            }
            match event {
                Event::Field { name, value, truncated } => {
                    let Some(name) = name else {
                        failure = Some(multer_error("Field name missing", None));
                        continue;
                    };
                    if truncated {
                        failure = Some(multer_error("Field value too long", Some(&name)));
                        continue;
                    }
                    append_field(&mut form.body, &name, value.map_or(Value::Null, Value::String));
                }
                Event::File { name, filename, .. } => {
                    let Some(name) = name else {
                        failure = Some(multer_error("Field name missing", None));
                        continue;
                    };
                    let Some(filename) = filename.filter(|f| !f.is_empty()) else {
                        draining = true;
                        continue;
                    };
                    let info = FileInfo {
                        field: name.clone(),
                        original_name: String::from_utf8_lossy(&busboy::latin1_bytes(&filename)).into_owned(),
                    };

                    match left.get_mut(name.as_str()) {
                        Some(count) if *count > 0 => *count -= 1,
                        _ => {
                            failure = Some(multer_error("Unexpected field", Some(&name)));
                            continue;
                        }
                    }
                    if let Err(error) = storage.filter(&form.body, &info) {
                        failure = Some(error);
                        continue;
                    }
                    let path = match storage.destination(&form.body, &info) {
                        Ok(path) => path,
                        Err(error) => {
                            failure = Some(error);
                            continue;
                        }
                    };
                    if let Some(Err(error)) = match path.parent() {
                        Some(parent) => Some(tokio::fs::create_dir_all(parent).await),
                        None => None,
                    } {
                        failure = Some(ApiError::internal(error));
                        continue;
                    }
                    let file = match tokio::fs::File::create(&path).await {
                        Ok(file) => file,
                        Err(error) => {
                            failure = Some(ApiError::internal(error));
                            continue;
                        }
                    };
                    let hash = storage.hashes(&info).then(Sha1::new);
                    current = Some(Pending { file, info, path, size: 0, hash });
                    draining = false;
                }
                Event::Data(bytes) => {
                    if draining {
                        continue;
                    }
                    let Some(pending) = current.as_mut() else { continue };
                    if let Some(hash) = pending.hash.as_mut() {
                        hash.update(&bytes);
                    }
                    pending.size += bytes.len() as u64;
                    if let Err(error) = pending.file.write_all(&bytes).await {
                        failure = Some(ApiError::internal(error));
                    }
                }
                Event::FileEnd => {
                    if draining {
                        draining = false;
                        continue;
                    }
                    let Some(mut pending) = current.take() else { continue };
                    if let Err(error) = pending.file.flush().await {
                        failure = Some(ApiError::internal(error));
                        let _ = tokio::fs::remove_file(&pending.path).await;
                        continue;
                    }
                    if pending.size == 0 {
                        let _ = tokio::fs::remove_file(&pending.path).await;
                        failure = Some(ApiError::bad_request("File is empty"));
                        continue;
                    }
                    let checksum = pending.hash.map(|hash| hash.finalize().into());
                    form.files.entry(pending.info.field.clone()).or_default().push(UploadedFile {
                        original_name: pending.info.original_name,
                        path: pending.path,
                        size: pending.size,
                        checksum,
                    });
                }
                Event::Error(message) => failure = Some(busboy_error(message)),
            }
        }
    }

    if let Some(error) = failure {
        if let Some(pending) = current.take() {
            let _ = tokio::fs::remove_file(&pending.path).await;
        }
        remove_all(&form.files, None).await;
        return Err(error);
    }

    Ok(Some(form))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn appends_fields_like_append_field() {
        let mut body = Map::new();
        append_field(&mut body, "a", json!("1"));
        append_field(&mut body, "a", json!("2"));
        append_field(&mut body, "b[c]", json!("3"));
        append_field(&mut body, "d[]", json!("4"));
        append_field(&mut body, "e[0]", json!("5"));
        append_field(&mut body, "[x", json!("6"));
        assert_eq!(
            Value::Object(body),
            json!({ "a": ["1", "2"], "b": { "c": "3" }, "d": ["4"], "e": ["5"], "[x": "6" })
        );
    }

    #[test]
    fn detects_multipart_like_type_is() {
        let headers = |value: &str| {
            let mut map = HeaderMap::new();
            map.insert("content-type", value.parse().unwrap());
            map.insert("content-length", "10".parse().unwrap());
            map
        };
        assert!(is_multipart(&headers("multipart/form-data; boundary=x")));
        assert!(is_multipart(&headers("Multipart/Form-Data")));
        assert!(is_multipart(&headers("multipart/mixed; boundary=\"a b\"")));
        assert!(!is_multipart(&headers("multipart/form-data;")));
        assert!(!is_multipart(&headers("application/json")));
    }
}
