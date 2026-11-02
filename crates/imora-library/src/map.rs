//! `/map` and gallery's `/gallery/map`, ports of `MapService` and `getFilteredMapMarkers`.

use serde_json::{Value, json};
use uuid::Uuid;

use imora_assets::reverse_geocode;
use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
};

use crate::{
    search::{
        asset_filter::{self, AssetFilter},
        builder::{self, Options, Visibility},
        date, space_scope, timeline_spaces, wrap,
    },
    timeline::{PERSON_TOKEN, PERSON_TOKEN_PATTERN, sharing_partners},
};

/// `MapMarkerDto`.
pub struct MapMarkers {
    is_archived: Option<bool>,
    is_favorite: Option<bool>,
    file_created_after: Option<String>,
    file_created_before: Option<String>,
    with_partners: Option<bool>,
    with_shared_albums: Option<bool>,
    with_shared_spaces: Option<bool>,
}

impl Dto for MapMarkers {
    fn validate(v: &mut Validator) -> Self {
        Self {
            is_archived: v.optional_stringbool("isArchived"),
            is_favorite: v.optional_stringbool("isFavorite"),
            file_created_after: v.optional_iso_datetime("fileCreatedAfter"),
            file_created_before: v.optional_iso_datetime("fileCreatedBefore"),
            with_partners: v.optional_stringbool("withPartners"),
            with_shared_albums: v.optional_stringbool("withSharedAlbums"),
            with_shared_spaces: v.optional_stringbool("withSharedSpaces"),
        }
    }
}

/// `MapReverseGeocodeDto`.
pub struct ReverseGeocode {
    lat: f64,
    lon: f64,
}

impl Dto for ReverseGeocode {
    fn validate(v: &mut Validator) -> Self {
        Self {
            lat: v.coerced_number("lat", -90.0, 90.0, false).unwrap_or_default(),
            lon: v.coerced_number("lon", -180.0, 180.0, false).unwrap_or_default(),
        }
    }
}

/// `FilteredMapMarkerDto`, fields in the order gallery declares them.
pub struct FilteredMarkers {
    person_ids: Option<Vec<String>>,
    tag_ids: Option<Vec<Uuid>>,
    space_id: Option<Uuid>,
    make: Option<String>,
    model: Option<String>,
    rating: Option<f64>,
    media_type: Option<String>,
    taken_after: Option<String>,
    taken_before: Option<String>,
    is_favorite: Option<bool>,
    is_not_in_album: Option<bool>,
    is_in_album: Option<bool>,
    original_file_name: Option<String>,
    description: Option<String>,
    ocr: Option<String>,
    city: Option<String>,
    country: Option<String>,
    lens_model: Option<String>,
    state: Option<String>,
    owner_id: Option<Uuid>,
    album_id: Option<Uuid>,
    with_shared_spaces: Option<bool>,
}

impl Dto for FilteredMarkers {
    fn validate(v: &mut Validator) -> Self {
        Self {
            person_ids: v.optional_regex_array("personIds", &PERSON_TOKEN, &PERSON_TOKEN_PATTERN),
            tag_ids: v.optional_uuid_array("tagIds"),
            space_id: v.optional_uuid("spaceId"),
            make: v.optional_string("make"),
            model: v.optional_string("model"),
            rating: v.coerced_number("rating", 1.0, 5.0, true),
            media_type: v.optional_enum("type", &["IMAGE", "VIDEO"]),
            taken_after: v.optional_iso_datetime("takenAfter"),
            taken_before: v.optional_iso_datetime("takenBefore"),
            is_favorite: v.optional_stringbool("isFavorite"),
            is_not_in_album: v.optional_stringbool("isNotInAlbum"),
            is_in_album: v.optional_stringbool("isInAlbum"),
            original_file_name: v.optional_bounded_text("originalFileName"),
            description: v.optional_bounded_text("description"),
            ocr: v.optional_bounded_text("ocr"),
            city: v.optional_string("city"),
            country: v.optional_string("country"),
            lens_model: v.optional_string("lensModel"),
            state: v.optional_string("state"),
            owner_id: v.optional_uuid("ownerId"),
            album_id: v.optional_uuid("albumId"),
            with_shared_spaces: v.optional_stringbool("withSharedSpaces"),
        }
    }
}

