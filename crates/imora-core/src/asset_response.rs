//! gallery's `mapAsset` and `mapExif` for assets read from json columns, where
//! dates stay in postgres' json format and byte columns are `\x` hex strings.

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};

use imora_media as media;

/// `projectedDuration`: a trimmed video shows the length of its trimmed file, which `asset.duration` is not.
pub const PROJECTED_DURATION: &str = r#"coalesce((select "asset_video_trim"."duration" from "asset_video_trim" where "asset_video_trim"."assetId" = "asset"."id"), "asset"."duration")"#;

/// [`PROJECTED_DURATION`] as the key `map_asset` prefers over `duration`.
pub fn projected_duration_column() -> String {
    format!(r#"{PROJECTED_DURATION} as "projectedDuration""#)
}

/// `hexOrBufferToBase64` on a bytea rendered by postgres' `to_json`.
pub fn hex_to_base64(value: &Value) -> Option<String> {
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

#[derive(Default)]
pub struct MapOptions {
    pub strip_metadata: bool,
    /// deletes `ownerId`, for the links an anonymous visitor reads.
    pub redact_owner: bool,
    /// the auth user, favorites only show for the owner.
    pub viewer: Option<uuid::Uuid>,
    pub with_stack: bool,
    /// a shared link sees neither the owner nor the people.
    pub shared_link: bool,
}

impl MapOptions {
    /// `mapAsset(asset, { auth })`: a shared link hiding metadata gets the stripped asset.
    pub fn for_auth(auth: &crate::auth::AuthContext) -> Self {
        Self {
            strip_metadata: !auth.shows_metadata(),
            // `favoriteViewerId`: a link session's user is the link owner, whose favorites stay private.
            viewer: auth.shared_link.is_none().then_some(auth.user.id),
            shared_link: auth.shared_link.is_some(),
            ..Default::default()
        }
    }
}

/// `mapUser` on a user read from a json column.
pub fn map_user(user: &Value) -> Value {
    let email = user["email"].as_str().unwrap_or_default();
    let color =
        user["avatarColor"].as_str().map_or_else(|| crate::dto::email_avatar_color(email).to_string(), str::to_string);
    json!({
        "id": user["id"],
        "email": email,
        "name": user["name"],
        "profileImagePath": user["profileImagePath"],
        "avatarColor": color,
        "profileChangedAt": user["profileChangedAt"]})
}

/// `mapTag`, the last path segment is the name.
fn map_tag(tag: &Value) -> Value {
    let value = tag["value"].as_str().unwrap_or_default();
    let mut out = Map::new();
    out.insert("id".into(), tag["id"].clone());
    if !tag["parentId"].is_null() {
        out.insert("parentId".into(), tag["parentId"].clone());
    }
    out.insert("name".into(), value.rsplit('/').next().unwrap_or_default().into());
    out.insert("value".into(), value.into());
    out.insert("createdAt".into(), tag["createdAt"].clone());
    out.insert("updatedAt".into(), tag["updatedAt"].clone());
    if !tag["color"].is_null() {
        out.insert("color".into(), tag["color"].clone());
    }
    Value::Object(out)
}

/// `mapPerson`, the group is the person's id.
pub fn map_person(person: &Value) -> Value {
    let mut out = Map::new();
    out.insert("id".into(), person["personGroupId"].clone());
    out.insert("name".into(), person["name"].clone());
    out.insert("birthDate".into(), person["birthDate"].clone());
    out.insert("thumbnailPath".into(), person["thumbnailPath"].clone());
    out.insert("isHidden".into(), person["isHidden"].clone());
    out.insert("isFavorite".into(), person["isFavorite"].clone());
    if !person["color"].is_null() {
        out.insert("color".into(), person["color"].clone());
    }
    out.insert("updatedAt".into(), person["updatedAt"].clone());
    out.insert("type".into(), person["type"].clone());
    out.insert("species".into(), person.get("species").cloned().unwrap_or(Value::Null));
    Value::Object(out)
}

/// `peopleFromFaces`: one entry per person group, in face order.
fn people_from_faces(faces: Option<&Value>) -> Vec<Value> {
    let mut seen = Vec::new();
    let mut people = Vec::new();
    for face in faces.and_then(Value::as_array).into_iter().flatten() {
        let person = &face["person"];
        let Some(group) = person["personGroupId"].as_str() else { continue };
        if !seen.contains(&group) {
            seen.push(group);
            people.push(map_person(person));
        }
    }
    people
}

/// `mapStack` of an asset: the stack, with the primary counted in.
fn map_stack(stack: &Value) -> Value {
    if !stack.is_object() {
        return Value::Null;
    }
    let count =
        stack["assetCount"].as_i64().unwrap_or_else(|| stack["assets"].as_array().map_or(0, Vec::len) as i64 + 1);
    json!({ "id": stack["id"], "primaryAssetId": stack["primaryAssetId"], "assetCount": count })
}

/// `mapAsset`, keys gallery leaves `undefined` are left out.
pub fn map_asset(asset: &Value, options: &MapOptions) -> Value {
    let field = |key: &str| asset.get(key).cloned().unwrap_or(Value::Null);
    let duration = asset.get("projectedDuration").cloned().unwrap_or_else(|| field("duration"));
    let name = asset["originalFileName"].as_str().unwrap_or_default();
    let thumbhash = hex_to_base64(&asset["thumbhash"]).map_or(Value::Null, Value::from);

    if options.strip_metadata {
        return json!({
            "id": field("id"),
            "type": field("type"),
            "originalMimeType": media::lookup(name),
            "thumbhash": thumbhash,
            "localDateTime": field("localDateTime"),
            "duration": duration,
            "livePhotoVideoId": field("livePhotoVideoId"),
            "hasMetadata": false,
            "width": field("width"),
            "height": field("height")});
    }

    let mut out = Map::new();
    out.insert("id".into(), field("id"));
    out.insert("createdAt".into(), field("createdAt"));
    if !options.redact_owner {
        out.insert("ownerId".into(), field("ownerId"));
    }
    if asset["owner"].is_object() && !options.shared_link {
        out.insert("owner".into(), map_user(&asset["owner"]));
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
    let owned = options.viewer.is_some_and(|viewer| asset["ownerId"].as_str() == Some(&viewer.to_string()));
    out.insert("isFavorite".into(), (owned && asset["isFavorite"] == true).into());
    out.insert("isArchived".into(), (asset["visibility"] == "archive").into());
    out.insert("isTrashed".into(), (!asset["deletedAt"].is_null()).into());
    out.insert("visibility".into(), field("visibility"));
    out.insert("duration".into(), duration);
    if let Some(Value::Object(exif)) = asset.get("exifInfo") {
        out.insert("exifInfo".into(), map_exif(exif));
    }
    out.insert("livePhotoVideoId".into(), field("livePhotoVideoId"));
    if let Some(tags) = asset["tags"].as_array() {
        out.insert("tags".into(), tags.iter().map(map_tag).collect::<Vec<_>>().into());
    }
    let people = if options.shared_link { Vec::new() } else { people_from_faces(asset.get("faces")) };
    out.insert("people".into(), people.into());
    out.insert("checksum".into(), hex_to_base64(&asset["checksum"]).map_or(Value::Null, Value::from));
    if options.with_stack {
        out.insert("stack".into(), map_stack(&asset["stack"]));
    }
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
