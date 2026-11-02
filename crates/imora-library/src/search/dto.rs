//! the search request dtos. gallery builds them by extending one base schema, so a single
//! field reader runs over each dto's keys in the order zod parses them.

use uuid::Uuid;

use super::filter;
use imora_core::http::{Dto, Validator};

use crate::timeline::{PERSON_TOKEN, PERSON_TOKEN_PATTERN};

pub const ASSET_TYPES: [&str; 4] = ["IMAGE", "VIDEO", "AUDIO", "OTHER"];
pub const VISIBILITIES: [&str; 4] = ["archive", "timeline", "hidden", "locked"];
const ORDERS: [&str; 2] = ["asc", "desc"];
const ORDER_FIELDS: [&str; 4] = ["fileCreatedAt", "localDateTime", "fileSizeInBytes", "rating"];
const SUGGESTION_TYPES: [&str; 6] = ["country", "state", "city", "camera-make", "camera-model", "camera-lens-model"];

/// `BaseSearchSchema`.
const BASE: [&str; 32] = [
    "libraryId",
    "type",
    "isEncoded",
    "isFavorite",
    "isMotion",
    "isOffline",
    "visibility",
    "createdBefore",
    "createdAfter",
    "updatedBefore",
    "updatedAfter",
    "trashedBefore",
    "trashedAfter",
    "takenBefore",
    "takenAfter",
    "city",
    "state",
    "country",
    "make",
    "model",
    "lensModel",
    "ownerId",
    "isNotInAlbum",
    "isInAlbum",
    "personIds",
    "tagIds",
    "albumIds",
    "rating",
    "ocr",
    "spaceId",
    "spacePersonIds",
    "withSharedSpaces",
];
/// `BaseSearchWithResultsSchema` adds these.
const WITH_RESULTS: [&str; 3] = ["withDeleted", "withExif", "size"];
/// `RandomSearchBaseSchema` adds these.
const RANDOM: [&str; 3] = ["withStacked", "withPeople", "filter"];
const METADATA: [&str; 12] = [
    "id",
    "description",
    "checksum",
    "originalFileName",
    "originalPath",
    "previewPath",
    "thumbnailPath",
    "encodedVideoPath",
    "order",
    "page",
    "orderBy",
    "cursor",
];
/// `SmartSearchSchema` adds these, `size` and `withSharedSpaces` keep their places.
const SMART: [&str; 6] = ["query", "queryAssetId", "language", "page", "order", "filter"];
/// `BaseSearchSchema.pick(...)` follows the order of its mask, then the facets add their own.
const FACETS: [&str; 20] = [
    "type",
    "isFavorite",
    "isNotInAlbum",
    "isInAlbum",
    "takenBefore",
    "takenAfter",
    "city",
    "country",
    "make",
    "model",
    "personIds",
    "tagIds",
    "rating",
    "albumIds",
    "spaceId",
    "spacePersonIds",
    "query",
    "queryAssetId",
    "language",
    "withSharedSpaces",
];

/// the fields with `DEPRECATED_FLAT_FIELD` meta.
const DEPRECATED: [&str; 38] = [
    "libraryId",
    "type",
    "isEncoded",
    "isFavorite",
    "isMotion",
    "isOffline",
    "visibility",
    "createdBefore",
    "createdAfter",
    "updatedBefore",
    "updatedAfter",
    "trashedBefore",
    "trashedAfter",
    "takenBefore",
    "takenAfter",
    "city",
    "state",
    "country",
    "make",
    "model",
    "lensModel",
    "isNotInAlbum",
    "personIds",
    "tagIds",
    "albumIds",
    "rating",
    "ocr",
    "withDeleted",
    "id",
    "description",
    "checksum",
    "originalFileName",
    "originalPath",
    "previewPath",
    "thumbnailPath",
    "encodedVideoPath",
    "order",
    "page",
];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Metadata,
    Statistics,
    Random,
    Large,
    Smart,
    Facets,
}

