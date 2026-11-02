//! [`map_asset`](crate::asset_response::map_asset) without building json values: the row postgres
//! sends is read into fields that borrow its text, and written out in gallery's key order. scalars
//! pass through as postgres printed them, which is what `JSON.parse` then `JSON.stringify` give,
//! except floats, which are printed again the javascript way.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::Error as _};
use serde_json::value::RawValue;

use crate::asset_response::MapOptions;

/// a key of a json row: absent, or present with its raw text, `null` included.
#[derive(Clone, Copy, Default)]
pub struct Field<'a>(Option<&'a RawValue>);

impl<'de: 'a, 'a> Deserialize<'de> for Field<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Field(Some(<&'a RawValue>::deserialize(deserializer)?)))
    }
}

impl Serialize for Field<'_> {
    /// absent as `null`, floats re-printed like `Number.prototype.toString()`, the rest verbatim.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let Some(raw) = self.0 else { return serializer.serialize_unit() };
        let text = raw.get();
        let number = text.starts_with(|c: char| c == '-' || c.is_ascii_digit());
        if number && text.contains(['.', 'e', 'E']) {
            text.parse::<f64>().map_err(S::Error::custom)?.serialize(serializer)
        } else {
            raw.serialize(serializer)
        }
    }
}

impl<'a> Field<'a> {
    pub fn is_absent(&self) -> bool {
        self.0.is_none()
    }

    /// absent or `null`.
    pub fn is_null(&self) -> bool {
        self.0.is_none_or(|raw| raw.get() == "null")
    }

    /// the string it holds, unescaped only when it has escapes.
    pub fn str(&self) -> Option<Cow<'a, str>> {
        let raw = self.0?.get();
        let body = raw.strip_prefix('"')?.strip_suffix('"')?;
        if body.contains('\\') { serde_json::from_str(raw).ok().map(Cow::Owned) } else { Some(Cow::Borrowed(body)) }
    }

    /// `true`, and nothing else.
    pub fn is_true(&self) -> bool {
        self.0.is_some_and(|raw| raw.get() == "true")
    }

    /// `iso:` columns hold the dates as `toISOString` prints them, when the query selected them.
    fn or(self, fallback: Field<'a>) -> Field<'a> {
        if self.is_absent() { fallback } else { self }
    }
}

/// `hexOrBufferToBase64` on a bytea rendered by postgres' `to_json`, `\x0102..`.
fn hex_to_base64(field: &Field<'_>) -> Option<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let text = field.str()?;
    let hex = text.get(2..)?;
    let bytes: Vec<u8> = hex
        .as_bytes()
        .chunks(2)
        .map_while(|pair| std::str::from_utf8(pair).ok().and_then(|p| u8::from_str_radix(p, 16).ok()))
        .collect();
    Some(STANDARD.encode(bytes))
}

/// the columns of an asset row that `mapAsset` reads.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetRow<'a> {
    #[serde(borrow, default)]
    id: Field<'a>,
    #[serde(borrow, default)]
    created_at: Field<'a>,
    #[serde(borrow, default, rename = "iso:createdAt")]
    iso_created_at: Field<'a>,
    #[serde(borrow, default)]
    owner_id: Field<'a>,
    #[serde(borrow, default)]
    owner: Option<UserRow<'a>>,
    #[serde(borrow, default)]
    library_id: Field<'a>,
    #[serde(borrow, default, rename = "type")]
    kind: Field<'a>,
    #[serde(borrow, default)]
    original_path: Field<'a>,
    #[serde(borrow, default)]
    original_file_name: Field<'a>,
    #[serde(borrow, default)]
    thumbhash: Field<'a>,
    #[serde(borrow, default)]
    file_created_at: Field<'a>,
    #[serde(borrow, default, rename = "iso:fileCreatedAt")]
    iso_file_created_at: Field<'a>,
    #[serde(borrow, default)]
    file_modified_at: Field<'a>,
    #[serde(borrow, default, rename = "iso:fileModifiedAt")]
    iso_file_modified_at: Field<'a>,
    #[serde(borrow, default)]
    local_date_time: Field<'a>,
    #[serde(borrow, default, rename = "iso:localDateTime")]
    iso_local_date_time: Field<'a>,
    #[serde(borrow, default)]
    updated_at: Field<'a>,
    #[serde(borrow, default, rename = "iso:updatedAt")]
    iso_updated_at: Field<'a>,
    #[serde(borrow, default)]
    deleted_at: Field<'a>,
    #[serde(borrow, default)]
    is_favorite: Field<'a>,
    #[serde(borrow, default)]
    visibility: Field<'a>,
    #[serde(borrow, default)]
    duration: Field<'a>,
    #[serde(borrow, default)]
    projected_duration: Field<'a>,
    #[serde(borrow, default)]
    exif_info: Option<ExifRow<'a>>,
    #[serde(borrow, default)]
    live_photo_video_id: Field<'a>,
    #[serde(borrow, default)]
    tags: Option<Vec<TagRow<'a>>>,
    #[serde(borrow, default)]
    faces: Option<Vec<FaceRow<'a>>>,
    #[serde(borrow, default)]
    checksum: Field<'a>,
    #[serde(borrow, default)]
    stack: Option<StackRow<'a>>,
    #[serde(borrow, default)]
    is_offline: Field<'a>,
    #[serde(borrow, default)]
    duplicate_id: Field<'a>,
    #[serde(borrow, default)]
    width: Field<'a>,
    #[serde(borrow, default)]
    height: Field<'a>,
    #[serde(borrow, default)]
    is_edited: Field<'a>,
}

