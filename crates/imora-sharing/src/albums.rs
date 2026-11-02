//! gallery's albums: `album.service.ts` on top of the sql of `album.repository.ts`.
//! responses are assembled like `mapAlbum`, so the key order and the quirks of
//! dates read from json columns match what gallery sends.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    dto::email_avatar_color,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    state::AppState,
};

pub const ROLES: [&str; 3] = ["editor", "owner", "viewer"];
const ORDERS: [&str; 2] = ["asc", "desc"];

/// a timestamp column formatted like javascript `Date.toISOString`.
fn iso(expression: &str) -> String {
    format!(r#"to_char(({expression}) at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"')"#)
}

// requests.

pub struct GetAlbums {
    pub id: Option<Uuid>,
    pub name: Option<String>,
    pub is_owned: Option<bool>,
    pub is_shared: Option<bool>,
    pub asset_id: Option<Uuid>,
}

impl Dto for GetAlbums {
    fn validate(v: &mut Validator) -> Self {
        Self {
            id: v.optional_uuid("id"),
            name: v.optional_string("name"),
            is_owned: v.optional_stringbool("isOwned"),
            is_shared: v.optional_stringbool("isShared"),
            asset_id: v.optional_uuid("assetId"),
        }
    }
}

pub struct AlbumUserInput {
    pub user_id: Uuid,
    pub role: String,
}

pub struct CreateAlbum {
    pub album_name: String,
    pub description: Option<Option<String>>,
    pub album_users: Option<Vec<AlbumUserInput>>,
    pub asset_ids: Option<Vec<Uuid>>,
}

impl Dto for CreateAlbum {
    fn validate(v: &mut Validator) -> Self {
        Self {
            album_name: v.string("albumName"),
            description: v.optional_nullable_string("description"),
            album_users: v.object_list("albumUsers", true, 0, |v| AlbumUserInput {
                user_id: v.uuid("userId"),
                role: v.enum_value("role", &ROLES),
            }),
            asset_ids: v.uuid_list("assetIds", true),
        }
    }
}

pub struct UpdateAlbum {
    pub album_name: Option<String>,
    pub description: Option<Option<String>>,
    pub created_at: Option<String>,
    pub album_thumbnail_asset_id: Option<Uuid>,
    pub is_activity_enabled: Option<bool>,
    pub order: Option<String>,
}

impl Dto for UpdateAlbum {
    fn validate(v: &mut Validator) -> Self {
        Self {
            album_name: v.optional_string("albumName"),
            description: v.optional_nullable_string("description"),
            created_at: v.optional_iso_datetime("createdAt"),
            album_thumbnail_asset_id: v.optional_uuid("albumThumbnailAssetId"),
            is_activity_enabled: v.optional_bool("isActivityEnabled"),
            order: v.optional_enum("order", &ORDERS),
        }
    }
}

pub struct AddUsers {
    pub album_users: Vec<AlbumUserInput>,
}

impl Dto for AddUsers {
    fn validate(v: &mut Validator) -> Self {
        let album_users = v
            .object_list("albumUsers", false, 1, |v| AlbumUserInput {
                user_id: v.uuid("userId"),
                role: v.optional_enum("role", &ROLES).unwrap_or_else(|| "editor".into()),
            })
            .unwrap_or_default();
        Self { album_users }
    }
}

pub struct AlbumsAddAssets {
    pub album_ids: Vec<Uuid>,
    pub asset_ids: Vec<Uuid>,
}

impl Dto for AlbumsAddAssets {
    fn validate(v: &mut Validator) -> Self {
        Self {
            album_ids: v.uuid_list("albumIds", false).unwrap_or_default(),
            asset_ids: v.uuid_list("assetIds", false).unwrap_or_default(),
        }
    }
}

pub struct BulkIds {
    pub ids: Vec<Uuid>,
}

impl Dto for BulkIds {
    fn validate(v: &mut Validator) -> Self {
        Self { ids: v.uuid_list("ids", false).unwrap_or_default() }
    }
}

pub struct UpdateAlbumUser {
    pub role: String,
}

impl Dto for UpdateAlbumUser {
    fn validate(v: &mut Validator) -> Self {
        Self { role: v.enum_value("role", &ROLES) }
    }
}

// rows.

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserRow {
    id: Uuid,
    name: String,
    email: String,
    avatar_color: Option<String>,
    profile_image_path: String,
    profile_changed_at: Value,
}

#[derive(Debug, Deserialize)]
struct AlbumUserRow {
    role: String,
    user: UserRow,
}

#[derive(Debug, Deserialize)]
struct AssetSpan {
    count: i64,
    first: Option<String>,
    last: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AlbumRow {
    id: Uuid,
    album_name: String,
    description: Option<String>,
    album_thumbnail_asset_id: Option<Uuid>,
    created_at: String,
    updated_at: String,
    is_activity_enabled: bool,
    order: String,
    album_users: Vec<AlbumUserRow>,
    /// `None` when the query did not select shared links, like gallery's missing key.
    shared_links: Option<i64>,
    assets: Option<AssetSpan>,
}

impl AlbumRow {
    fn owner(&self) -> Option<&AlbumUserRow> {
        self.album_users.first()
    }
}

/// `mapUser` on a user read from a json column: dates stay in postgres' json format.
fn map_user(user: &UserRow) -> Value {
    json!({
        "id": user.id,
        "email": user.email,
        "name": user.name,
        "profileImagePath": user.profile_image_path,
        "avatarColor": user.avatar_color.clone().unwrap_or_else(|| email_avatar_color(&user.email).to_string()),
        "profileChangedAt": user.profile_changed_at})
}

/// `mapAlbum`, keys holding `undefined` are kept as `None` so later overrides keep their place.
fn map_album(album: &AlbumRow) -> Vec<(&'static str, Option<Value>)> {
    let users: Vec<Value> =
        album.album_users.iter().map(|u| json!({ "user": map_user(&u.user), "role": u.role })).collect();
    let has_shared_link = album.shared_links.is_some_and(|count| count > 0);
    let shared = users.len() > 1 || has_shared_link;

    let (mut start, mut end) = match &album.assets {
        Some(span) => (span.first.clone(), span.last.clone()),
        None => (None, None),
    };
    if let (Some(s), Some(e)) = (&start, &end)
        && s > e
    {
        std::mem::swap(&mut start, &mut end);
    }

    vec![
        ("albumName", Some(album.album_name.clone().into())),
        ("description", Some(album.description.clone().unwrap_or_default().into())),
        ("albumThumbnailAssetId", Some(json!(album.album_thumbnail_asset_id))),
        ("createdAt", Some(album.created_at.clone().into())),
        ("updatedAt", Some(album.updated_at.clone().into())),
        ("id", Some(json!(album.id))),
        ("albumUsers", Some(users.into())),
        ("shared", Some(shared.into())),
        ("hasSharedLink", Some(has_shared_link.into())),
        ("startDate", start.map(Value::from)),
        ("endDate", end.map(Value::from)),
        ("assetCount", Some(album.assets.as_ref().map_or(0, |a| a.count).into())),
        ("isActivityEnabled", Some(album.is_activity_enabled.into())),
        ("order", Some(album.order.clone().into())),
    ]
}

/// sets or appends `key`, keeping the position of an existing key like a javascript spread.
fn set(fields: &mut Vec<(&'static str, Option<Value>)>, key: &'static str, value: Option<Value>) {
    match fields.iter_mut().find(|(k, _)| *k == key) {
        Some(field) => field.1 = value,
        None => fields.push((key, value)),
    }
}

fn to_json(fields: Vec<(&'static str, Option<Value>)>) -> Value {
    let map: Map<String, Value> = fields.into_iter().filter_map(|(k, v)| v.map(|v| (k.to_string(), v))).collect();
    Value::Object(map)
}

// queries.

/// `withAlbumUsers`: owner first, then the caller, then everyone by name.
fn album_users(sql: &mut Sql, auth_user: Option<Uuid>) -> String {
    let caller =
        auth_user.map(|id| format!(r#", album_user."userId" = {}::uuid desc"#, sql.param(id))).unwrap_or_default();
    format!(
        r#"(select coalesce(json_agg(agg), '[]') from (
          select album_user.role, (select to_json(obj) from (select "user".id, "user".name, "user".email, "user"."avatarColor", "user"."profileImagePath", "user"."profileChangedAt") as obj) as "user"
          from album_user inner join "user" on "user".id = album_user."userId"
          where album_user."albumId" = album.id
          order by album_user.role{caller}, "user".name asc
        ) as agg)"#
    )
}

const SHARED_LINKS: &str = r#"(select count(*) from shared_link where shared_link."albumId" = album.id)::int"#;

/// `withAssets` reduced to what `mapAlbum` reads: the count and the local dates of the
/// first and last asset by file creation date, as json strings.
const ASSETS: &str = r#"(select case when count(*) = 0 then null else json_build_object(
    'count', count(*),
    'first', (array_agg(to_json(asset."localDateTime") #>> '{}' order by asset."fileCreatedAt" desc))[1],
    'last', (array_agg(to_json(asset."localDateTime") #>> '{}' order by asset."fileCreatedAt" desc))[count(*)]
  ) end
  from asset inner join album_asset on album_asset."assetId" = asset.id
  where album_asset."albumId" = album.id and asset."deletedAt" is null and asset.visibility in ('archive', 'timeline'))"#;

fn album_columns(sql: &mut Sql, auth_user: Option<Uuid>, shared_links: bool, assets: bool) -> String {
    let users = album_users(sql, auth_user);
    format!(
        r#"album.id, album."albumName", album.description, album."albumThumbnailAssetId",
        {} as "createdAt", {} as "updatedAt", album."isActivityEnabled", album."order",
        {users} as "albumUsers"{}{}"#,
        iso(r#"album."createdAt""#),
        iso(r#"album."updatedAt""#),
        if shared_links { format!(r#", {SHARED_LINKS} as "sharedLinks""#) } else { String::new() },
        if assets { format!(r#", {ASSETS} as "assets""#) } else { String::new() },
    )
}

async fn albums(db: &mut imora_core::db::Db, sql: Sql) -> ApiResult<Vec<AlbumRow>> {
    let rows = sql.text_rows(db).await?;
    rows.into_iter()
        .filter_map(|row| row.into_iter().next().flatten())
        .map(|text| serde_json::from_str(&text).map_err(ApiError::from))
        .collect()
}

/// `getById`, `None` when the album is missing or deleted.
async fn find(
    db: &mut imora_core::db::Db,
    id: Uuid,
    auth_user: Option<Uuid>,
    with_assets: bool,
) -> ApiResult<Option<AlbumRow>> {
    let mut sql = Sql::default();
    let columns = album_columns(&mut sql, auth_user, true, with_assets);
    let id = sql.param(id);
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select {columns} from album where album.id = {id}::uuid and album."deletedAt" is null) as t"#
    ));
    Ok(albums(db, sql).await?.into_iter().next())
}

async fn find_or_fail(
    db: &mut imora_core::db::Db,
    id: Uuid,
    auth_user: Option<Uuid>,
    with_assets: bool,
) -> ApiResult<AlbumRow> {
    find(db, id, auth_user, with_assets).await?.ok_or_else(|| ApiError::bad_request("Album not found"))
}

/// `updateThumbnails`: fixes album covers pointing nowhere and fills missing ones.
async fn update_thumbnails(db: &mut imora_core::db::Db) -> ApiResult<()> {
    let mut sql = Sql::default();
    let assets = r#"from album_asset inner join asset on album_asset."assetId" = asset.id and asset."deletedAt" is null
        where album_asset."albumId" = album.id"#;
    sql.push(&format!(
        r#"update album set "albumThumbnailAssetId" = (select album_asset."assetId" {assets} order by asset."fileCreatedAt" desc limit 1)
        where ("albumThumbnailAssetId" is null and exists (select 1 {assets}))
           or ("albumThumbnailAssetId" is not null and not exists (select 1 {assets} and album."albumThumbnailAssetId" = album_asset."assetId"))
        returning album.id"#
    ));
    sql.uuids_column(db).await?;
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    album_id: Uuid,
    start_date: Option<String>,
    end_date: Option<String>,
    last_modified_asset_timestamp: Option<String>,
    asset_count: i64,
}

/// `getMetadataForIds`: counts and date ranges, contributions included for `for_user`.
async fn metadata(
    db: &mut imora_core::db::Db,
    ids: &[Uuid],
    for_user: Option<Uuid>,
) -> ApiResult<HashMap<Uuid, Metadata>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut sql = Sql::default();
    let list = sql.uuids(ids);
    let contributions = match for_user {
        Some(user) => {
            let user = sql.param(user);
            format!(
                r#" union select album_space_asset."albumId", album_space_asset."assetId" from album_space_asset
                inner join shared_space_album on shared_space_album."albumId" = album_space_asset."albumId" and shared_space_album."spaceId" = album_space_asset."spaceId"
                inner join album on album.id = album_space_asset."albumId" and album."deletedAt" is null
                inner join shared_space_member on shared_space_member."spaceId" = shared_space_album."spaceId" and shared_space_member."userId" = {user}::uuid
                where album_space_asset."albumId" = any({list})"#
            )
        }
        None => String::new(),
    };
    sql.push(&format!(
        r#"select row_to_json(t)::text from (
          select album_members."albumId" as "albumId",
            to_char(min((asset."localDateTime" at time zone 'UTC'::text)::date), 'YYYY-MM-DD"T00:00:00.000Z"') as "startDate",
            to_char(max((asset."localDateTime" at time zone 'UTC'::text)::date), 'YYYY-MM-DD"T00:00:00.000Z"') as "endDate",
            {} as "lastModifiedAssetTimestamp",
            count(asset.id)::int as "assetCount"
          from asset
          inner join (select album_asset."albumId", album_asset."assetId" from album_asset where album_asset."albumId" = any({list}){contributions}) as album_members
            on album_members."assetId" = asset.id
          where asset.visibility in ('archive', 'timeline') and asset."deletedAt" is null
          group by album_members."albumId"
        ) as t"#,
        iso(r#"max(asset."updatedAt")"#)
    ));
    let mut result = HashMap::new();
    for row in sql.text_rows(db).await? {
        if let Some(text) = row.into_iter().next().flatten() {
            let metadata: Metadata = serde_json::from_str(&text)?;
            result.insert(metadata.album_id, metadata);
        }
    }
    Ok(result)
}

fn with_metadata(fields: &mut Vec<(&'static str, Option<Value>)>, metadata: Option<&Metadata>) {
    set(fields, "startDate", metadata.and_then(|m| m.start_date.clone()).map(Value::from));
    set(fields, "endDate", metadata.and_then(|m| m.end_date.clone()).map(Value::from));
    set(fields, "assetCount", Some(metadata.map_or(0, |m| m.asset_count).into()));
    set(
        fields,
        "lastModifiedAssetTimestamp",
        metadata.and_then(|m| m.last_modified_asset_timestamp.clone()).map(Value::from),
    );
}

/// `buildAlbumBaseQuery` conditions.
fn album_filters(is_owned: Option<bool>, is_shared: Option<bool>) -> String {
    let mut conditions = String::new();
    match is_owned {
        Some(true) => conditions.push_str(" and album_user.role = 'owner'"),
        Some(false) => conditions.push_str(" and album_user.role != 'owner'"),
        None => {}
    }
    if let Some(shared) = is_shared {
        let shared_album = r#"(exists (select from album_user as au where au."albumId" = album.id and au.role != 'owner') or exists (select from shared_link where shared_link."albumId" = album.id))"#;
        conditions.push_str(&if shared { format!(" and {shared_album}") } else { format!(" and not {shared_album}") });
    }
    conditions
}

async fn list_albums(db: &mut imora_core::db::Db, user: Uuid, query: &GetAlbums) -> ApiResult<Vec<AlbumRow>> {
    let mut sql = Sql::default();
    let columns = album_columns(&mut sql, Some(user), true, false);
    let owner = sql.param(user);
    let mut conditions = album_filters(query.is_owned, query.is_shared);
    if let Some(id) = query.id {
        conditions.push_str(&format!(" and album.id = {}::uuid", sql.param(id)));
    }
    if let Some(name) = query.name.as_deref().filter(|n| !n.is_empty()) {
        conditions.push_str(&format!(r#" and album."albumName" = {}"#, sql.param(name)));
    }
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select {columns} from album
        inner join album_user on album_user."albumId" = album.id and album_user."userId" = {owner}::uuid
        where album."deletedAt" is null{conditions}
        order by album."createdAt" desc) as t"#
    ));
    albums(db, sql).await
}

/// `accessibleSpaceAlbums`: albums linked into spaces the user created or belongs to.
fn accessible_space_albums(user: &str) -> String {
    format!(
        r#"(select shared_space_album."albumId" from shared_space_album inner join album on album.id = shared_space_album."albumId"
        where album."deletedAt" is null and shared_space_album."spaceId" in (
          select shared_space.id from shared_space where shared_space."createdById" = {user}::uuid
          union select shared_space_member."spaceId" from shared_space_member where shared_space_member."userId" = {user}::uuid))"#
    )
}

/// `getByAssetId`: the albums containing `asset` that `user` can open.
async fn albums_with_asset(db: &mut imora_core::db::Db, user: Uuid, asset: Uuid) -> ApiResult<Vec<AlbumRow>> {
    let mut sql = Sql::default();
    let columns = album_columns(&mut sql, Some(user), false, false);
    let (owner, asset) = (sql.param(user), sql.param(asset));
    let shareable = format!(
        r#"exists (select 1 from asset where asset.id = {asset}::uuid and asset.visibility in ('archive', 'timeline'))"#
    );
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select {columns} from album
        where (
          (exists (select 1 from album_asset where album_asset."albumId" = album.id and album_asset."assetId" = {asset}::uuid)
            and (exists (select from album_user where album_user."albumId" = album.id and album_user."userId" = {owner}::uuid)
              or (album.id in {spaces} and {shareable})))
          or (exists (select 1 from shared_space_album
                inner join album_space_asset on album_space_asset."albumId" = shared_space_album."albumId" and album_space_asset."spaceId" = shared_space_album."spaceId"
                inner join shared_space_member on shared_space_member."spaceId" = shared_space_album."spaceId" and shared_space_member."userId" = {owner}::uuid
                where shared_space_album."albumId" = album.id and album_space_asset."assetId" = {asset}::uuid)
            and {shareable})
        ) and album."deletedAt" is null
        order by album."createdAt" desc) as t"#,
        spaces = accessible_space_albums(&owner),
    ));
    albums(db, sql).await
}

// service.

/// `getAll`.
pub async fn get_all(db: &mut imora_core::db::Db, auth: &AuthContext, query: GetAlbums) -> ApiResult<Value> {
    let user = auth.user.id;
    update_thumbnails(db).await?;
    let list = match query.asset_id {
        Some(asset) => albums_with_asset(db, user, asset).await?,
        None => list_albums(db, user, &query).await?,
    };
    if list.is_empty() {
        return Ok(json!([]));
    }

    let ids: Vec<Uuid> = list.iter().map(|a| a.id).collect();
    let metadata = metadata(db, &ids, Some(user)).await?;
    Ok(Value::Array(
        list.iter()
            .map(|album| {
                let mut fields = map_album(album);
                with_metadata(&mut fields, metadata.get(&album.id));
                to_json(fields)
            })
            .collect(),
    ))
}

/// `hasDirectAlbumReadAccess`: an owner or a shared user, not only a space member.
pub async fn has_direct_access(db: &mut imora_core::db::Db, user: Uuid, album: Uuid) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let (album, user) = (sql.param(album), sql.param(user));
    sql.push(&format!(
        r#"select album.id from album inner join album_user on album_user."albumId" = album.id
        inner join "user" on "user".id = album_user."userId" and "user"."deletedAt" is null
        where album.id = {album}::uuid and album."deletedAt" is null and album_user."userId" = {user}::uuid"#
    ));
    Ok(!sql.uuids_column(db).await?.is_empty())
}

async fn is_owner(db: &mut imora_core::db::Db, user: Uuid, album: Uuid) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let (album, user) = (sql.param(album), sql.param(user));
    sql.push(&format!(
        r#"select album.id from album inner join album_user on album.id = album_user."albumId"
          and album_user.role = 'owner' and album_user."userId" = {user}::uuid
        where album.id = {album}::uuid and album."deletedAt" is null"#
    ));
    Ok(!sql.uuids_column(db).await?.is_empty())
}

/// `get`.
pub async fn get(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    let user = auth.user.id;
    access::require(db, auth, Permission::AlbumRead, &[id]).await?;
    update_thumbnails(db).await?;
    let album = find_or_fail(db, id, Some(user), false).await?;
    // a link counts the album's own assets, contributions only come from the space it was created from.
    let for_user = match &auth.shared_link {
        Some(link) if link.space_id.is_some() => {
            return Err(ApiError::internal("albums shared from a shared space are not implemented"));
        }
        Some(_) => None,
        None => Some(user),
    };
    let metadata = metadata(db, &[id], for_user).await?;

    let is_shared = album.album_users.len() > 1 || album.shared_links.is_some_and(|c| c > 0);
    let direct = auth.shared_link.is_some() || has_direct_access(db, user, id).await?;

    let mut fields = map_album(&album);
    if !direct {
        // a space only reader sees the owner, without an email.
        let owner = album.album_users.iter().find(|u| u.role == "owner").or(album.album_users.first());
        let users: Vec<Value> = owner
            .map(|u| {
                let mut user = map_user(&u.user);
                user["email"] = "".into();
                json!({ "user": user, "role": u.role })
            })
            .into_iter()
            .collect();
        set(&mut fields, "albumUsers", Some(users.into()));
    }
    if auth.shared_link.is_some() {
        set(&mut fields, "albumUsers", Some(json!([])));
    }

    let mut space_links = None;
    if auth.shared_link.is_none() && is_owner(db, user, id).await? {
        let mut sql = Sql::default();
        let album_id = sql.param(id);
        sql.push(&format!(
            r#"select coalesce(json_agg(t), '[]')::text from (
              select shared_space_album."spaceId" as "spaceId", shared_space.name as "spaceName",
                shared_space_album."addedById" as "linkedById", shared_space_album."showInTimeline" as "showInTimeline"
              from shared_space_album inner join shared_space on shared_space.id = shared_space_album."spaceId"
              where shared_space_album."albumId" = {album_id}::uuid
              order by shared_space.name asc, shared_space_album."spaceId" asc) as t"#
        ));
        let links: Value = serde_json::from_str(&sql.text(db).await?.unwrap_or_else(|| "[]".into()))?;
        if links.as_array().is_some_and(|l| !l.is_empty()) {
            space_links = Some(links);
        }
    }

    with_metadata(&mut fields, metadata.get(&id));
    let contributors =
        if is_shared && direct && auth.shared_link.is_none() { Some(contributor_counts(db, id).await?) } else { None };
    set(&mut fields, "contributorCounts", contributors);
    set(&mut fields, "sharedSpaceLinks", space_links);
    Ok(to_json(fields))
}

/// `getContributorCounts`.
async fn contributor_counts(db: &mut imora_core::db::Db, album: Uuid) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let album = sql.param(album);
    sql.push(&format!(
        r#"select coalesce(json_agg(t), '[]')::text from (
          select asset."ownerId" as "userId", count(*) as "assetCount"
          from album_asset inner join asset on asset.id = album_asset."assetId"
          where asset."deletedAt" is null and album_asset."albumId" = {album}::uuid and asset.visibility in ('archive', 'timeline')
          group by asset."ownerId" order by "assetCount" desc) as t"#
    ));
    Ok(serde_json::from_str(&sql.text(db).await?.unwrap_or_else(|| "[]".into()))?)
}