/// every field of the search dtos, a dto fills the ones it declares.
#[derive(Clone, Debug, Default)]
pub struct Search {
    pub library_id: Option<Option<Uuid>>,
    pub asset_type: Option<String>,
    pub is_encoded: Option<bool>,
    pub is_favorite: Option<bool>,
    pub is_motion: Option<bool>,
    pub is_offline: Option<bool>,
    pub visibility: Option<String>,
    pub created_before: Option<String>,
    pub created_after: Option<String>,
    pub updated_before: Option<String>,
    pub updated_after: Option<String>,
    pub trashed_before: Option<String>,
    pub trashed_after: Option<String>,
    pub taken_before: Option<String>,
    pub taken_after: Option<String>,
    pub city: Option<Option<String>>,
    pub state: Option<Option<String>>,
    pub country: Option<Option<String>>,
    pub make: Option<Option<String>>,
    pub model: Option<Option<String>>,
    pub lens_model: Option<Option<String>>,
    pub owner_id: Option<Uuid>,
    pub is_not_in_album: Option<bool>,
    pub is_in_album: Option<bool>,
    pub person_ids: Option<Vec<String>>,
    pub tag_ids: Option<Option<Vec<Uuid>>>,
    pub album_ids: Option<Vec<Uuid>>,
    pub rating: Option<Option<i64>>,
    pub ocr: Option<String>,
    pub space_id: Option<Uuid>,
    pub space_person_ids: Option<Vec<Uuid>>,
    pub with_shared_spaces: Option<bool>,
    pub with_deleted: Option<bool>,
    pub with_exif: Option<bool>,
    pub size: i64,
    pub with_stacked: Option<bool>,
    pub with_people: Option<bool>,
    pub id: Option<Uuid>,
    pub description: Option<String>,
    pub checksum: Option<String>,
    pub original_file_name: Option<String>,
    pub original_path: Option<String>,
    pub encoded_video_path: Option<String>,
    pub order: Option<String>,
    pub page: Option<i64>,
    pub query: Option<String>,
    pub query_asset_id: Option<Uuid>,
    pub language: Option<String>,
    pub min_file_size: Option<i64>,
    /// whether `filter`, `orderBy` or `cursor` was sent, the structured shape gallery refuses.
    pub structured: bool,
}

fn keys(kind: Kind) -> Vec<&'static str> {
    let mut keys: Vec<&str> = match kind {
        Kind::Facets => return FACETS.to_vec(),
        _ => BASE.to_vec(),
    };
    match kind {
        Kind::Statistics => keys.extend(["description", "filter"]),
        Kind::Large => keys.extend(WITH_RESULTS.iter().copied().chain(["minFileSize"])),
        Kind::Random => keys.extend(WITH_RESULTS.iter().chain(&RANDOM)),
        Kind::Metadata => keys.extend(WITH_RESULTS.iter().chain(&RANDOM).chain(&METADATA)),
        Kind::Smart => keys.extend(WITH_RESULTS.iter().chain(&SMART)),
        Kind::Facets => unreachable!(),
    }
    keys
}