/// `asset_exif` as `to_json` prints it, a missing column stays out of the answer.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExifRow<'a> {
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    make: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    model: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    exif_image_width: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    exif_image_height: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent", serialize_with = "file_size")]
    file_size_in_byte: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    orientation: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    date_time_original: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    modify_date: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    time_zone: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    lens_model: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    f_number: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    focal_length: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    iso: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    exposure_time: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    latitude: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    longitude: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    city: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    state: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    country: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    description: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    projection_type: Field<'a>,
    #[serde(borrow, default, skip_serializing_if = "Field::is_absent")]
    rating: Field<'a>,
}

/// `mapExif`'s `fileSizeInByte`: a size of zero, or anything but a number, as `null`.
fn file_size<S: Serializer>(field: &Field<'_>, serializer: S) -> Result<S::Ok, S::Error> {
    let Some(raw) = field.0 else { return serializer.serialize_unit() };
    let text = raw.get();
    if text.starts_with(|c: char| c == '-' || c.is_ascii_digit()) {
        return if text.parse::<f64>().is_ok_and(|n| n != 0.0) {
            field.serialize(serializer)
        } else {
            serializer.serialize_unit()
        };
    }
    match field.str().filter(|s| !s.is_empty() && s != "0").and_then(|s| s.parse::<i64>().ok()) {
        Some(size) => serializer.serialize_i64(size),
        None => serializer.serialize_unit(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserRow<'a> {
    #[serde(borrow, default)]
    id: Field<'a>,
    #[serde(borrow, default)]
    email: Field<'a>,
    #[serde(borrow, default)]
    name: Field<'a>,
    #[serde(borrow, default)]
    profile_image_path: Field<'a>,
    #[serde(borrow, default)]
    avatar_color: Field<'a>,
    #[serde(borrow, default)]
    profile_changed_at: Field<'a>,
}

/// `mapUser`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UserJson<'a> {
    id: Field<'a>,
    email: Cow<'a, str>,
    name: Field<'a>,
    profile_image_path: Field<'a>,
    avatar_color: Cow<'a, str>,
    profile_changed_at: Field<'a>,
}

impl<'a> UserRow<'a> {
    fn map(&self) -> UserJson<'a> {
        let email = self.email.str().unwrap_or_default();
        let avatar_color =
            self.avatar_color.str().unwrap_or_else(|| Cow::Borrowed(crate::dto::email_avatar_color(&email)));
        UserJson {
            id: self.id,
            email,
            name: self.name,
            profile_image_path: self.profile_image_path,
            avatar_color,
            profile_changed_at: self.profile_changed_at,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagRow<'a> {
    #[serde(borrow, default)]
    id: Field<'a>,
    #[serde(borrow, default)]
    parent_id: Field<'a>,
    #[serde(borrow, default)]
    value: Field<'a>,
    #[serde(borrow, default)]
    created_at: Field<'a>,
    #[serde(borrow, default)]
    updated_at: Field<'a>,
    #[serde(borrow, default)]
    color: Field<'a>,
}

/// `mapTag`, the last path segment is the name.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TagJson<'a> {
    id: Field<'a>,
    #[serde(skip_serializing_if = "Field::is_null")]
    parent_id: Field<'a>,
    name: String,
    value: Cow<'a, str>,
    created_at: Field<'a>,
    updated_at: Field<'a>,
    #[serde(skip_serializing_if = "Field::is_null")]
    color: Field<'a>,
}

impl<'a> TagRow<'a> {
    fn map(&self) -> TagJson<'a> {
        let value = self.value.str().unwrap_or_default();
        TagJson {
            id: self.id,
            parent_id: self.parent_id,
            name: value.rsplit('/').next().unwrap_or_default().to_owned(),
            value,
            created_at: self.created_at,
            updated_at: self.updated_at,
            color: self.color,
        }
    }
}