/// `getStatistics`.
pub async fn statistics(db: &mut imora_core::db::Db, auth: &AuthContext) -> ApiResult<Value> {
    let count = |is_owned, is_shared| {
        let mut sql = Sql::default();
        let owner = sql.param(auth.user.id);
        sql.push(&format!(
            r#"select count(*)::text from album inner join album_user on album_user."albumId" = album.id and album_user."userId" = {owner}::uuid
            where album."deletedAt" is null{}"#,
            album_filters(is_owned, is_shared)
        ));
        sql
    };
    let mut results = Vec::new();
    for sql in [count(Some(true), None), count(None, Some(true)), count(Some(true), Some(false))] {
        results.push(sql.text(db).await?.unwrap_or_default().parse::<i64>().unwrap_or(0));
    }
    Ok(json!({ "owned": results[0], "shared": results[1], "notShared": results[2] }))
}

/// `getNames`: owned albums, then albums shared with or by the user.
pub async fn names(db: &mut imora_core::db::Db, auth: &AuthContext) -> ApiResult<Value> {
    let metadata = r#"left join (select album_asset."albumId" as "albumId", count(album_asset."assetId")::int as "assetCount",
        min((asset."localDateTime" at time zone 'UTC'::text)::date) as "startDate",
        max((asset."localDateTime" at time zone 'UTC'::text)::date) as "endDate"
      from album_asset inner join asset on asset.id = album_asset."assetId"
      where asset."deletedAt" is null group by album_asset."albumId") as metadata on metadata."albumId" = album.id"#;
    let columns = r#"album.id, album."albumName", album."albumThumbnailAssetId", coalesce(metadata."assetCount", 0)::int as "assetCount",
      to_char(metadata."startDate", 'YYYY-MM-DD"T00:00:00.000Z"') as "startDate",
      to_char(metadata."endDate", 'YYYY-MM-DD"T00:00:00.000Z"') as "endDate""#;

    let mut owned = Sql::default();
    let user = owned.param(auth.user.id);
    owned.push(&format!(
        r#"select coalesce(json_agg(t), '[]')::text from (select {columns}, false as shared from album {metadata}
        where exists (select from album_user where album_user."albumId" = album.id and album_user."userId" = {user}::uuid and album_user.role = 'owner')
          and album."deletedAt" is null) as t"#
    ));
    let mut shared = Sql::default();
    let user = shared.param(auth.user.id);
    shared.push(&format!(
        r#"select coalesce(json_agg(t), '[]')::text from (select {columns}, true as shared from album {metadata}
        where (exists (select from album_user where album_user."albumId" = album.id and album_user."userId" = {user}::uuid)
            or exists (select from shared_link where shared_link."albumId" = album.id and shared_link."userId" = {user}::uuid))
          and album."deletedAt" is null) as t"#
    ));

    let mut result = Vec::new();
    for sql in [owned, shared] {
        let rows: Vec<Value> = serde_json::from_str(&sql.text(db).await?.unwrap_or_else(|| "[]".into()))?;
        for mut row in rows {
            // `undefined` dates are left out of the response.
            if let Some(map) = row.as_object_mut() {
                map.retain(|key, value| !(value.is_null() && (key == "startDate" || key == "endDate")));
            }
            result.push(row);
        }
    }
    Ok(Value::Array(result))
}

