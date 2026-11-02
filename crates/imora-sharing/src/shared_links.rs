//! gallery's shared links: `shared-link.service.ts` on top of the sql of
//! `shared-link.repository.ts`. links created from a shared space are refused,
//! spaces are not implemented.

use std::collections::HashSet;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission, SHARED_LINK_ASSET_SERVABLE},
    asset_response::{MapOptions, map_asset, map_user},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
};
use imora_js as js;

pub const TYPES: [&str; 2] = ["ALBUM", "INDIVIDUAL"];

// requests.

pub struct SharedLinkSearch {
    pub album_id: Option<Uuid>,
    pub id: Option<Uuid>,
}

impl Dto for SharedLinkSearch {
    fn validate(v: &mut Validator) -> Self {
        Self { album_id: v.optional_uuid("albumId"), id: v.optional_uuid("id") }
    }
}

pub struct SharedLinkCreate {
    pub kind: String,
    pub asset_ids: Option<Vec<Uuid>>,
    pub album_id: Option<Uuid>,
    pub description: Option<Option<String>>,
    pub password: Option<Option<String>>,
    pub slug: Option<Option<String>>,
    pub expires_at: Option<Option<String>>,
    pub allow_upload: Option<bool>,
    pub allow_download: Option<bool>,
    pub show_metadata: Option<bool>,
    pub space_id: Option<Uuid>,
}

impl Dto for SharedLinkCreate {
    fn validate(v: &mut Validator) -> Self {
        let dto = Self {
            kind: v.enum_value("type", &TYPES),
            asset_ids: v.uuid_list("assetIds", true),
            album_id: v.optional_uuid("albumId"),
            description: v.optional_raw_nullable_string("description"),
            password: v.optional_raw_nullable_string("password"),
            slug: v.optional_raw_nullable_string("slug"),
            expires_at: v.optional_nullable_iso_datetime("expiresAt"),
            allow_upload: v.optional_bool("allowUpload"),
            allow_download: v.optional_bool("allowDownload"),
            show_metadata: v.optional_bool("showMetadata"),
            space_id: v.optional_uuid("spaceId"),
        };

        if !v.has_aborting_issue() {
            // the refinement sees the input, invalid ids included.
            let has_assets = v.raw("assetIds").and_then(Value::as_array).is_some_and(|ids| !ids.is_empty());
            let has_album = v.raw("albumId").and_then(Value::as_str).is_some_and(|id| !id.is_empty());
            match dto.kind.as_str() {
                "ALBUM" => {
                    v.refine_object(has_album, "albumId is required for type ALBUM");
                    v.refine_object(!has_assets, "assetIds can only be used with type INDIVIDUAL");
                }
                "INDIVIDUAL" => {
                    v.refine_object(has_assets, "assetIds are required for type INDIVIDUAL");
                    v.refine_object(!has_album, "albumId can only be used with type ALBUM");
                }
                _ => {}
            }
        }
        dto
    }
}

pub struct SharedLinkEdit {
    pub description: Option<Option<String>>,
    pub password: Option<Option<String>>,
    pub slug: Option<Option<String>>,
    pub expires_at: Option<Option<String>>,
    pub allow_upload: Option<bool>,
    pub allow_download: Option<bool>,
    pub show_metadata: Option<bool>,
}

impl Dto for SharedLinkEdit {
    fn validate(v: &mut Validator) -> Self {
        Self {
            description: v.optional_raw_nullable_string("description"),
            password: v.optional_raw_nullable_string("password"),
            slug: v.optional_raw_nullable_string("slug"),
            expires_at: v.optional_nullable_iso_datetime("expiresAt"),
            allow_upload: v.optional_bool("allowUpload"),
            allow_download: v.optional_bool("allowDownload"),
            show_metadata: v.optional_bool("showMetadata"),
        }
    }
}

pub struct SharedLinkLogin {
    pub password: String,
}

impl Dto for SharedLinkLogin {
    fn validate(v: &mut Validator) -> Self {
        Self { password: v.string("password") }
    }
}

pub struct AssetIds {
    pub asset_ids: Vec<Uuid>,
}

impl Dto for AssetIds {
    fn validate(v: &mut Validator) -> Self {
        Self { asset_ids: v.uuid_list("assetIds", false).unwrap_or_default() }
    }
}

// mapping.