#[derive(Deserialize)]
pub struct FaceRow<'a> {
    #[serde(borrow, default)]
    person: Option<PersonRow<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonRow<'a> {
    #[serde(borrow, default)]
    person_group_id: Field<'a>,
    #[serde(borrow, default)]
    name: Field<'a>,
    #[serde(borrow, default)]
    birth_date: Field<'a>,
    #[serde(borrow, default)]
    thumbnail_path: Field<'a>,
    #[serde(borrow, default)]
    is_hidden: Field<'a>,
    #[serde(borrow, default)]
    is_favorite: Field<'a>,
    #[serde(borrow, default)]
    color: Field<'a>,
    #[serde(borrow, default)]
    updated_at: Field<'a>,
    #[serde(borrow, default, rename = "type")]
    kind: Field<'a>,
    #[serde(borrow, default)]
    species: Field<'a>,
}

/// `mapPerson`, the group is the person's id.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PersonJson<'a> {
    id: Field<'a>,
    name: Field<'a>,
    birth_date: Field<'a>,
    thumbnail_path: Field<'a>,
    is_hidden: Field<'a>,
    is_favorite: Field<'a>,
    #[serde(skip_serializing_if = "Field::is_null")]
    color: Field<'a>,
    updated_at: Field<'a>,
    #[serde(rename = "type")]
    kind: Field<'a>,
    species: Field<'a>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackRow<'a> {
    #[serde(borrow, default)]
    id: Field<'a>,
    #[serde(borrow, default)]
    primary_asset_id: Field<'a>,
    #[serde(borrow, default)]
    asset_count: Field<'a>,
    #[serde(borrow, default)]
    assets: Option<Vec<&'a RawValue>>,
}

/// `mapStack`: the stack, with the primary counted in.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StackJson<'a> {
    id: Field<'a>,
    primary_asset_id: Field<'a>,
    asset_count: i64,
}

