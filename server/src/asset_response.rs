//! gallery's `mapAsset` and `mapExif` for assets read from json columns, where
//! dates stay in postgres' json format and byte columns are `\x` hex strings.

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};

use crate::media;

/// `hexOrBufferToBase64` on a bytea rendered by postgres' `to_json`.
fn hex_to_base64(value: &Value) -> Option<String> {
    let hex = value.as_str()?.get(2..)?;
    let bytes: Vec<u8> = hex
        .as_bytes()
        .chunks(2)
        .map_while(|pair| std::str::from_utf8(pair).ok().and_then(|p| u8::from_str_radix(p, 16).ok()))
        .collect();
    Some(STANDARD.encode(bytes))
}

/// `mapExif`, missing columns are dropped like `undefined`.
fn map_exif(exif: &Map<String, Value>) -> Value {
    let size = match exif.get("fileSizeInByte") {
        Some(Value::Number(n)) if n.as_f64() != Some(0.0) => Value::Number(n.clone()),
        Some(Value::String(s)) if !s.is_empty() && s != "0" => s.parse::<i64>().map(Value::from).unwrap_or(Value::Null),
        None => return map_fields(exif, None),
        _ => Value::Null,
    };
    map_fields(exif, Some(size))
}

fn map_fields(exif: &Map<String, Value>, size: Option<Value>) -> Value {
    let mut out = Map::new();
    for key in [
        "make",
        "model",
        "exifImageWidth",
        "exifImageHeight",
        "fileSizeInByte",
        "orientation",
        "dateTimeOriginal",
        "modifyDate",
        "timeZone",
        "lensModel",
        "fNumber",
        "focalLength",
        "iso",
        "exposureTime",
        "latitude",
        "longitude",
        "city",
        "state",
        "country",
        "description",
        "projectionType",
        "rating",
    ] {
        let value = if key == "fileSizeInByte" { size.clone() } else { exif.get(key).cloned() };
        if let Some(value) = value {
            out.insert(key.into(), value);
        }
    }
    Value::Object(out)
}

pub struct MapOptions {
    pub strip_metadata: bool,
    /// deletes `ownerId`, for the links an anonymous visitor reads.
    pub redact_owner: bool,
}

/// `mapAsset` without an auth user, so `isFavorite` is always false.
pub fn map_asset(asset: &Value, options: &MapOptions) -> Value {
    let field = |key: &str| asset.get(key).cloned().unwrap_or(Value::Null);
    let name = asset["originalFileName"].as_str().unwrap_or_default();
    let thumbhash = hex_to_base64(&asset["thumbhash"]).map_or(Value::Null, Value::from);

    if options.strip_metadata {
        return json!({
            "id": field("id"),
            "type": field("type"),
            "originalMimeType": media::lookup(name),
            "thumbhash": thumbhash,
            "localDateTime": field("localDateTime"),
            "duration": field("duration"),
            "livePhotoVideoId": field("livePhotoVideoId"),
            "hasMetadata": false,
            "width": field("width"),
            "height": field("height"),
        });
    }

    let mut out = Map::new();
    out.insert("id".into(), field("id"));
    out.insert("createdAt".into(), field("createdAt"));
    if !options.redact_owner {
        out.insert("ownerId".into(), field("ownerId"));
    }
    out.insert("libraryId".into(), field("libraryId"));
    out.insert("type".into(), field("type"));
    out.insert("originalPath".into(), field("originalPath"));
    out.insert("originalFileName".into(), field("originalFileName"));
    out.insert("originalMimeType".into(), media::lookup(name).into());
    out.insert("thumbhash".into(), thumbhash);
    for key in ["fileCreatedAt", "fileModifiedAt", "localDateTime", "updatedAt"] {
        out.insert(key.into(), field(key));
    }
    out.insert("isFavorite".into(), false.into());
    out.insert("isArchived".into(), (asset["visibility"] == "archive").into());
    out.insert("isTrashed".into(), (!asset["deletedAt"].is_null()).into());
    out.insert("visibility".into(), field("visibility"));
    out.insert("duration".into(), field("duration"));
    if let Some(Value::Object(exif)) = asset.get("exifInfo") {
        out.insert("exifInfo".into(), map_exif(exif));
    }
    out.insert("livePhotoVideoId".into(), field("livePhotoVideoId"));
    out.insert("people".into(), json!([]));
    out.insert("checksum".into(), hex_to_base64(&asset["checksum"]).map_or(Value::Null, Value::from));
    out.insert("isOffline".into(), field("isOffline"));
    out.insert("hasMetadata".into(), true.into());
    out.insert("duplicateId".into(), field("duplicateId"));
    out.insert("resized".into(), true.into());
    out.insert("width".into(), field("width"));
    out.insert("height".into(), field("height"));
    out.insert("isEdited".into(), field("isEdited"));
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_postgres_bytea_json() {
        assert_eq!(hex_to_base64(&json!("\\x0102ff")).as_deref(), Some("AQL/"));
        assert_eq!(hex_to_base64(&Value::Null), None);
    }
}