/// `a timestamp column formatted like javascript `Date.toISOString`.
fn iso(expression: &str) -> String {
    format!(r#"to_char(({expression}) at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"')"#)
}

/// `shared_link.*` with the dates a javascript `Date` would print.
fn link_columns() -> String {
    format!(
        r#""shared_link".*, {} as "createdAtIso", {} as "expiresAtIso""#,
        iso(r#""shared_link"."createdAt""#),
        iso(r#""shared_link"."expiresAt""#)
    )
}

/// the url safe base64 of a bytea rendered by `to_json`.
fn key_of(link: &Value) -> String {
    let hex = link["key"].as_str().and_then(|k| k.get(2..)).unwrap_or_default();
    let bytes: Vec<u8> = hex
        .as_bytes()
        .chunks(2)
        .map_while(|pair| std::str::from_utf8(pair).ok().and_then(|p| u8::from_str_radix(p, 16).ok()))
        .collect();
    URL_SAFE_NO_PAD.encode(bytes)
}

/// `mapAlbum` on the album a link loaded, with `shared` and `hasSharedLink` forced on.
/// the album owner is left out for visitors.
fn map_album(album: &Value, redact_owner: bool) -> Value {
    let mut out = Map::new();
    out.insert("albumName".into(), album["albumName"].clone());
    out.insert("description".into(), album["description"].as_str().unwrap_or_default().into());
    out.insert("albumThumbnailAssetId".into(), album["albumThumbnailAssetId"].clone());
    out.insert("createdAt".into(), album["createdAt"].clone());
    out.insert("updatedAt".into(), album["updatedAt"].clone());
    out.insert("id".into(), album["id"].clone());
    let users = match album["albumUsers"].as_array() {
        Some(users) if !redact_owner => {
            users.iter().map(|u| json!({ "user": map_user(&u["user"]), "role": u["role"] })).collect()
        }
        _ => Vec::new(),
    };
    out.insert("albumUsers".into(), users.into());
    out.insert("shared".into(), true.into());
    out.insert("hasSharedLink".into(), true.into());

    let span = &album["assets"];
    let (mut start, mut end) = (span["first"].as_str(), span["last"].as_str());
    if let (Some(s), Some(e)) = (start, end)
        && s > e
    {
        (start, end) = (end, start);
    }
    if let Some(start) = start {
        out.insert("startDate".into(), start.into());
    }
    if let Some(end) = end {
        out.insert("endDate".into(), end.into());
    }
    out.insert("assetCount".into(), span["count"].as_i64().unwrap_or(0).into());
    out.insert("isActivityEnabled".into(), album["isActivityEnabled"].clone());
    out.insert("order".into(), album["order"].clone());
    Value::Object(out)
}

/// `mapSharedLink`.
fn map_link(link: &Value, options: &MapOptions) -> Value {
    let assets: Vec<Value> = link["assets"]
        .as_array()
        .map(|a| a.iter().map(|asset| map_asset(asset, options)).collect())
        .unwrap_or_default();

    let mut out = Map::new();
    out.insert("id".into(), link["id"].clone());
    out.insert("description".into(), link["description"].clone());
    out.insert("password".into(), link["password"].clone());
    out.insert("userId".into(), link["userId"].clone());
    out.insert("key".into(), key_of(link).into());
    out.insert("type".into(), link["type"].clone());
    out.insert("createdAt".into(), link["createdAtIso"].clone());
    out.insert("expiresAt".into(), link["expiresAtIso"].clone());
    out.insert("assets".into(), assets.into());
    if link["album"].is_object() {
        out.insert("album".into(), map_album(&link["album"], options.redact_owner));
    }
    out.insert("allowUpload".into(), link["allowUpload"].clone());
    out.insert("allowDownload".into(), link["allowDownload"].clone());
    out.insert("showMetadata".into(), link["showExif"].clone());
    out.insert("slug".into(), link["slug"].clone());
    Value::Object(out)
}

const FULL: MapOptions =
    MapOptions { strip_metadata: false, redact_owner: false, viewer: None, with_stack: false, shared_link: false };

// queries.

const EXIF: &str = r#"(select "asset_exif"."assetId", "asset_exif"."autoStackId", "asset_exif"."bitsPerSample",
    "asset_exif"."city", "asset_exif"."colorspace", "asset_exif"."country", "asset_exif"."dateTimeOriginal",
    "asset_exif"."description", "asset_exif"."exifImageHeight", "asset_exif"."exifImageWidth", "asset_exif"."exposureTime",
    "asset_exif"."fileSizeInByte", "asset_exif"."fNumber", "asset_exif"."focalLength", "asset_exif"."fps", "asset_exif"."iso",
    "asset_exif"."latitude", "asset_exif"."lensModel", "asset_exif"."livePhotoCID", "asset_exif"."longitude",
    "asset_exif"."make", "asset_exif"."model", "asset_exif"."modifyDate", "asset_exif"."orientation",
    "asset_exif"."profileDescription", "asset_exif"."projectionType", "asset_exif"."rating", "asset_exif"."state",
    "asset_exif"."tags", "asset_exif"."timeZone"
  from "asset_exif" where "asset_exif"."assetId" = "asset"."id")"#;

const ALBUM_OWNER: &str = r#"(select coalesce(json_agg(agg), '[]') from (
    select "album_user"."role", (select to_json(obj) from (select "user"."id", "user"."name", "user"."email",
      "user"."avatarColor", "user"."profileImagePath", "user"."profileChangedAt") as obj) as "user"
    from "album_user" inner join "user" on "user"."id" = "album_user"."userId"
    where "album_user"."role" = 'owner' and "album_user"."albumId" = "album"."id"
  ) as agg)"#;