fn read(v: &mut Validator, kind: Kind) -> Search {
    let mut s = Search::default();
    let mut structured: Vec<&str> = Vec::new();
    for key in keys(kind) {
        match key {
            "libraryId" => s.library_id = v.optional_nullable_uuid(key),
            "type" => s.asset_type = v.optional_enum(key, &ASSET_TYPES),
            "isEncoded" => s.is_encoded = v.optional_bool(key),
            "isFavorite" => s.is_favorite = v.optional_bool(key),
            "isMotion" => s.is_motion = v.optional_bool(key),
            "isOffline" => s.is_offline = v.optional_bool(key),
            "visibility" => s.visibility = v.optional_enum(key, &VISIBILITIES),
            "createdBefore" => s.created_before = v.optional_iso_datetime(key),
            "createdAfter" => s.created_after = v.optional_iso_datetime(key),
            "updatedBefore" => s.updated_before = v.optional_iso_datetime(key),
            "updatedAfter" => s.updated_after = v.optional_iso_datetime(key),
            "trashedBefore" => s.trashed_before = v.optional_iso_datetime(key),
            "trashedAfter" => s.trashed_after = v.optional_iso_datetime(key),
            "takenBefore" => s.taken_before = v.optional_iso_datetime(key),
            "takenAfter" => s.taken_after = v.optional_iso_datetime(key),
            "city" => s.city = v.optional_raw_nullable_string(key),
            "state" => s.state = v.optional_raw_nullable_string(key),
            "country" => s.country = v.optional_raw_nullable_string(key),
            "make" => s.make = v.optional_raw_nullable_string(key),
            "model" => s.model = v.optional_raw_nullable_string(key),
            "lensModel" => s.lens_model = v.optional_raw_nullable_string(key),
            "ownerId" => s.owner_id = v.optional_uuid(key),
            "isNotInAlbum" => s.is_not_in_album = v.optional_bool(key),
            "isInAlbum" => s.is_in_album = v.optional_bool(key),
            "personIds" => s.person_ids = v.optional_regex_list(key, &PERSON_TOKEN, &PERSON_TOKEN_PATTERN),
            "tagIds" => s.tag_ids = v.optional_nullable_uuid_list(key),
            "albumIds" => s.album_ids = v.uuid_list(key, true),
            "rating" => s.rating = v.optional_nullable_int_range(key, 1, 5),
            "ocr" => s.ocr = v.optional_bounded_text(key),
            "spaceId" => s.space_id = v.optional_uuid(key),
            "spacePersonIds" => s.space_person_ids = v.uuid_list(key, true),
            "withSharedSpaces" => s.with_shared_spaces = v.optional_bool(key),
            "withDeleted" => s.with_deleted = v.optional_bool(key),
            "withExif" => s.with_exif = v.optional_bool(key),
            "size" => {
                s.size = match kind {
                    Kind::Large => v.optional_coerced_int(key, 1, 1000).unwrap_or(250),
                    Kind::Smart => v.optional_int_range(key, 1, 1000).unwrap_or(100),
                    _ => v.optional_int_range(key, 1, 1000).unwrap_or(250),
                }
            }
            "minFileSize" => s.min_file_size = v.optional_coerced_int(key, 0, i64::MAX),
            "withStacked" => s.with_stacked = v.optional_bool(key),
            "withPeople" => s.with_people = v.optional_bool(key),
            "filter" => {
                if let Some(value) = v.raw(key).cloned() {
                    v.extend_issues(filter::validate(&value).into_iter().map(|issue| issue.value));
                    structured.push(key);
                }
            }
            "id" => s.id = v.optional_uuid(key),
            "description" => s.description = v.optional_trimmed_bounded_text(key),
            "checksum" => s.checksum = v.optional_string(key),
            "originalFileName" => s.original_file_name = v.optional_trimmed_bounded_text(key),
            "originalPath" => s.original_path = v.optional_string(key),
            "previewPath" | "thumbnailPath" => {
                v.optional_string(key);
            }
            "encodedVideoPath" => s.encoded_video_path = v.optional_string(key),
            "order" => s.order = v.optional_enum(key, &ORDERS),
            "page" => s.page = v.optional_int_min(key, 1),
            "orderBy" => {
                if v.raw(key).is_some() {
                    v.object(key, |o| {
                        o.optional_enum("field", &ORDER_FIELDS);
                        o.optional_enum("direction", &ORDERS);
                    });
                    structured.push(key);
                }
            }
            "cursor" => {
                if v.optional_string_min(key, 1).is_some() {
                    structured.push(key);
                }
            }
            "query" => s.query = v.optional_trimmed_string(key),
            "queryAssetId" => s.query_asset_id = v.optional_uuid(key),
            "language" => s.language = v.optional_string(key),
            _ => unreachable!("unknown search key {key}"),
        }
    }

    // `withShapeExclusivity`, a superRefine that only runs once parsing went through.
    if !structured.is_empty() && !v.has_aborting_issue() {
        let fields = structured.join("/");
        for key in keys(kind) {
            if DEPRECATED.contains(&key) && !(kind == Kind::Smart && key == "order") && v.raw(key).is_some() {
                v.refine(key, false, &format!("Deprecated field {key} cannot be combined with {fields}"));
            }
        }
    }
    s.structured = !structured.is_empty();
    s
}