/// `mapAsset`, keys gallery leaves `undefined` are left out.
#[derive(Serialize)]
#[serde(untagged)]
pub enum AssetJson<'a> {
    Full(Box<FullAsset<'a>>),
    Stripped(StrippedAsset<'a>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StrippedAsset<'a> {
    id: Field<'a>,
    #[serde(rename = "type")]
    kind: Field<'a>,
    original_mime_type: &'static str,
    thumbhash: Option<String>,
    local_date_time: Field<'a>,
    duration: Field<'a>,
    live_photo_video_id: Field<'a>,
    has_metadata: bool,
    width: Field<'a>,
    height: Field<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FullAsset<'a> {
    id: Field<'a>,
    created_at: Field<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner_id: Option<Field<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner: Option<UserJson<'a>>,
    library_id: Field<'a>,
    #[serde(rename = "type")]
    kind: Field<'a>,
    original_path: Field<'a>,
    original_file_name: Field<'a>,
    original_mime_type: &'static str,
    thumbhash: Option<String>,
    file_created_at: Field<'a>,
    file_modified_at: Field<'a>,
    local_date_time: Field<'a>,
    updated_at: Field<'a>,
    is_favorite: bool,
    is_archived: bool,
    is_trashed: bool,
    visibility: Field<'a>,
    duration: Field<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exif_info: Option<&'a ExifRow<'a>>,
    live_photo_video_id: Field<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<TagJson<'a>>>,
    people: Vec<PersonJson<'a>>,
    checksum: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stack: Option<Option<StackJson<'a>>>,
    is_offline: Field<'a>,
    has_metadata: bool,
    duplicate_id: Field<'a>,
    resized: bool,
    width: Field<'a>,
    height: Field<'a>,
    is_edited: Field<'a>,
}

impl<'a> AssetRow<'a> {
    /// the asset's id.
    pub fn id(&self) -> Option<uuid::Uuid> {
        self.id.str()?.parse().ok()
    }

    /// reads an asset row's json text, borrowing from it.
    pub fn parse(text: &'a str) -> serde_json::Result<Self> {
        serde_json::from_str(text)
    }

    pub fn map(&'a self, options: &MapOptions) -> AssetJson<'a> {
        let name = self.original_file_name.str().unwrap_or_default();
        let original_mime_type = imora_media::lookup(&name);
        let thumbhash = hex_to_base64(&self.thumbhash);
        let local_date_time = self.iso_local_date_time.or(self.local_date_time);

        if options.strip_metadata {
            return AssetJson::Stripped(StrippedAsset {
                id: self.id,
                kind: self.kind,
                original_mime_type,
                thumbhash,
                local_date_time,
                duration: self.projected_duration.or(self.duration),
                live_photo_video_id: self.live_photo_video_id,
                has_metadata: false,
                width: self.width,
                height: self.height,
            });
        }

        let owned = options.viewer.is_some_and(|viewer| {
            self.owner_id.str().is_some_and(|owner| owner.parse::<uuid::Uuid>().is_ok_and(|owner| owner == viewer))
        });
        let mut seen: Vec<Cow<'a, str>> = Vec::new();
        let mut people = Vec::new();
        let faces = self.faces.iter().filter(|_| !options.shared_link).flatten();
        for person in faces.filter_map(|face| face.person.as_ref()) {
            let Some(group) = person.person_group_id.str() else { continue };
            if !seen.contains(&group) {
                seen.push(group);
                people.push(PersonJson {
                    id: person.person_group_id,
                    name: person.name,
                    birth_date: person.birth_date,
                    thumbnail_path: person.thumbnail_path,
                    is_hidden: person.is_hidden,
                    is_favorite: person.is_favorite,
                    color: person.color,
                    updated_at: person.updated_at,
                    kind: person.kind,
                    species: person.species.or(Field(None)),
                });
            }
        }
        let stack = options.with_stack.then(|| {
            self.stack.as_ref().map(|stack| StackJson {
                id: stack.id,
                primary_asset_id: stack.primary_asset_id,
                asset_count: stack
                    .asset_count
                    .0
                    .and_then(|raw| raw.get().parse::<i64>().ok())
                    .unwrap_or_else(|| stack.assets.as_ref().map_or(0, Vec::len) as i64 + 1),
            })
        });

        AssetJson::Full(Box::new(FullAsset {
            id: self.id,
            created_at: self.iso_created_at.or(self.created_at),
            owner_id: (!options.redact_owner).then_some(self.owner_id),
            owner: self.owner.as_ref().filter(|_| !options.shared_link).map(UserRow::map),
            library_id: self.library_id,
            kind: self.kind,
            original_path: self.original_path,
            original_file_name: self.original_file_name,
            original_mime_type,
            thumbhash,
            file_created_at: self.iso_file_created_at.or(self.file_created_at),
            file_modified_at: self.iso_file_modified_at.or(self.file_modified_at),
            local_date_time,
            updated_at: self.iso_updated_at.or(self.updated_at),
            is_favorite: owned && self.is_favorite.is_true(),
            is_archived: self.visibility.str().is_some_and(|v| v == "archive"),
            is_trashed: !self.deleted_at.is_null(),
            visibility: self.visibility,
            duration: self.projected_duration.or(self.duration),
            exif_info: self.exif_info.as_ref(),
            live_photo_video_id: self.live_photo_video_id,
            tags: self.tags.as_ref().map(|tags| tags.iter().map(TagRow::map).collect()),
            people,
            checksum: hex_to_base64(&self.checksum),
            stack,
            is_offline: self.is_offline,
            has_metadata: true,
            duplicate_id: self.duplicate_id,
            resized: true,
            width: self.width,
            height: self.height,
            is_edited: self.is_edited,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_response::map_asset;

    /// real asset rows, as postgres prints them for `getById` with relations, and plain rows,
    /// separated by `\x1e` as `json_agg` puts line breaks inside them.
    fn rows() -> Vec<String> {
        let file = std::fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/asset-rows.txt.gz")).unwrap();
        let text = std::io::read_to_string(flate2::read::GzDecoder::new(file)).unwrap();
        text.split('\x1e').map(str::to_owned).collect()
    }

    /// `use_iso_dates`, what callers of `map_asset` do to a row first.
    fn with_iso_dates(mut value: serde_json::Value) -> serde_json::Value {
        let object = value.as_object_mut().unwrap();
        for column in ["createdAt", "updatedAt", "deletedAt", "fileCreatedAt", "fileModifiedAt", "localDateTime"] {
            if let Some(iso) = object.shift_remove(&format!("iso:{column}")) {
                object.insert(column.into(), iso);
            }
        }
        value
    }

    /// the typed mapping writes the bytes `map_asset` does, under every option.
    #[test]
    fn matches_map_asset() {
        let viewer = "00000000-0000-4000-a000-000000000001".parse().unwrap();
        let options = [
            MapOptions::default(),
            MapOptions { viewer: Some(viewer), with_stack: true, ..Default::default() },
            MapOptions { redact_owner: true, ..Default::default() },
            MapOptions { strip_metadata: true, with_stack: true, ..Default::default() },
            MapOptions { viewer: Some(viewer), shared_link: true, ..Default::default() },
        ];
        let rows = rows();
        assert!(rows.len() > 500);
        for row in &rows {
            let value = with_iso_dates(serde_json::from_str(row).unwrap());
            let typed = AssetRow::parse(row).unwrap();
            for option in &options {
                let expected = imora_js::stringify(&map_asset(&value, option));
                let actual = String::from_utf8(imora_js::to_vec(&typed.map(option)).unwrap()).unwrap();
                assert_eq!(actual, expected, "{row}");
            }
        }
    }
}