/// `withSharedAssets`: the servable assets of a link, oldest first.
fn shared_assets(exif: bool, limit: Option<u32>) -> String {
    let (join, column) = if exif {
        (format!(r#" inner join lateral {EXIF} as "exifInfo" on true"#), r#", to_json("exifInfo") as "exifInfo""#)
    } else {
        (String::new(), "")
    };
    let limit = limit.map(|n| format!(" limit {n}")).unwrap_or_default();
    format!(
        r#"(select coalesce(json_agg(agg), '[]') from (
          select "asset".*, coalesce((select "asset_video_trim"."duration" from "asset_video_trim" where "asset_video_trim"."assetId" = "asset"."id"), "asset"."duration") as "projectedDuration"{column} from "shared_link_asset"
          inner join "asset" on "asset"."id" = "shared_link_asset"."assetId"{join}
          where "shared_link"."id" = "shared_link_asset"."sharedLinkId" and "asset"."deletedAt" is null
            and {SHARED_LINK_ASSET_SERVABLE}
          order by "asset"."fileCreatedAt" asc{limit}
        ) as agg)"#
    )
}

/// `get`: the album of the link is loaded with what `mapAlbum` reads of its assets,
/// the count and the local dates of the first and last asset by file creation date.
fn get_sql(sql: &mut Sql, user: Uuid, id: Uuid) {
    let (id, user) = (sql.param(id), sql.param(user));
    sql.push(&format!(
        r#"select row_to_json(t)::text from (
        select {columns}, {assets} as "assets", to_json("album") as "album"
        from "shared_link"
        left join "shared_link_space" on "shared_link_space"."sharedLinkId" = "shared_link"."id"
        left join lateral (
          select "album".*, (
            select case when count(*) = 0 then null else json_build_object(
              'count', count(*),
              'first', (array_agg(to_json("asset"."localDateTime") #>> '{{}}' order by "asset"."fileCreatedAt" asc))[1],
              'last', (array_agg(to_json("asset"."localDateTime") #>> '{{}}' order by "asset"."fileCreatedAt" asc))[count(*)]
            ) end
            from (
              select "album_asset"."assetId" as "assetId" from "album_asset" where "album_asset"."albumId" = "album"."id"
              union
              select "album_space_asset"."assetId" as "assetId" from "album_space_asset"
              inner join "shared_space_album" on "shared_space_album"."albumId" = "album_space_asset"."albumId"
                and "shared_space_album"."spaceId" = "album_space_asset"."spaceId"
              inner join "asset" on "asset"."id" = "album_space_asset"."assetId"
              where "asset"."visibility" in ('archive', 'timeline') and "album_space_asset"."albumId" = "album"."id"
                and "album_space_asset"."spaceId" = "shared_link_space"."spaceId"
                and exists (select 1 as "exists" from "shared_space_member"
                  where "shared_space_member"."spaceId" = "shared_link_space"."spaceId" and "shared_space_member"."userId" = "shared_link"."userId"
                    and "shared_space_member"."role" in ('owner', 'editor'))
            ) as "album_members"
            inner join "asset" on "album_members"."assetId" = "asset"."id" and "asset"."deletedAt" is null
            inner join "asset_exif" on "asset_exif"."assetId" = "asset"."id"
          ) as "assets", {ALBUM_OWNER} as "albumUsers"
          from "album"
          where "album"."id" = "shared_link"."albumId" and "album"."deletedAt" is null
        ) as "album" on true
        where "shared_link"."id" = {id}::uuid and "shared_link"."userId" = {user}::uuid
          and ("shared_link"."type" = 'INDIVIDUAL' or "album"."id" is not null)
        order by "shared_link"."createdAt" desc
        limit 1
      ) as t"#,
        columns = link_columns(),
        assets = shared_assets(true, None),
    ));
}

async fn find(db: &mut imora_core::db::Db, user: Uuid, id: Uuid) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    get_sql(&mut sql, user, id);
    sql.text(db).await?.map(|text| serde_json::from_str(&text).map_err(ApiError::from)).transpose()
}

async fn find_or_fail(db: &mut imora_core::db::Db, user: Uuid, id: Uuid) -> ApiResult<Value> {
    find(db, user, id).await?.ok_or_else(|| ApiError::bad_request("Shared link not found"))
}

/// `getSharedLinks`: a link with every asset it holds, as saved.
async fn saved(db: &mut imora_core::db::Db, id: Uuid) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(
        r#"select row_to_json(t)::text from (
        select {columns}, coalesce(json_agg("assets") filter (where "assets"."id" is not null), '[]') as "assets"
        from "shared_link"
        left join "shared_link_asset" on "shared_link_asset"."sharedLinkId" = "shared_link"."id"
        left join lateral (
          select "asset".*, coalesce((select "asset_video_trim"."duration" from "asset_video_trim" where "asset_video_trim"."assetId" = "asset"."id"), "asset"."duration") as "projectedDuration" from "asset" inner join lateral {EXIF} as "exifInfo" on true
          where "asset"."id" = "shared_link_asset"."assetId"
        ) as "assets" on true
        where "shared_link"."id" = {id}::uuid
        group by "shared_link"."id"
      ) as t"#,
        columns = link_columns(),
    ));
    let text = sql.text(db).await?.ok_or_else(|| ApiError::internal("shared link vanished"))?;
    Ok(serde_json::from_str(&text)?)
}