macro_rules! search_dto {
    ($name:ident, $kind:expr) => {
        pub struct $name(pub Search);

        impl Dto for $name {
            fn validate(v: &mut Validator) -> Self {
                Self(read(v, $kind))
            }
        }
    };
}

search_dto!(MetadataSearch, Kind::Metadata);
search_dto!(StatisticsSearch, Kind::Statistics);
search_dto!(RandomSearch, Kind::Random);
search_dto!(LargeAssetSearch, Kind::Large);
search_dto!(SmartSearch, Kind::Smart);
search_dto!(SmartFacets, Kind::Facets);

/// `SearchPlacesDto`.
pub struct SearchPlaces {
    pub name: String,
}

impl Dto for SearchPlaces {
    fn validate(v: &mut Validator) -> Self {
        Self { name: v.string("name") }
    }
}

/// the fields of the suggestion query dtos, in no particular dto's order.
#[derive(Clone, Debug, Default)]
pub struct Suggestions {
    pub kind: String,
    pub album_id: Option<Uuid>,
    pub country: Option<String>,
    pub state: Option<String>,
    pub city: Option<String>,
    pub person_ids: Option<Vec<String>>,
    pub tag_ids: Option<Vec<Uuid>>,
    pub rating: Option<i64>,
    pub is_favorite: Option<bool>,
    pub is_not_in_album: Option<bool>,
    pub is_in_album: Option<bool>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens_model: Option<String>,
    pub owner_id: Option<Uuid>,
    pub media_type: Option<String>,
    pub taken_after: Option<String>,
    pub taken_before: Option<String>,
    pub space_id: Option<Uuid>,
    pub with_shared_spaces: Option<bool>,
    pub include_null: Option<bool>,
}

fn read_suggestions(v: &mut Validator, keys: &[&str]) -> Suggestions {
    let mut s = Suggestions::default();
    for key in keys {
        let key = *key;
        match key {
            "type" => s.kind = v.enum_value(key, &SUGGESTION_TYPES),
            "albumId" => s.album_id = v.optional_uuid(key),
            "country" => s.country = v.optional_string(key),
            "state" => s.state = v.optional_string(key),
            "city" => s.city = v.optional_string(key),
            "personIds" => s.person_ids = v.optional_regex_array(key, &PERSON_TOKEN, &PERSON_TOKEN_PATTERN),
            "tagIds" => s.tag_ids = v.optional_uuid_array(key),
            "rating" => s.rating = v.optional_coerced_int(key, 1, 5),
            "isFavorite" => s.is_favorite = v.optional_stringbool(key),
            "isNotInAlbum" => s.is_not_in_album = v.optional_stringbool(key),
            "isInAlbum" => s.is_in_album = v.optional_stringbool(key),
            "make" => s.make = v.optional_string(key),
            "model" => s.model = v.optional_string(key),
            "lensModel" => s.lens_model = v.optional_string(key),
            "ownerId" => s.owner_id = v.optional_uuid(key),
            "mediaType" => s.media_type = v.optional_enum(key, &ASSET_TYPES),
            "takenAfter" => s.taken_after = v.optional_iso_datetime(key),
            "takenBefore" => s.taken_before = v.optional_iso_datetime(key),
            "spaceId" => s.space_id = v.optional_uuid(key),
            "withSharedSpaces" => s.with_shared_spaces = v.optional_stringbool(key),
            "includeNull" => s.include_null = v.optional_stringbool(key),
            _ => unreachable!("unknown suggestion key {key}"),
        }
    }
    s
}

/// the two `IsNotSiblingOf` pipes, each only runs once everything before it passed.
fn album_siblings(v: &mut Validator, s: &Suggestions) {
    if v.has_issues() || s.album_id.is_none() {
        return;
    }
    if s.space_id.is_some() {
        v.refine_root(false, "albumId cannot exist alongside spaceId");
    } else if s.with_shared_spaces.is_some() {
        v.refine_root(false, "albumId cannot exist alongside withSharedSpaces");
    }
}

/// `SearchSuggestionRequestDto`.
pub struct SearchSuggestions(pub Suggestions);