const MARKER_COLUMNS: &str = r#""asset_exif"."latitude" as "lat", "asset_exif"."longitude" as "lon", "asset_exif"."city", "asset_exif"."state", "asset_exif"."country""#;

/// `AlbumRepository.getAllIds`: the albums the user belongs to.
async fn album_ids(db: &mut imora_core::db::Db, user: Uuid) -> ApiResult<Vec<Uuid>> {
    let mut sql = Sql::default();
    let user = sql.param(user);
    sql.push(&format!(
        r#"select "album"."id" from "album" inner join "album_user" on "album_user"."albumId" = "album"."id" and "album_user"."userId" = {user}::uuid where "album"."deletedAt" is null order by "album"."createdAt" desc"#
    ));
    sql.uuids_column(db).await
}

fn in_list(sql: &mut Sql, ids: &[Uuid]) -> String {
    ids.iter().map(|id| format!("{}::uuid", sql.param(id))).collect::<Vec<_>>().join(", ")
}

/// `MapService.getMapMarkers`.
pub async fn markers(db: &mut imora_core::db::Db, auth: &AuthContext, dto: MapMarkers) -> ApiResult<Value> {
    let me = auth.user.id;
    let mut owners = vec![me];
    if dto.with_partners == Some(true) {
        owners.extend(sharing_partners(db, me, false).await?);
    }
    let albums = if dto.with_shared_albums == Some(true) { album_ids(db, me).await? } else { Vec::new() };
    let wants_spaces =
        (dto.with_shared_spaces == Some(true) || dto.with_shared_albums == Some(true)) && dto.is_favorite != Some(true);
    timeline_spaces(db, auth, wants_spaces).await?;

    let mut sql = Sql::default();
    let mut conditions = vec![r#""asset"."deletedAt" is null"#.to_string()];
    if dto.is_archived == Some(true) {
        let (timeline, user, archive) = (sql.param("timeline"), sql.param(me), sql.param("archive"));
        conditions.push(format!(
            r#"("asset"."visibility" = {timeline}::asset_visibility_enum or ("asset"."ownerId" = {user}::uuid and "asset"."visibility" = {archive}::asset_visibility_enum))"#
        ));
    } else {
        conditions.push(format!(r#""asset"."visibility" = {}::asset_visibility_enum"#, sql.param("timeline")));
    }
    if let Some(favorite) = dto.is_favorite {
        conditions.push(format!(r#""isFavorite" = {}::bool"#, sql.param(favorite)));
    }
    if let Some(after) = date(&dto.file_created_after) {
        conditions.push(format!(r#""fileCreatedAt" >= {}::timestamptz"#, sql.param(after)));
    }
    if let Some(before) = date(&dto.file_created_before) {
        conditions.push(format!(r#""fileCreatedAt" <= {}::timestamptz"#, sql.param(before)));
    }
    let mut scope = vec![format!(r#""ownerId" in ({})"#, in_list(&mut sql, &owners))];
    if !albums.is_empty() {
        let album_list = in_list(&mut sql, &albums);
        let owner_list = in_list(&mut sql, &owners);
        scope.push(format!(
            r#"(exists (select from "album_asset" where "asset"."id" = "album_asset"."assetId" and "album_asset"."albumId" in ({album_list})) and "ownerId" in ({owner_list}))"#
        ));
    }
    conditions.push(format!("({})", scope.join(" or ")));
    let query = format!(
        r#"select "id", {MARKER_COLUMNS} from "asset" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId" and "asset_exif"."latitude" is not null and "asset_exif"."longitude" is not null where {} order by "fileCreatedAt" desc"#,
        conditions.join(" and ")
    );
    wrap(&mut sql, &query);
    Ok(sql.json_rows(db).await?.into())
}

/// `MapService.reverseGeocode`, always one place, empty fields when nothing is near.
pub async fn reverse(db: &mut imora_core::db::Db, dto: ReverseGeocode) -> ApiResult<Value> {
    let [country, state, city] = reverse_geocode(db, dto.lat, dto.lon).await?;
    Ok(json!([{ "country": country, "state": state, "city": city }]))
}

/// `SharedSpaceService.getFilteredMapMarkers` for callers outside shared spaces.
pub async fn filtered(db: &mut imora_core::db::Db, auth: &AuthContext, dto: FilteredMarkers) -> ApiResult<Value> {
    if dto.space_id.is_some() && dto.album_id.is_some() {
        return Err(ApiError::bad_request("Cannot use both spaceId and albumId"));
    }
    if let Some(space) = dto.space_id {
        space_scope(db, auth, space).await?;
    }
    if let Some(album) = dto.album_id {
        access::require(db, auth, Permission::AlbumRead, &[album]).await?;
    }

    let widens = dto.with_shared_spaces == Some(true) && dto.is_favorite != Some(true);
    let tokens: Vec<String> =
        dto.person_ids.clone().unwrap_or_default().into_iter().filter(|t| !t.is_empty()).collect();
    let scoped = tokens.iter().any(|token| token.contains(':'));
    timeline_spaces(db, auth, widens || (dto.with_shared_spaces == Some(true) && scoped)).await?;

    let (person_ids, identity_ids, force_empty) = if scoped {
        let resolved =
            imora_people::resolve_person_tokens(db, auth.user.id, &tokens, dto.with_shared_spaces == Some(true))
                .await?;
        (resolved.person_ids, resolved.identity_ids, resolved.inaccessible)
    } else {
        (tokens.iter().filter_map(|token| token.parse().ok()).collect(), Vec::new(), false)
    };

    // node-postgres sends numbers as text, postgres reads a fractional rating as an integer and fails.
    if dto.rating.is_some_and(|rating| rating.fract() != 0.0) {
        return Err(ApiError::internal("invalid input syntax for type integer"));
    }

    let options = Options {
        user_ids: dto.album_id.is_none().then(|| vec![auth.user.id]),
        album_access_is_boundary: dto.album_id.is_some(),
        person_ids,
        identity_ids,
        force_empty,
        tag_ids: dto.tag_ids.clone().map(Some),
        make: dto.make.clone().map(Some),
        model: dto.model.clone().map(Some),
        rating: dto.rating.map(|rating| Some(rating as i64)),
        description: dto.description.clone(),
        original_file_name: dto.original_file_name.clone(),
        ocr: dto.ocr.clone(),
        asset_type: dto.media_type.clone(),
        taken_after: date(&dto.taken_after),
        taken_before: date(&dto.taken_before),
        is_favorite: dto.is_favorite,
        is_not_in_album: dto.is_not_in_album == Some(true),
        is_in_album: dto.is_in_album == Some(true),
        city: dto.city.clone().map(Some),
        country: dto.country.clone().map(Some),
        lens_model: dto.lens_model.clone().map(Some),
        state: dto.state.clone().map(Some),
        owner_id: dto.owner_id,
        album_ids: dto.album_id.into_iter().collect(),
        visibility: Some(if dto.album_id.is_some() {
            Visibility::TimelineOrArchive
        } else {
            Visibility::Exact("timeline".into())
        }),
        ..Default::default()
    };

    // the panel's taken, place, camera and rating filters come from the shared predicate.
    let mut sql = Sql::default();
    let mut built = builder::build(&mut sql, &asset_filter::without_filter(&options));
    built.conditions.extend(AssetFilter::of(&options).conditions(&mut sql));
    built.join(builder::EXIF_JOIN.into());
    built.conditions.push(r#""asset_exif"."latitude" is not null"#.into());
    built.conditions.push(r#""asset_exif"."longitude" is not null"#.into());
    let mut selects = built.selects.clone();
    selects.push(format!(r#""asset"."id", {MARKER_COLUMNS}"#));
    let query = format!("select {} {}", selects.join(", "), built.sql_tail());
    wrap(&mut sql, &query);
    let rows = sql.json_rows(db).await?;
    // the service maps each row to its own object, missing places become null.
    Ok(rows
        .iter()
        .map(|row| {
            json!({
                "id": row["id"], "lat": row["lat"], "lon": row["lon"],
                "city": row["city"], "state": row["state"], "country": row["country"]})
        })
        .collect::<Vec<_>>()
        .into())
}