// service.

pub async fn get_all(db: &mut imora_core::db::Db, auth: &AuthContext, dto: SharedLinkSearch) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let user = sql.param(auth.user.id);
    let mut filters = String::new();
    if let Some(album) = dto.album_id {
        filters.push_str(&format!(r#" and "shared_link"."albumId" = {}::uuid"#, sql.param(album)));
    }
    if let Some(id) = dto.id {
        filters.push_str(&format!(r#" and "shared_link"."id" = {}::uuid"#, sql.param(id)));
    }
    sql.push(&format!(
        r#"select row_to_json(t)::text from (
        select {columns}, {assets} as "assets", to_json("album") as "album"
        from "shared_link"
        left join "shared_link_space" on "shared_link_space"."sharedLinkId" = "shared_link"."id"
        left join lateral (
          select "album".*, {ALBUM_OWNER} as "albumUsers"
          from "album"
          where "album"."id" = "shared_link"."albumId" and "album"."deletedAt" is null
        ) as "album" on true
        where "shared_link"."userId" = {user}::uuid and ("shared_link"."type" = 'INDIVIDUAL' or "album"."id" is not null){filters}
        order by "shared_link"."createdAt" desc
      ) as t"#,
        columns = link_columns(),
        assets = shared_assets(false, Some(1)),
    ));

    let mut links = Vec::new();
    for row in sql.text_rows(db).await? {
        if let Some(text) = row.into_iter().next().flatten() {
            let link: Value = serde_json::from_str(&text)?;
            links.push(map_link(&link, &FULL));
        }
    }
    Ok(links.into())
}

pub async fn get(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    Ok(map_link(&find_or_fail(db, auth.user.id, id).await?, &FULL))
}

/// `getMetadataTags`: the title, description and image address of a link without a password.
pub async fn metadata_tags(
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    domain: &str,
) -> ApiResult<Option<[String; 3]>> {
    let Some(shared) = auth.shared_link.as_ref().filter(|link| !link.has_password) else {
        return Ok(None);
    };
    let link = find_or_fail(db, auth.user.id, shared.id).await?;
    let assets = link["assets"].as_array().map_or(0, Vec::len);
    let album = link["album"].as_object();
    let asset_id =
        album.and_then(|album| album["albumThumbnailAssetId"].as_str()).or_else(|| link["assets"][0]["id"].as_str());
    let count = if assets > 0 { assets as i64 } else { link["album"]["assets"]["count"].as_i64().unwrap_or(0) };
    let path = match asset_id {
        Some(id) => format!("/api/assets/{id}/thumbnail?key={}", key_of(&link)),
        None => "/feature-panel.png".into(),
    };
    let title = album.and_then(|album| album["albumName"].as_str()).unwrap_or("Public Share").to_string();
    let description = link["description"]
        .as_str()
        .filter(|d| !d.is_empty())
        .map_or_else(|| format!("{count} shared photos & videos"), str::to_string);
    let image = url::Url::parse(domain).and_then(|base| base.join(&path)).map(String::from).unwrap_or(path);
    Ok(Some([title, description, image]))
}

/// what an anonymous visitor sees: metadata as the link allows, owners redacted.
fn visitor_view(link: &Value) -> Value {
    let strip = link["showExif"] != Value::Bool(true);
    map_link(link, &MapOptions { strip_metadata: strip, redact_owner: true, ..Default::default() })
}

/// the cookie token proving a visitor typed the password, `asToken`.
pub fn token(id: &str, password: &str) -> String {
    use base64::engine::general_purpose::STANDARD;
    STANDARD.encode(Sha256::digest(format!("{id}-{password}")))
}

pub async fn get_mine(db: &mut imora_core::db::Db, auth: &AuthContext, tokens: &[String]) -> ApiResult<Value> {
    let Some(shared) = &auth.shared_link else {
        return Err(ApiError::forbidden("Forbidden"));
    };
    let link = find_or_fail(db, auth.user.id, shared.id).await?;
    if let Some(password) = link["password"].as_str() {
        let id = link["id"].as_str().unwrap_or_default();
        if !tokens.iter().any(|t| *t == token(id, password)) {
            return Err(ApiError::unauthorized("Password required"));
        }
    }
    Ok(visitor_view(&link))
}

/// `login`, the mapped link and the token to add to the visitor's cookie.
pub async fn login(
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    dto: SharedLinkLogin,
) -> ApiResult<(Value, String)> {
    let Some(shared) = &auth.shared_link else {
        return Err(ApiError::forbidden("Forbidden"));
    };
    let link = find_or_fail(db, auth.user.id, shared.id).await?;
    let password = link["password"].as_str().unwrap_or_default();
    if password.is_empty() {
        return Err(ApiError::bad_request("Shared link is not password protected"));
    }
    if password != dto.password {
        return Err(ApiError::unauthorized("Invalid password"));
    }
    let token = token(link["id"].as_str().unwrap_or_default(), password);
    Ok((visitor_view(&link), token))
}

/// a nullable text parameter, `null` when absent.
fn nullable(sql: &mut Sql, value: Option<&str>) -> String {
    value.map_or_else(|| "null".into(), |v| sql.param(v))
}

fn slug_error(error: String) -> ApiError {
    if error.contains("shared_link_slug_uq") {
        tracing::debug!("shared link with this slug already exists");
        ApiError::bad_request("Failed to save shared link")
    } else {
        ApiError::internal(error)
    }
}

pub async fn create(db: &mut imora_core::db::Db, auth: &AuthContext, dto: SharedLinkCreate) -> ApiResult<Value> {
    if let Some(space) = dto.space_id {
        require_space_editor(db, auth, space).await?;
        return Err(ApiError::internal("shared links created from a shared space are not implemented"));
    }

    let asset_ids = dto.asset_ids.clone().unwrap_or_default();
    match dto.kind.as_str() {
        "ALBUM" => {
            let album = dto.album_id.ok_or_else(|| ApiError::bad_request("Invalid albumId"))?;
            access::require(db, auth, Permission::AlbumShare, &[album]).await?;
        }
        _ => {
            if asset_ids.is_empty() {
                return Err(ApiError::bad_request("Invalid assetIds"));
            }
            access::require(db, auth, Permission::AssetShare, &asset_ids).await?;
        }
    }

    let key: [u8; 50] = rand::random();
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    let show_exif = dto.show_metadata.unwrap_or(true);
    let allow_download = if dto.show_metadata == Some(false) { false } else { dto.allow_download.unwrap_or(true) };
    let expires_at = dto.expires_at.flatten().filter(|d| !d.is_empty()).and_then(|d| js::parse_date(&d));

    let mut sql = Sql::default();
    let columns = [
        format!("decode({}, 'hex')", sql.param(hex)),
        format!("{}::uuid", sql.param(auth.user.id)),
        sql.param(&dto.kind),
        dto.album_id.map_or_else(|| "null".into(), |id| format!("{}::uuid", sql.param(id))),
        nullable(&mut sql, dto.description.flatten().filter(|d| !d.is_empty()).as_deref()),
        nullable(&mut sql, dto.password.flatten().as_deref()),
        expires_at.map_or_else(|| "null".into(), |d| format!("{}::timestamptz", sql.param(d))),
        format!("{}::boolean", sql.param(dto.allow_upload.unwrap_or(true))),
        format!("{}::boolean", sql.param(allow_download)),
        format!("{}::boolean", sql.param(show_exif)),
        nullable(&mut sql, dto.slug.flatten().filter(|s| !s.is_empty()).as_deref()),
    ];
    sql.push(&format!(
        r#"insert into "shared_link" ("key", "userId", "type", "albumId", "description", "password", "expiresAt",
          "allowUpload", "allowDownload", "showExif", "slug") values ({}) returning "id""#,
        columns.join(", ")
    ));
    let mut rows = sql.try_text_rows(db).await.map_err(slug_error)?;
    let id: Uuid = rows
        .pop()
        .and_then(|row| row.into_iter().next().flatten())
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| ApiError::internal("shared link insert returned nothing"))?;

    insert_assets(db, id, &asset_ids).await?;
    Ok(map_link(&saved(db, id).await?, &FULL))
}