impl Dto for SearchSuggestions {
    fn validate(v: &mut Validator) -> Self {
        let s = read_suggestions(
            v,
            &[
                "type",
                "albumId",
                "country",
                "city",
                "state",
                "personIds",
                "tagIds",
                "rating",
                "isFavorite",
                "isNotInAlbum",
                "isInAlbum",
                "make",
                "model",
                "lensModel",
                "ownerId",
                "mediaType",
                "takenAfter",
                "takenBefore",
                "spaceId",
                "withSharedSpaces",
                "includeNull",
            ],
        );
        album_siblings(v, &s);
        Self(s)
    }
}

/// `TagSuggestionRequestDto`.
pub struct TagSuggestions(pub Suggestions);

impl Dto for TagSuggestions {
    fn validate(v: &mut Validator) -> Self {
        Self(read_suggestions(v, &["spaceId", "withSharedSpaces", "takenAfter", "takenBefore"]))
    }
}

/// `FilterSuggestionsRequestDto`.
pub struct FilterSuggestions(pub Suggestions);

impl Dto for FilterSuggestions {
    fn validate(v: &mut Validator) -> Self {
        let s = read_suggestions(
            v,
            &[
                "personIds",
                "country",
                "state",
                "city",
                "make",
                "model",
                "lensModel",
                "ownerId",
                "tagIds",
                "rating",
                "mediaType",
                "isFavorite",
                "isNotInAlbum",
                "isInAlbum",
                "takenAfter",
                "takenBefore",
                "albumId",
                "spaceId",
                "withSharedSpaces",
            ],
        );
        album_siblings(v, &s);
        Self(s)
    }
}

/// what one `POST /search/options` request computes.
pub const DIMENSIONS: [&str; 9] =
    ["availability", "total", "time", "people", "tags", "places", "cameras", "ratings", "mediaTypes"];

/// `SearchOptionsRequestDto`, its filters read into the search fields.
pub struct SearchOptions {
    pub search: Search,
    pub with_partners: Option<bool>,
    pub dimensions: Option<Vec<String>>,
}

impl Dto for SearchOptions {
    fn validate(v: &mut Validator) -> Self {
        let mut s = Search {
            person_ids: v.optional_regex_list("personIds", &PERSON_TOKEN, &PERSON_TOKEN_PATTERN),
            space_person_ids: v.uuid_list("spacePersonIds", true),
            tag_ids: v.optional_nullable_uuid_list("tagIds"),
            country: v.optional_raw_nullable_string("country"),
            state: v.optional_raw_nullable_string("state"),
            city: v.optional_raw_nullable_string("city"),
            make: v.optional_raw_nullable_string("make"),
            model: v.optional_raw_nullable_string("model"),
            lens_model: v.optional_raw_nullable_string("lensModel"),
            rating: v.optional_nullable_int_range("rating", 1, 5),
            asset_type: v.optional_enum("type", &ASSET_TYPES),
            is_favorite: v.optional_bool("isFavorite"),
            is_in_album: v.optional_bool("isInAlbum"),
            is_not_in_album: v.optional_bool("isNotInAlbum"),
            visibility: v.optional_enum("visibility", &VISIBILITIES),
            ocr: v.optional_bounded_text("ocr"),
            description: v.optional_trimmed_bounded_text("description"),
            original_file_name: v.optional_trimmed_bounded_text("originalFileName"),
            taken_after: v.optional_iso_datetime("takenAfter"),
            taken_before: v.optional_iso_datetime("takenBefore"),
            owner_id: v.optional_uuid("ownerId"),
            album_ids: v.uuid_list("albumIds", true),
            space_id: v.optional_uuid("spaceId"),
            with_shared_spaces: v.optional_bool("withSharedSpaces"),
            ..Default::default()
        };
        let with_partners = v.optional_bool("withPartners");
        s.with_stacked = v.optional_bool("withStacked");
        s.query = v.optional_trimmed_string("query");
        s.query_asset_id = v.optional_uuid("queryAssetId");
        s.language = v.optional_string("language");
        let dimensions = v.enum_list("dimensions", &DIMENSIONS, true);
        Self { search: s, with_partners, dimensions }
    }
}