/// the ids among `ids` the user may share, owned ones first then partner ones, in database order.
async fn shareable_assets(db: &mut imora_core::db::Db, auth: &AuthContext, ids: &[Uuid]) -> ApiResult<Vec<Uuid>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut owned = Sql::default();
    let (list, user) = (owned.uuids(ids), owned.param(auth.user.id));
    owned.push(&format!(
        r#"select asset.id from asset where asset.id = any({list}) and asset."ownerId" = {user}::uuid and asset.visibility != 'locked'"#
    ));
    let mut result = owned.uuids_column(db).await?;
    let rest: Vec<Uuid> = ids.iter().copied().filter(|id| !result.contains(id)).collect();
    if !rest.is_empty() {
        let mut partner = Sql::default();
        let (user, list) = (partner.param(auth.user.id), partner.uuids(&rest));
        partner.push(&format!(
            r#"select asset.id from partner
            inner join "user" as "sharedBy" on "sharedBy".id = partner."sharedById" and "sharedBy"."deletedAt" is null
            inner join asset on asset."ownerId" = "sharedBy".id and asset."deletedAt" is null
            where partner."sharedWithId" = {user}::uuid and (asset.visibility = 'timeline' or asset.visibility = 'hidden')
              and asset.id = any({list})"#
        ));
        for id in partner.uuids_column(db).await? {
            if !result.contains(&id) {
                result.push(id);
            }
        }
    }
    Ok(result)
}