/// `requireSpaceEditor`, the only part of space links that can be answered without spaces.
async fn require_space_editor(db: &mut imora_core::db::Db, auth: &AuthContext, space: Uuid) -> ApiResult<()> {
    let mut sql = Sql::default();
    let (space, user) = (sql.param(space), sql.param(auth.user.id));
    sql.push(&format!(
        r#"select "userId" from shared_space_member where "spaceId" = {space}::uuid and "userId" = {user}::uuid
          and role in ('owner', 'editor')"#
    ));
    if sql.uuids_column(db).await?.is_empty() {
        return Err(ApiError::bad_request("Not found or no shared space editor access"));
    }
    Ok(())
}

async fn insert_assets(db: &mut imora_core::db::Db, link: Uuid, assets: &[Uuid]) -> ApiResult<()> {
    if assets.is_empty() {
        return Ok(());
    }
    let mut sql = Sql::default();
    let (link, ids) = (sql.param(link), sql.uuids(assets));
    sql.push(&format!(
        r#"insert into "shared_link_asset" ("assetId", "sharedLinkId") select unnest({ids}), {link}::uuid"#
    ));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

/// the no-op update gallery runs after changing assets, which rounds the dates it read to milliseconds.
async fn touch(db: &mut imora_core::db::Db, link: Uuid) -> ApiResult<()> {
    let mut sql = Sql::default();
    let id = sql.param(link);
    sql.push(&format!(
        r#"update "shared_link" set "createdAt" = date_trunc('milliseconds', "createdAt"),
          "expiresAt" = date_trunc('milliseconds', "expiresAt") where "id" = {id}::uuid"#
    ));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

pub async fn update(
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    id: Uuid,
    dto: SharedLinkEdit,
) -> ApiResult<Value> {
    find_or_fail(db, auth.user.id, id).await?;

    let mut sql = Sql::default();
    let mut sets = vec![format!(r#""userId" = {}::uuid"#, sql.param(auth.user.id))];
    if let Some(description) = &dto.description {
        sets.push(format!(r#""description" = {}"#, nullable(&mut sql, description.as_deref())));
    }
    if let Some(password) = &dto.password {
        sets.push(format!(r#""password" = {}"#, nullable(&mut sql, password.as_deref())));
    }
    if let Some(expires_at) = &dto.expires_at {
        let value = expires_at.as_deref().and_then(js::parse_date);
        sets.push(format!(
            r#""expiresAt" = {}"#,
            value.map_or_else(|| "null".into(), |d| format!("{}::timestamptz", sql.param(d)))
        ));
    }
    for (column, value) in
        [("allowUpload", dto.allow_upload), ("allowDownload", dto.allow_download), ("showExif", dto.show_metadata)]
    {
        if let Some(value) = value {
            sets.push(format!(r#""{column}" = {}::boolean"#, sql.param(value)));
        }
    }
    // `slug: dto.slug || null` clears the slug whenever it is not sent.
    let slug = dto.slug.flatten().filter(|s| !s.is_empty());
    sets.push(format!(r#""slug" = {}"#, nullable(&mut sql, slug.as_deref())));

    let id_param = sql.param(id);
    sql.push(&format!(r#"update "shared_link" set {} where "shared_link"."id" = {id_param}::uuid"#, sets.join(", ")));
    sql.try_execute(db).await.map_err(slug_error)?;
    Ok(map_link(&saved(db, id).await?, &FULL))
}

pub async fn remove(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    find_or_fail(db, auth.user.id, id).await?;
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(r#"delete from "shared_link" where "shared_link"."id" = {id}::uuid"#));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

fn link_asset_ids(link: &Value) -> HashSet<Uuid> {
    link["assets"]
        .as_array()
        .map(|assets| assets.iter().filter_map(|a| a["id"].as_str()?.parse().ok()).collect())
        .unwrap_or_default()
}

pub async fn add_assets(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid, dto: AssetIds) -> ApiResult<Value> {
    let link = find_or_fail(db, auth.user.id, id).await?;
    if link["type"] != "INDIVIDUAL" {
        return Err(ApiError::bad_request("Invalid shared link type"));
    }

    let existing = link_asset_ids(&link);
    let missing: HashSet<Uuid> = dto.asset_ids.iter().copied().filter(|a| !existing.contains(a)).collect();
    let allowed = access::check(db, auth, Permission::AssetShare, &missing).await?;

    let mut results = Vec::new();
    let mut added = Vec::new();
    for asset in &dto.asset_ids {
        if existing.contains(asset) {
            results.push(json!({ "assetId": asset, "success": false, "error": "duplicate" }));
        } else if !allowed.contains(asset) {
            results.push(json!({ "assetId": asset, "success": false, "error": "no_permission" }));
        } else {
            results.push(json!({ "assetId": asset, "success": true }));
            added.push(*asset);
        }
    }

    touch(db, id).await?;
    insert_assets(db, id, &added).await?;
    Ok(results.into())
}

pub async fn remove_assets(
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    id: Uuid,
    dto: AssetIds,
) -> ApiResult<Value> {
    let link = find_or_fail(db, auth.user.id, id).await?;
    if link["type"] != "INDIVIDUAL" {
        return Err(ApiError::bad_request("Invalid shared link type"));
    }
    // kysely renders an empty `in ()`, which postgres rejects.
    if dto.asset_ids.is_empty() {
        return Err(ApiError::internal("syntax error at or near \")\""));
    }

    let mut sql = Sql::default();
    let (link_id, ids) = (sql.param(id), sql.uuids(&dto.asset_ids));
    sql.push(&format!(
        r#"delete from "shared_link_asset" where "shared_link_asset"."sharedLinkId" = {link_id}::uuid
          and "shared_link_asset"."assetId" = any({ids}) returning "assetId""#
    ));
    let removed: HashSet<Uuid> = sql.uuids_column(db).await?.into_iter().collect();

    let results: Vec<Value> = dto
        .asset_ids
        .iter()
        .map(|asset| {
            if removed.contains(asset) {
                json!({ "assetId": asset, "success": true })
            } else {
                json!({ "assetId": asset, "success": false, "error": "not_found" })
            }
        })
        .collect();

    touch(db, id).await?;
    Ok(results.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_tokens_like_gallery() {
        assert_eq!(token("a", "b"), "1ENi1n2SEJHHuWdNdS6eI8H57IpPC4J0G/ATZOuXyDA=");
        assert_eq!(key_of(&json!({ "key": "\\xfbff" })), "-_8");
    }
}