async fn user_exists(db: &mut imora_core::db::Db, id: Uuid) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(r#"select id from "user" where id = {id}::uuid and "deletedAt" is null"#));
    Ok(!sql.uuids_column(db).await?.is_empty())
}

/// `create`.
pub async fn create(state: &AppState, auth: &AuthContext, dto: CreateAlbum) -> ApiResult<Value> {
    let mut db = state.db();
    let user = auth.user.id;
    let invited: Vec<AlbumUserInput> =
        dto.album_users.unwrap_or_default().into_iter().filter(|u| u.user_id != user).collect();
    for member in &invited {
        if !user_exists(&mut db, member.user_id).await? {
            tracing::debug!("album creation failed: user not found");
            return Err(ApiError::bad_request("Invalid user"));
        }
    }

    let asset_ids = shareable_assets(&mut db, auth, &dto.asset_ids.unwrap_or_default()).await?;

    let mut sql = Sql::default();
    let name = sql.param(&dto.album_name);
    let description = match &dto.description {
        None => "default".to_string(),
        Some(None) => "null".to_string(),
        Some(Some(text)) => sql.param(text),
    };
    let thumbnail = match asset_ids.first() {
        Some(id) => format!("{}::uuid", sql.param(id)),
        None => "null".into(),
    };
    let owner = sql.param(user);
    let user_ids: Vec<Uuid> = std::iter::once(user).chain(invited.iter().map(|u| u.user_id)).collect();
    let users = sql.uuids(&user_ids);
    let roles = sql.param(format!(
        "{{{}}}",
        std::iter::once("owner").chain(invited.iter().map(|u| u.role.as_str())).collect::<Vec<_>>().join(",")
    ));
    let assets = sql.uuids(&asset_ids);
    sql.push(&format!(
        r#"with inserted as (
          insert into album ("albumName", description, "albumThumbnailAssetId", "order")
          values ({name}, {description}, {thumbnail},
            coalesce((select value -> 'albums' ->> 'defaultAssetOrder' from user_metadata where "userId" = {owner}::uuid and key = 'preferences'), 'desc'))
          returning id
        ), members as (
          insert into album_user ("albumId", "userId", role)
          select inserted.id, unnest({users}), unnest({roles}::album_user_role_enum[]) from inserted returning "albumId"
        ), assets as (
          insert into album_asset ("albumId", "assetId")
          select inserted.id, unnest({assets}) from inserted on conflict do nothing returning "albumId"
        )
        select inserted.id from inserted"#
    ));
    let id =
        sql.uuids_column(&mut db).await?.into_iter().next().ok_or_else(|| ApiError::internal("album not created"))?;

    let mut read = Sql::default();
    let columns = album_columns(&mut read, Some(user), false, true);
    let album_id = read.param(id);
    read.push(&format!(
        r#"select row_to_json(t)::text from (select {columns} from album where album.id = {album_id}::uuid) as t"#
    ));
    let album = albums(&mut db, read).await?.into_iter().next().ok_or_else(|| ApiError::internal("album not found"))?;

    for member in &invited {
        crate::notifications::album_invite(state, id, member.user_id, &auth.user.name).await;
    }
    Ok(to_json(map_album(&album)))
}

/// `getAssetIds`: which of `ids` are in the album.
async fn album_asset_ids(db: &mut imora_core::db::Db, album: Uuid, ids: &[Uuid]) -> ApiResult<HashSet<Uuid>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut sql = Sql::default();
    let (album, list) = (sql.param(album), sql.uuids(ids));
    sql.push(&format!(
        r#"select "assetId" from album_asset where "albumId" = {album}::uuid and "assetId" = any({list})"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

/// `update`.
pub async fn update(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid, dto: UpdateAlbum) -> ApiResult<Value> {
    let user = auth.user.id;
    access::require(db, auth, Permission::AlbumUpdate, &[id]).await?;
    let album = find_or_fail(db, id, Some(user), true).await?;

    if let Some(thumbnail) = dto.album_thumbnail_asset_id
        && album_asset_ids(db, id, &[thumbnail]).await?.is_empty()
    {
        return Err(ApiError::bad_request("Invalid album thumbnail"));
    }

    let mut sql = Sql::default();
    let mut sets = vec![format!("id = {}::uuid", sql.param(id))];
    if let Some(name) = &dto.album_name {
        sets.push(format!(r#""albumName" = {}"#, sql.param(name)));
    }
    match &dto.description {
        Some(Some(text)) => sets.push(format!("description = {}", sql.param(text))),
        Some(None) => sets.push("description = null".into()),
        None => {}
    }
    if let Some(created_at) = &dto.created_at {
        sets.push(format!(r#""createdAt" = {}::timestamptz"#, sql.param(created_at)));
    }
    if let Some(thumbnail) = dto.album_thumbnail_asset_id {
        sets.push(format!(r#""albumThumbnailAssetId" = {}::uuid"#, sql.param(thumbnail)));
    }
    if let Some(enabled) = dto.is_activity_enabled {
        sets.push(format!(r#""isActivityEnabled" = {}::boolean"#, sql.param(enabled)));
    }
    if let Some(order) = &dto.order {
        sets.push(format!(r#""order" = {}"#, sql.param(order)));
    }
    let album_id = sql.param(id);
    sql.push(&format!(r#"update album set {} where album.id = {album_id}::uuid returning album.id"#, sets.join(", ")));
    sql.uuids_column(db).await?;

    let mut updated = find(db, id, Some(user), false).await?.ok_or_else(|| ApiError::internal("album vanished"))?;
    updated.assets = album.assets;
    Ok(to_json(map_album(&updated)))
}

/// `delete`: the database cascades to members, assets and links.
pub async fn delete(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    access::require(db, auth, Permission::AlbumDelete, &[id]).await?;
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(r#"delete from album where id = {id}::uuid returning id"#));
    sql.uuids_column(db).await?;
    Ok(())
}

/// `getAlbumMapMarkers`.
pub async fn map_markers(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<String> {
    access::require(db, auth, Permission::AlbumRead, &[id]).await?;
    if !auth.shows_metadata() {
        return Ok("[]".into());
    }
    let mut sql = Sql::default();
    let album = sql.param(id);
    sql.push(&format!(
        r#"select '[' || coalesce(string_agg(row_to_json(t)::text, ',' order by t.sort desc), '') || ']' from (
          select asset.id, asset_exif.latitude as lat, asset_exif.longitude as lon, asset_exif.city, asset_exif.state, asset_exif.country,
            asset."fileCreatedAt" as sort
          from asset
          inner join asset_exif on asset.id = asset_exif."assetId" and asset_exif.latitude is not null and asset_exif.longitude is not null
          inner join album_asset on asset.id = album_asset."assetId"
          where asset."deletedAt" is null and album_asset."albumId" = {album}::uuid and asset.visibility in ('archive', 'timeline')
        ) as t"#
    ));
    let text = sql.text(db).await?.unwrap_or_else(|| "[]".into());
    // the sort column is only there to order the aggregation.
    let mut markers: Vec<Map<String, Value>> = serde_json::from_str(&text)?;
    for marker in &mut markers {
        marker.shift_remove("sort");
    }
    Ok(serde_json::to_string(&markers)?)
}

fn bulk_result(id: Uuid, error: Option<&str>) -> Value {
    match error {
        None => json!({ "id": id, "success": true }),
        Some(error) => json!({ "id": id, "success": false, "error": error }),
    }
}

/// assets denied to the caller that a space editor can still contribute, `getContributableAssetSpaces`.
async fn contributable(
    db: &mut imora_core::db::Db,
    user: Uuid,
    album: Uuid,
    ids: &[Uuid],
) -> ApiResult<HashMap<Uuid, Uuid>> {
    let mut sql = Sql::default();
    let (user, list, album) = (sql.param(user), sql.uuids(ids), sql.param(album));
    sql.push(&format!(
        r#"select distinct on (asset.id) asset.id::text, link."spaceId"::text from shared_space_album as link
        inner join shared_space_member as m on m."spaceId" = link."spaceId" and m."userId" = {user}::uuid and m.role in ('owner', 'editor')
        inner join asset on asset.id = any({list}) and asset."deletedAt" is null and asset."ownerId" != {user}::uuid and asset.visibility in ('archive', 'timeline')
        where link."albumId" = {album}::uuid and (
          exists (select 1 from shared_space_asset as sd where sd."spaceId" = link."spaceId" and sd."assetId" = asset.id)
          or exists (select 1 from shared_space_library as sl where sl."spaceId" = link."spaceId" and sl."libraryId" = asset."libraryId" and asset."isOffline" = false)
          or exists (select 1 from shared_space_album as sa2 inner join album_asset as aa2 on aa2."albumId" = sa2."albumId"
            inner join album as al2 on al2.id = sa2."albumId" and al2."deletedAt" is null
            where sa2."spaceId" = link."spaceId" and aa2."assetId" = asset.id))
        order by asset.id"#
    ));
    let mut result = HashMap::new();
    for row in sql.text_rows(db).await? {
        if let [Some(asset), Some(space)] = &row[..] {
            result.insert(asset.parse().map_err(ApiError::internal)?, space.parse().map_err(ApiError::internal)?);
        }
    }
    Ok(result)
}

async fn contributed_ids(db: &mut imora_core::db::Db, album: Uuid, ids: &[Uuid]) -> ApiResult<HashSet<Uuid>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut sql = Sql::default();
    let (album, list) = (sql.param(album), sql.uuids(ids));
    sql.push(&format!(
        r#"select "assetId" from album_space_asset where "albumId" = {album}::uuid and "assetId" = any({list})"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

/// `addAssetIds`: owner rows replace contributions of the same asset.
async fn add_asset_ids(db: &mut imora_core::db::Db, album: Uuid, ids: &[Uuid]) -> ApiResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut sql = Sql::default();
    let (album, list) = (sql.param(album), sql.uuids(ids));
    sql.push(&format!(
        r#"with inserted as (insert into album_asset ("albumId", "assetId") select {album}::uuid, unnest({list}) on conflict do nothing returning "assetId"),
        removed as (delete from album_space_asset where "albumId" = {album}::uuid and "assetId" = any({list}) returning "assetId")
        select "assetId" from inserted"#
    ));
    sql.uuids_column(db).await?;
    Ok(())
}

/// the members of an album, the owner included.
fn members(album: &AlbumRow) -> Vec<Uuid> {
    album.album_users.iter().map(|u| u.user.id).collect()
}

/// the other members of an album, who get notified of new assets.
fn recipients(album: &AlbumRow, user: Uuid) -> Vec<Uuid> {
    members(album).into_iter().filter(|id| *id != user).collect()
}

async fn touch(db: &mut imora_core::db::Db, album: &AlbumRow, first_new: Uuid) -> ApiResult<()> {
    let mut sql = Sql::default();
    let id = sql.param(album.id);
    let thumbnail = sql.param(album.album_thumbnail_asset_id.unwrap_or(first_new));
    sql.push(&format!(
        r#"update album set id = {id}::uuid, "updatedAt" = now(), "albumThumbnailAssetId" = {thumbnail}::uuid where album.id = {id}::uuid returning id"#
    ));
    sql.uuids_column(db).await?;
    Ok(())
}

/// `addAssets`.
pub async fn add_assets(state: &AppState, auth: &AuthContext, id: Uuid, dto: BulkIds) -> ApiResult<Value> {
    let mut db = state.db();
    let user = auth.user.id;
    let album = find_or_fail(&mut db, id, Some(user), false).await?;
    access::require(&mut db, auth, Permission::AlbumAssetCreate, &[id]).await?;

    let mut existing = album_asset_ids(&mut db, id, &dto.ids).await?;
    let missing: Vec<Uuid> = dto.ids.iter().copied().filter(|a| !existing.contains(a)).collect();
    let allowed: HashSet<Uuid> = shareable_assets(&mut db, auth, &missing).await?.into_iter().collect();

    let mut results: Vec<(Uuid, Option<&str>)> = Vec::new();
    for &asset in &dto.ids {
        if existing.contains(&asset) {
            results.push((asset, Some("duplicate")));
        } else if !allowed.contains(&asset) {
            results.push((asset, Some("no_permission")));
        } else {
            existing.insert(asset);
            results.push((asset, None));
        }
    }
    let added: Vec<Uuid> = results.iter().filter(|(_, e)| e.is_none()).map(|(a, _)| *a).collect();
    add_asset_ids(&mut db, id, &added).await?;

    // cross owner contributions of space assets the caller cannot share directly.
    let denied: Vec<Uuid> = results.iter().filter(|(_, e)| *e == Some("no_permission")).map(|(a, _)| *a).collect();
    let mut contributed = HashSet::new();
    if !denied.is_empty() {
        let spaces = contributable(&mut db, user, id, &denied).await?;
        let already = contributed_ids(&mut db, id, &denied).await?;
        let mut rows = Vec::new();
        for (asset, error) in &mut results {
            if *error != Some("no_permission") {
                continue;
            }
            if already.contains(asset) {
                *error = Some("duplicate");
            } else if let Some(space) = spaces.get(asset) {
                rows.push((*asset, *space));
                *error = None;
                contributed.insert(*asset);
            }
        }
        for (asset, space) in rows {
            let mut sql = Sql::default();
            let (album, asset, space, user) = (sql.param(id), sql.param(asset), sql.param(space), sql.param(user));
            sql.push(&format!(
                r#"insert into album_space_asset ("albumId", "assetId", "spaceId", "addedById")
                values ({album}::uuid, {asset}::uuid, {space}::uuid, {user}::uuid) on conflict do nothing returning "assetId""#
            ));
            sql.uuids_column(&mut db).await?;
        }
    }

    let owned_new: Vec<Uuid> =
        results.iter().filter(|(a, e)| e.is_none() && !contributed.contains(a)).map(|(a, _)| *a).collect();
    if let Some(&first) = owned_new.first() {
        touch(&mut db, &album, first).await?;
        imora_core::socket::events::album_updated(state, id, &members(&album));
        crate::notifications::album_update(state, id, &recipients(&album, user));
    }

    Ok(Value::Array(results.into_iter().map(|(a, e)| bulk_result(a, e)).collect()))
}

/// `addAssetsToAlbums`.
pub async fn add_assets_to_albums(state: &AppState, auth: &AuthContext, dto: AlbumsAddAssets) -> ApiResult<Value> {
    let mut db = state.db();
    let user = auth.user.id;
    let mut result = json!({ "success": false, "error": "duplicate" });

    let unique_albums: HashSet<Uuid> = dto.album_ids.iter().copied().collect();
    let allowed_albums = access::check(&mut db, auth, Permission::AlbumAssetCreate, &unique_albums).await?;
    if allowed_albums.is_empty() {
        result["error"] = "no_permission".into();
        return Ok(result);
    }
    let mut unique_assets = Vec::new();
    for id in &dto.asset_ids {
        if !unique_assets.contains(id) {
            unique_assets.push(*id);
        }
    }
    let allowed_assets = shareable_assets(&mut db, auth, &unique_assets).await?;
    if allowed_assets.is_empty() {
        result["error"] = "no_permission".into();
        return Ok(result);
    }

    let mut touched = Vec::new();
    for album_id in dto.album_ids.iter().filter(|id| allowed_albums.contains(id)).collect::<Vec<_>>().into_iter().fold(
        Vec::new(),
        |mut acc, id| {
            if !acc.contains(id) {
                acc.push(*id);
            }
            acc
        },
    ) {
        let existing = album_asset_ids(&mut db, album_id, &allowed_assets).await?;
        let missing: Vec<Uuid> = allowed_assets.iter().copied().filter(|a| !existing.contains(a)).collect();
        if missing.is_empty() {
            continue;
        }
        let album = find_or_fail(&mut db, album_id, Some(user), false).await?;
        result = json!({ "success": true });
        touch(&mut db, &album, missing[0]).await?;
        add_asset_ids(&mut db, album_id, &missing).await?;
        touched.push((album_id, members(&album), recipients(&album, user)));
    }
    for (album_id, members, recipients) in touched {
        imora_core::socket::events::album_updated(state, album_id, &members);
        crate::notifications::album_update(state, album_id, &recipients);
    }
    Ok(result)
}

/// `removeAssets`.
pub async fn remove_assets(state: &AppState, auth: &AuthContext, id: Uuid, dto: BulkIds) -> ApiResult<Value> {
    let db = &mut state.db();
    access::require(db, auth, Permission::AlbumAssetDelete, &[id]).await?;
    let album = find_or_fail(db, id, Some(auth.user.id), false).await?;

    let can_always = !access::check(db, auth, Permission::AlbumDelete, &HashSet::from([id])).await?.is_empty();
    let mut existing = album_asset_ids(db, id, &dto.ids).await?;
    let allowed: HashSet<Uuid> = if can_always {
        existing.clone()
    } else {
        let ids: Vec<Uuid> = existing.iter().copied().collect();
        shareable_assets(db, auth, &ids).await?.into_iter().collect()
    };

    let mut results: Vec<(Uuid, Option<&str>)> = Vec::new();
    for &asset in &dto.ids {
        if !existing.contains(&asset) {
            results.push((asset, Some("not_found")));
        } else if !allowed.contains(&asset) {
            results.push((asset, Some("no_permission")));
        } else {
            existing.remove(&asset);
            results.push((asset, None));
        }
    }
    let removed: Vec<Uuid> = results.iter().filter(|(_, e)| e.is_none()).map(|(a, _)| *a).collect();
    if !removed.is_empty() {
        let mut sql = Sql::default();
        let (album, list) = (sql.param(id), sql.uuids(&removed));
        sql.push(&format!(
            r#"delete from album_asset where "albumId" = {album}::uuid and "assetId" = any({list}) returning "assetId""#
        ));
        sql.uuids_column(db).await?;
    }

    let not_found: Vec<Uuid> = results.iter().filter(|(_, e)| *e == Some("not_found")).map(|(a, _)| *a).collect();
    if !not_found.is_empty() {
        let contributed = contributed_ids(db, id, &not_found).await?;
        if !contributed.is_empty() {
            let mut sql = Sql::default();
            let ids: Vec<Uuid> = contributed.iter().copied().collect();
            let (album, list) = (sql.param(id), sql.uuids(&ids));
            sql.push(&format!(r#"delete from album_space_asset where "albumId" = {album}::uuid and "assetId" = any({list}) returning "assetId""#));
            sql.uuids_column(db).await?;
            for (asset, error) in &mut results {
                if contributed.contains(asset) {
                    *error = None;
                }
            }
        }
    }

    let all_removed: Vec<Uuid> = results.iter().filter(|(_, e)| e.is_none()).map(|(a, _)| *a).collect();
    if album.album_thumbnail_asset_id.is_some_and(|thumbnail| all_removed.contains(&thumbnail)) {
        update_thumbnails(db).await?;
    }
    if !all_removed.is_empty() {
        imora_core::socket::events::album_updated(state, id, &members(&album));
    }
    Ok(Value::Array(results.into_iter().map(|(a, e)| bulk_result(a, e)).collect()))
}

/// `addUsers`.
pub async fn add_users(state: &AppState, auth: &AuthContext, id: Uuid, dto: AddUsers) -> ApiResult<Value> {
    let mut db = state.db();
    access::require(&mut db, auth, Permission::AlbumShare, &[id]).await?;
    let album = find_or_fail(&mut db, id, Some(auth.user.id), false).await?;

    for member in dto.album_users {
        if member.role == "owner" {
            return Err(ApiError::bad_request("Cannot add another owner"));
        }
        if album.album_users.iter().any(|u| u.user.id == member.user_id) {
            continue;
        }
        if !user_exists(&mut db, member.user_id).await? {
            tracing::debug!("adding user to album failed: user not found");
            return Err(ApiError::bad_request("Invalid user"));
        }
        let mut sql = Sql::default();
        let (user, album_id, role) = (sql.param(member.user_id), sql.param(id), sql.param(&member.role));
        sql.push(&format!(
            r#"insert into album_user ("userId", "albumId", role) values ({user}::uuid, {album_id}::uuid, {role}::album_user_role_enum) returning "albumId""#
        ));
        sql.uuids_column(&mut db).await?;
        crate::notifications::album_invite(state, id, member.user_id, &auth.user.name).await;
    }

    let album = find_or_fail(&mut db, id, Some(auth.user.id), true).await?;
    Ok(to_json(map_album(&album)))
}

/// `removeUser`, `me` leaves the album.
pub async fn remove_user(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid, user_id: &str) -> ApiResult<()> {
    let target: Uuid = if user_id == "me" { auth.user.id } else { user_id.parse().map_err(ApiError::internal)? };
    let album = find_or_fail(db, id, Some(auth.user.id), false).await?;
    let Some(member) = album.album_users.iter().find(|u| u.user.id == target) else {
        return Err(ApiError::bad_request("Album not shared with user"));
    };
    let owners = album.album_users.iter().filter(|u| u.role == "owner").count();
    if member.role == "owner" && owners == 1 {
        return Err(ApiError::bad_request("Cannot remove the last album owner"));
    }
    if auth.user.id != target {
        access::require(db, auth, Permission::AlbumShare, &[id]).await?;
    }
    let mut sql = Sql::default();
    let (user, album) = (sql.param(target), sql.param(id));
    sql.push(&format!(
        r#"delete from album_user where "userId" = {user}::uuid and "albumId" = {album}::uuid returning "albumId""#
    ));
    sql.uuids_column(db).await?;
    Ok(())
}

/// `updateUser`. gallery looks the album up with the target as the caller, so `me` fails in sql.
pub async fn update_user(
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    id: Uuid,
    user_id: &str,
    dto: UpdateAlbumUser,
) -> ApiResult<()> {
    access::require(db, auth, Permission::AlbumShare, &[id]).await?;
    let target: Uuid = user_id
        .parse()
        .map_err(|_| ApiError::internal(format_args!("invalid input syntax for type uuid: {user_id}")))?;
    let album = find_or_fail(db, id, Some(target), false).await?;
    if album.owner().is_some_and(|owner| owner.user.id == target) {
        return Err(ApiError::bad_request("User is owner"));
    }
    let mut sql = Sql::default();
    let (role, user, album) = (sql.param(&dto.role), sql.param(target), sql.param(id));
    sql.push(&format!(
        r#"update album_user set role = {role}::album_user_role_enum where "userId" = {user}::uuid and "albumId" = {album}::uuid returning "albumId""#
    ));
    sql.uuids_column(db).await?;
    Ok(())
}
