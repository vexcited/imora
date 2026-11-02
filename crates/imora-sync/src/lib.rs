//! gallery's `/sync` stream for the mobile apps: json lines of what changed since each ack the
//! session stored, in `SYNC_TYPES_ORDER`, then `SyncCompleteV1`.
//!
//! every query builds a row's `data` object in sql with the key order gallery's destructuring
//! leaves, and the values in the form its driver gives them: dates as javascript iso strings,
//! checksums and thumbhashes as base64. queries that gallery builds as a union run its union as a
//! subquery, so the rows it keeps and their order stay the same.

use std::collections::HashMap;

use axum::body::{Body, Bytes};
use serde_json::Value;
use tokio::sync::mpsc;
use uuid::Uuid;

use imora_core::{
    asset_response::PROJECTED_DURATION,
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    favorites,
    state::AppState,
};
use imora_js as js;

const COMPLETE_ID: &str = "complete";
const MAX_DAYS: i64 = 30;

/// `SyncRequestType`, in gallery's declaration order.
pub const REQUEST_TYPES: [&str; 46] = [
    "AlbumsV1",
    "AlbumsV2",
    "AlbumUsersV1",
    "AlbumToAssetsV1",
    "AlbumAssetsV1",
    "AlbumAssetsV2",
    "AlbumAssetExifsV1",
    "AssetsV1",
    "AssetsV2",
    "AssetExifsV1",
    "AssetEditsV1",
    "AssetMetadataV1",
    "AssetOcrV1",
    "AssetFavoritesV1",
    "AuthUsersV1",
    "AuthUsersV2",
    "MemoriesV1",
    "MemoryToAssetsV1",
    "PartnersV1",
    "PartnerAssetsV1",
    "PartnerAssetsV2",
    "PartnerAssetExifsV1",
    "PartnerStacksV1",
    "StacksV1",
    "UsersV1",
    "PeopleV1",
    "AssetFacesV1",
    "AssetFacesV2",
    "AssetFacesV3",
    "UserMetadataV1",
    "SharedSpacesV1",
    "SharedSpaceMembersV1",
    "SharedSpaceAssetsV1",
    "SharedSpaceAssetExifsV1",
    "SharedSpaceToAssetsV1",
    "LibrariesV1",
    "LibraryAssetsV1",
    "LibraryAssetExifsV1",
    "SharedSpaceLibrariesV1",
    "SharedSpaceAlbumsV1",
    "SharedSpaceAlbumLinksV1",
    "SharedSpaceAlbumFoldersV1",
    "SharedSpaceAlbumToAssetsV1",
    "SharedSpaceAlbumAssetsV1",
    "SharedSpaceAlbumAssetExifsV1",
    "SharedSpaceAlbumHiddensV1",
];

/// `SYNC_TYPES_ORDER`.
const ORDER: [&str; 46] = [
    "AuthUsersV1",
    "AuthUsersV2",
    "UsersV1",
    "PartnersV1",
    "AssetsV1",
    "AssetsV2",
    "StacksV1",
    "PartnerAssetsV1",
    "PartnerAssetsV2",
    "PartnerStacksV1",
    "AlbumAssetsV1",
    "AlbumAssetsV2",
    "AlbumsV1",
    "AlbumsV2",
    "AlbumUsersV1",
    "AlbumToAssetsV1",
    "AssetExifsV1",
    "AlbumAssetExifsV1",
    "AssetOcrV1",
    "PartnerAssetExifsV1",
    "PeopleV1",
    "AssetFacesV1",
    "AssetFacesV2",
    "AssetFacesV3",
    "UserMetadataV1",
    "AssetMetadataV1",
    "AssetEditsV1",
    "SharedSpacesV1",
    "SharedSpaceMembersV1",
    "SharedSpaceAssetsV1",
    "SharedSpaceToAssetsV1",
    "SharedSpaceAssetExifsV1",
    "LibrariesV1",
    "SharedSpaceLibrariesV1",
    "LibraryAssetsV1",
    "LibraryAssetExifsV1",
    "SharedSpaceAlbumsV1",
    "SharedSpaceAlbumFoldersV1",
    "SharedSpaceAlbumLinksV1",
    "SharedSpaceAlbumHiddensV1",
    "SharedSpaceAlbumToAssetsV1",
    "SharedSpaceAlbumAssetsV1",
    "SharedSpaceAlbumAssetExifsV1",
    "AssetFavoritesV1",
    "MemoriesV1",
    "MemoryToAssetsV1",
];

/// gallery's own request types, which a stock immich app never asks for.
const FORK_TYPES: [&str; 18] = [
    "SharedSpacesV1",
    "SharedSpaceMembersV1",
    "SharedSpaceAssetsV1",
    "SharedSpaceToAssetsV1",
    "SharedSpaceAssetExifsV1",
    "LibrariesV1",
    "SharedSpaceLibrariesV1",
    "LibraryAssetsV1",
    "LibraryAssetExifsV1",
    "SharedSpaceAlbumsV1",
    "SharedSpaceAlbumFoldersV1",
    "SharedSpaceAlbumLinksV1",
    "SharedSpaceAlbumHiddensV1",
    "SharedSpaceAlbumToAssetsV1",
    "SharedSpaceAlbumAssetsV1",
    "SharedSpaceAlbumAssetExifsV1",
    "SharedSpaceStacksV1",
    "AssetFavoritesV1",
];

/// `SyncEntityType`.
pub const ENTITY_TYPES: [&str; 108] = [
    "AuthUserV1",
    "AuthUserV2",
    "UserV1",
    "UserDeleteV1",
    "AssetV1",
    "AssetV2",
    "AssetDeleteV1",
    "AssetExifV1",
    "AssetEditV1",
    "AssetEditDeleteV1",
    "AssetMetadataV1",
    "AssetMetadataDeleteV1",
    "AssetOcrV1",
    "AssetOcrDeleteV1",
    "AssetFavoriteV1",
    "AssetFavoriteDeleteV1",
    "PartnerV1",
    "PartnerDeleteV1",
    "PartnerAssetV1",
    "PartnerAssetV2",
    "PartnerAssetBackfillV1",
    "PartnerAssetBackfillV2",
    "PartnerAssetDeleteV1",
    "PartnerAssetExifV1",
    "PartnerAssetExifBackfillV1",
    "PartnerStackBackfillV1",
    "PartnerStackDeleteV1",
    "PartnerStackV1",
    "AlbumV1",
    "AlbumV2",
    "AlbumDeleteV1",
    "AlbumUserV1",
    "AlbumUserBackfillV1",
    "AlbumUserDeleteV1",
    "AlbumAssetCreateV1",
    "AlbumAssetCreateV2",
    "AlbumAssetUpdateV1",
    "AlbumAssetUpdateV2",
    "AlbumAssetBackfillV1",
    "AlbumAssetBackfillV2",
    "AlbumAssetExifCreateV1",
    "AlbumAssetExifUpdateV1",
    "AlbumAssetExifBackfillV1",
    "AlbumToAssetV1",
    "AlbumToAssetDeleteV1",
    "AlbumToAssetBackfillV1",
    "MemoryV1",
    "MemoryDeleteV1",
    "MemoryToAssetV1",
    "MemoryToAssetDeleteV1",
    "StackV1",
    "StackDeleteV1",
    "PersonV1",
    "PersonDeleteV1",
    "AssetFaceV1",
    "AssetFaceV2",
    "AssetFaceV3",
    "AssetFaceDeleteV1",
    "UserMetadataV1",
    "UserMetadataDeleteV1",
    "SharedSpaceV1",
    "SharedSpaceDeleteV1",
    "SharedSpaceMemberV1",
    "SharedSpaceMemberDeleteV1",
    "SharedSpaceMemberBackfillV1",
    "SharedSpaceAssetCreateV1",
    "SharedSpaceAssetUpdateV1",
    "SharedSpaceAssetBackfillV1",
    "SharedSpaceAssetExifCreateV1",
    "SharedSpaceAssetExifUpdateV1",
    "SharedSpaceAssetExifBackfillV1",
    "SharedSpaceToAssetV1",
    "SharedSpaceToAssetDeleteV1",
    "SharedSpaceToAssetBackfillV1",
    "LibraryV1",
    "LibraryDeleteV1",
    "LibraryAssetCreateV1",
    "LibraryAssetDeleteV1",
    "LibraryAssetBackfillV1",
    "LibraryAssetExifCreateV1",
    "LibraryAssetExifBackfillV1",
    "SharedSpaceLibraryV1",
    "SharedSpaceLibraryDeleteV1",
    "SharedSpaceLibraryBackfillV1",
    "SharedSpaceAlbumV1",
    "SharedSpaceAlbumDeleteV1",
    "SharedSpaceAlbumBackfillV1",
    "SharedSpaceAlbumLinkV1",
    "SharedSpaceAlbumLinkDeleteV1",
    "SharedSpaceAlbumLinkBackfillV1",
    "SharedSpaceAlbumHiddenV1",
    "SharedSpaceAlbumHiddenDeleteV1",
    "SharedSpaceAlbumHiddenBackfillV1",
    "SharedSpaceAlbumFolderV1",
    "SharedSpaceAlbumFolderDeleteV1",
    "SharedSpaceAlbumFolderBackfillV1",
    "SharedSpaceAlbumToAssetV1",
    "SharedSpaceAlbumToAssetDeleteV1",
    "SharedSpaceAlbumToAssetBackfillV1",
    "SharedSpaceAlbumAssetCreateV1",
    "SharedSpaceAlbumAssetUpdateV1",
    "SharedSpaceAlbumAssetBackfillV1",
    "SharedSpaceAlbumAssetExifCreateV1",
    "SharedSpaceAlbumAssetExifUpdateV1",
    "SharedSpaceAlbumAssetExifBackfillV1",
    "SyncAckV1",
    "SyncResetV1",
    "SyncCompleteV1",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Ack {
    pub kind: String,
    pub update_id: String,
    pub extra_id: Option<String>,
}

/// `fromAck`: `type|updateId|extraId`, split at most three ways.
pub fn from_ack(ack: &str) -> Ack {
    let mut parts = ack.splitn(3, '|');
    Ack {
        kind: parts.next().unwrap_or_default().to_owned(),
        update_id: parts.next().unwrap_or_default().to_owned(),
        extra_id: parts.next().map(str::to_owned),
    }
}

/// `toAck`.
pub fn to_ack(kind: &str, update_id: &str, extra_id: Option<&str>) -> String {
    match extra_id {
        Some(extra) => format!("{kind}|{update_id}|{extra}"),
        None => format!("{kind}|{update_id}"),
    }
}

fn session_required() -> ApiError {
    ApiError::forbidden("Sync endpoints cannot be used with API keys")
}

/// `getAcks`: the session's stored checkpoints, as gallery reads them.
pub async fn get_acks(db: &mut imora_core::db::Db, auth: &AuthContext) -> ApiResult<Value> {
    let session = auth.session.as_ref().ok_or_else(session_required)?;
    let mut sql = Sql::default();
    let id = sql.param(session.id);
    sql.push(&format!(
        r#"select coalesce(json_agg(json_build_object('type', "type", 'ack', "ack")), '[]')::text from (select "type", "ack" from "session_sync_checkpoint" where "sessionId" = {id}::uuid) as rows"#
    ));
    serde_json::from_str(&sql.text(db).await?.unwrap_or_else(|| "[]".into())).map_err(ApiError::internal)
}

/// `resetSyncProgress`.
async fn reset_progress(db: &mut imora_core::db::Db, session: Uuid) -> ApiResult<()> {
    let mut tx = db.transaction().await?;
    let mut sql = Sql::default();
    let id = sql.param(session);
    sql.push(&format!(r#"update "session" set "isPendingSyncReset" = false where "id" = {id}::uuid"#));
    sql.execute(&mut tx).await?;
    let mut sql = Sql::default();
    let id = sql.param(session);
    sql.push(&format!(r#"delete from "session_sync_checkpoint" where "sessionId" = {id}::uuid"#));
    sql.execute(&mut tx).await?;
    tx.commit().await?;
    Ok(())
}

/// `upsertAll` of checkpoints.
/// an empty list builds `values` with nothing after it, which postgres rejects like kysely's.
async fn upsert_checkpoints(db: &mut imora_core::db::Db, session: Uuid, acks: &[(String, String)]) -> ApiResult<()> {
    let mut sql = Sql::default();
    let mut rows = Vec::new();
    for (kind, ack) in acks {
        let (s, k, a) = (sql.param(session), sql.param(kind), sql.param(ack));
        rows.push(format!("({s}::uuid, {k}, {a})"));
    }
    sql.push(&format!(
        r#"insert into "session_sync_checkpoint" ("sessionId", "type", "ack") values {} on conflict ("sessionId", "type") do update set "ack" = "excluded"."ack""#,
        rows.join(", ")
    ));
    sql.execute(db).await?;
    Ok(())
}

/// `setAcks`: the last ack of each type wins, a reset ack clears the progress instead.
pub async fn set_acks(db: &mut imora_core::db::Db, auth: &AuthContext, acks: &[String]) -> ApiResult<()> {
    let session = auth.session.as_ref().ok_or_else(session_required)?;
    let mut checkpoints: Vec<(String, String)> = Vec::new();
    for ack in acks {
        let kind = from_ack(ack).kind;
        if kind == "SyncResetV1" {
            return reset_progress(db, session.id).await;
        }
        if !ENTITY_TYPES.contains(&kind.as_str()) {
            return Err(ApiError::bad_request(format!("Invalid ack type: {kind}")));
        }
        match checkpoints.iter_mut().find(|(k, _)| *k == kind) {
            Some(existing) => existing.1 = ack.clone(),
            None => checkpoints.push((kind, ack.clone())),
        }
    }
    upsert_checkpoints(db, session.id, &checkpoints).await
}

/// `deleteAcks`: the given types, or every checkpoint of the session.
pub async fn delete_acks(db: &mut imora_core::db::Db, auth: &AuthContext, types: Option<&[String]>) -> ApiResult<()> {
    let session = auth.session.as_ref().ok_or_else(session_required)?;
    let mut sql = Sql::default();
    let id = sql.param(session.id);
    let mut query = format!(r#"delete from "session_sync_checkpoint" where "sessionId" = {id}::uuid"#);
    if let Some(types) = types {
        if types.is_empty() {
            // kysely renders `in ()`, which postgres rejects.
            query.push_str(r#" and "type" in ()"#);
        } else {
            let list: Vec<String> = types.iter().map(|t| sql.param(t)).collect();
            query.push_str(&format!(r#" and "type" in ({})"#, list.join(", ")));
        }
    }
    sql.push(&query);
    sql.execute(db).await?;
    Ok(())
}

/// what the stream task hands the response: lines, or an error once nothing was written yet.
enum Event {
    Line(Bytes),
    Fail(ApiError),
}

struct Out {
    tx: mpsc::Sender<Event>,
}

/// the client went away, the stream stops quietly like gallery's `ClientDisconnectedError`.
struct Closed;

impl Out {
    async fn line(
        &self,
        kind: &str,
        data: &str,
        ack_kind: Option<&str>,
        ids: (&str, Option<&str>),
    ) -> Result<(), Closed> {
        let ack = to_ack(ack_kind.unwrap_or(kind), ids.0, ids.1);
        let text = format!(
            "{{\"type\":{},\"data\":{},\"ack\":{}}}\n",
            serde_json::to_string(kind).unwrap_or_default(),
            data,
            serde_json::to_string(&ack).unwrap_or_default()
        );
        self.tx.send(Event::Line(Bytes::from(text))).await.map_err(|_| Closed)
    }

    async fn backfill_complete(&self, kind: &str, id: &str) -> Result<(), Closed> {
        self.line("SyncAckV1", "{}", Some(kind), (id, Some(COMPLETE_ID))).await
    }
}

/// an error inside the stream: a closed client ends it, anything else is reported.
enum Stop {
    Closed,
    Error(ApiError),
}

impl From<Closed> for Stop {
    fn from(_: Closed) -> Self {
        Stop::Closed
    }
}

impl From<ApiError> for Stop {
    fn from(error: ApiError) -> Self {
        Stop::Error(error)
    }
}

type Flow = Result<(), Stop>;

/// the sql for a javascript `Date` of a timestamp column, as `toISOString` prints it.
fn ts(column: &str) -> String {
    format!(r#"to_char({column} at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"')"#)
}

/// a `date` column, which the driver reads as midnight utc.
fn date(column: &str) -> String {
    format!(r#"to_char({column}, 'YYYY-MM-DD"T00:00:00.000Z"')"#)
}

/// `hexOrBufferToBase64` of a bytea column.
fn base64(column: &str) -> String {
    format!(r#"replace(encode({column}, 'base64'), E'\n', '')"#)
}

/// `json_build_object` of `(key, expression)` pairs, in order.
fn object(fields: &[(&str, String)]) -> String {
    let pairs: Vec<String> = fields.iter().map(|(key, expr)| format!("'{key}', {expr}")).collect();
    format!("json_build_object({})::text", pairs.join(", "))
}

fn plain(column: &str) -> String {
    column.to_owned()
}

/// the rows of a stream query: its ack ids and the compact `data` text.
struct Row {
    first: String,
    second: Option<String>,
    data: String,
}

/// runs `query`, which selects the ack id, maybe a second id, then the data object.
async fn rows(state: &AppState, sql: Sql, with_second: bool) -> ApiResult<Vec<Row>> {
    let raw = sql.text_rows(&mut state.db()).await?;
    let mut out = Vec::with_capacity(raw.len());
    for mut row in raw {
        let data = row.pop().flatten().unwrap_or_else(|| "{}".into());
        // what the pg driver's `JSON.parse` then `JSON.stringify` give, without building the value.
        let data = js::restringify(&data).map_err(ApiError::internal)?;
        let second = if with_second { row.pop().flatten() } else { None };
        let first = row.pop().flatten().unwrap_or_default();
        out.push(Row { first, second, data });
    }
    Ok(out)
}

/// the pieces every query shares: `nowId`, the user and the ack of the stream being read.
struct Query<'a> {
    now: &'a str,
    user: Uuid,
    ack: Option<&'a Ack>,
}

/// `upsertQuery`/`auditQuery`: `column < nowId`, after the ack, ascending.
fn window(sql: &mut Sql, column: &str, q: &Query) -> String {
    let now = sql.param(q.now);
    let mut clause = format!("{column} < {now}::uuid");
    if let Some(ack) = q.ack {
        let after = sql.param(&ack.update_id);
        clause.push_str(&format!(" and {column} > {after}::uuid"));
    }
    clause
}

/// `backfillQuery`: up to the upsert checkpoint, after where the last backfill stopped.
fn backfill_window(sql: &mut Sql, column: &str, now: &str, before: &str, after: Option<&str>) -> String {
    let (now, before) = (sql.param(now), sql.param(before));
    let mut clause = format!("{column} < {now}::uuid and {column} <= {before}::uuid");
    if let Some(after) = after {
        let after = sql.param(after);
        clause.push_str(&format!(" and {column} > {after}::uuid"));
    }
    clause
}

/// the sql a backfill runs for one entity: before, after, the entity id.
type BackfillSql<'a> = dyn Fn(&mut Sql, &str, Option<&str>, &str) -> String + Sync + 'a;
/// the sql of the updates of rows a client already has, given the create checkpoint.
type UpdatesSql<'a> = dyn Fn(&mut Sql, &Query, &str) -> String + Sync + 'a;
/// the sql of new rows.
type CreatesSql<'a> = dyn Fn(&mut Sql, &Query) -> String + Sync + 'a;
/// the extra `where` of a stream.
type FilterSql<'a> = dyn Fn(&mut Sql) -> String + Sync + 'a;

/// a stream's checkpoints by entity type.
type Checkpoints = HashMap<String, Ack>;

struct Ctx<'a> {
    state: &'a AppState,
    out: &'a Out,
    now: String,
    user: Uuid,
    session: Uuid,
    checkpoints: &'a Checkpoints,
    fork_aware: bool,
}

impl Ctx<'_> {
    fn query<'b>(&'b self, kind: &str) -> Query<'b> {
        Query { now: &self.now, user: self.user, ack: self.checkpoints.get(kind) }
    }

    async fn send_rows(&self, kind: &str, rows: Vec<Row>) -> Flow {
        for row in rows {
            self.out.line(kind, &row.data, None, (&row.first, row.second.as_deref())).await?;
        }
        Ok(())
    }

    /// `upsertBackfillCheckpoint`.
    async fn backfill_checkpoint(&self, kind: &str, create_id: &str) -> Flow {
        let ack = to_ack(kind, create_id, Some(COMPLETE_ID));
        upsert_checkpoints(&mut self.state.db(), self.session, &[(kind.to_owned(), ack)]).await?;
        Ok(())
    }
}

/// `isEntityBackfillComplete`.
fn backfill_complete(create_id: &str, checkpoint: Option<&Ack>) -> bool {
    checkpoint.is_some_and(|c| c.update_id == create_id && c.extra_id.as_deref() == Some(COMPLETE_ID))
}

/// `getStartId`.
fn start_id<'a>(create_id: &str, checkpoint: Option<&'a Ack>) -> Option<&'a str> {
    checkpoint.filter(|c| c.update_id == create_id).and_then(|c| c.extra_id.as_deref())
}

// the data objects, in the key order gallery's destructuring leaves.

/// `columns.syncAsset` run through `mapSyncAssetV2`: checksum and thumbhash move to the end.
fn asset_v2(favorite: &str, partner_order: bool) -> String {
    asset_object(favorite, partner_order, plain(PROJECTED_DURATION))
}

/// `mapSyncAssetV1`: `asset_v2` with the duration written as `formatSecondsToDuration` does.
fn asset_v1(favorite: &str) -> String {
    asset_object(favorite, false, duration(&format!("({PROJECTED_DURATION})")))
}

/// `formatSecondsToDuration` of milliseconds, `HH:MM:SS.ffffff` with at least two hour digits.
fn duration(column: &str) -> String {
    let hours = format!("({column} / 3600000)::text");
    format!(
        r#"lpad({hours}, greatest(2, length({hours})), '0') || ':' || lpad((({column} % 3600000) / 60000)::text, 2, '0') || ':' || lpad((({column} % 60000) / 1000)::text, 2, '0') || '.' || lpad(({column} % 1000)::text, 3, '0') || '000'"#
    )
}

fn asset_object(favorite: &str, partner_order: bool, duration: String) -> String {
    let mut fields = vec![
        ("id", plain(r#""asset"."id""#)),
        ("ownerId", plain(r#""asset"."ownerId""#)),
        ("originalFileName", plain(r#""asset"."originalFileName""#)),
        ("fileCreatedAt", ts(r#""asset"."fileCreatedAt""#)),
        ("fileModifiedAt", ts(r#""asset"."fileModifiedAt""#)),
    ];
    if partner_order {
        fields.push(("localDateTime", ts(r#""asset"."localDateTime""#)));
        fields.push(("createdAt", ts(r#""asset"."createdAt""#)));
    } else {
        fields.push(("createdAt", ts(r#""asset"."createdAt""#)));
        fields.push(("localDateTime", ts(r#""asset"."localDateTime""#)));
    }
    fields.push(("type", plain(r#""asset"."type""#)));
    fields.push(("deletedAt", ts(r#""asset"."deletedAt""#)));
    let favorite_first = favorite == "own";
    if favorite_first {
        fields.push(("isFavorite", plain(r#""asset"."isFavorite""#)));
    }
    fields.push(("visibility", plain(r#""asset"."visibility""#)));
    fields.push(("duration", duration));
    for (key, expr) in [
        ("livePhotoVideoId", r#""asset"."livePhotoVideoId""#),
        ("stackId", r#""asset"."stackId""#),
        ("libraryId", r#""asset"."libraryId""#),
        ("width", r#""asset"."width""#),
        ("height", r#""asset"."height""#),
        ("isEdited", r#""asset"."isEdited""#),
    ] {
        fields.push((key, plain(expr)));
    }
    if !favorite_first {
        fields.push(("isFavorite", favorite.to_owned()));
    }
    fields.push(("checksum", base64(r#""asset"."checksum""#)));
    fields.push(("thumbhash", base64(r#""asset"."thumbhash""#)));
    object(&fields)
}

/// the favorite of an asset the viewer may not own: the viewer's own `asset_favorite` row.
fn viewer_favorite(sql: &mut Sql, user: Uuid) -> String {
    favorites::exists_for(&format!("{}::uuid", sql.param(user)), r#""asset"."id""#)
}

/// `columns.syncSharedSpaceAsset`, `syncLibraryAsset` and `syncAlbumAsset`, which are the same.
const SHARED_ASSET_COLUMNS: [&str; 19] = [
    "id",
    "ownerId",
    "originalFileName",
    "thumbhash",
    "checksum",
    "fileCreatedAt",
    "fileModifiedAt",
    "createdAt",
    "localDateTime",
    "type",
    "deletedAt",
    "visibility",
    "duration",
    "livePhotoVideoId",
    "stackId",
    "libraryId",
    "width",
    "height",
    "isEdited",
];

/// `columns.syncAssetExif`.
const EXIF_COLUMNS: [&str; 25] = [
    "assetId",
    "description",
    "exifImageWidth",
    "exifImageHeight",
    "fileSizeInByte",
    "orientation",
    "dateTimeOriginal",
    "modifyDate",
    "timeZone",
    "latitude",
    "longitude",
    "projectionType",
    "city",
    "state",
    "country",
    "make",
    "model",
    "lensModel",
    "fNumber",
    "focalLength",
    "iso",
    "exposureTime",
    "profileDescription",
    "rating",
    "fps",
];

/// the raw columns a union arm selects, qualified by `table`.
fn columns(table: &str, names: &[&str]) -> String {
    names.iter().map(|name| format!(r#""{table}"."{name}""#)).collect::<Vec<_>>().join(", ")
}

/// `columns.syncAssetExif` as a data object.
fn exif() -> String {
    let fields: Vec<(&str, String)> = EXIF_COLUMNS
        .iter()
        .map(|name| {
            let column = format!(r#""asset_exif"."{name}""#);
            let expr = if matches!(*name, "dateTimeOriginal" | "modifyDate") { ts(&column) } else { column };
            (*name, expr)
        })
        .collect();
    object(&fields)
}

/// `columns.syncStack`.
fn stack() -> String {
    object(&[
        ("id", plain(r#""stack"."id""#)),
        ("createdAt", ts(r#""stack"."createdAt""#)),
        ("updatedAt", ts(r#""stack"."updatedAt""#)),
        ("primaryAssetId", plain(r#""stack"."primaryAssetId""#)),
        ("ownerId", plain(r#""stack"."ownerId""#)),
    ])
}

/// `columns.syncUser` without `updateId` and `profileImagePath`, `hasProfileImage` last.
fn user(extra: &[(&str, String)]) -> String {
    let mut fields = vec![
        ("id", plain(r#""user"."id""#)),
        ("name", plain(r#""user"."name""#)),
        ("email", plain(r#""user"."email""#)),
        ("avatarColor", plain(r#""user"."avatarColor""#)),
        ("deletedAt", ts(r#""user"."deletedAt""#)),
        ("profileChangedAt", ts(r#""user"."profileChangedAt""#)),
    ];
    fields.extend(extra.iter().cloned());
    fields.push((
        "hasProfileImage",
        plain(r#"("user"."profileImagePath" is not null and "user"."profileImagePath" != '')"#),
    ));
    object(&fields)
}

/// the album sql shared by both album streams, `description ?? ''` in place.
fn album_v2() -> Vec<(&'static str, String)> {
    vec![
        ("id", plain(r#""album"."id""#)),
        ("name", plain(r#""album"."albumName""#)),
        ("description", plain(r#"coalesce("album"."description", '')"#)),
        ("createdAt", ts(r#""album"."createdAt""#)),
        ("updatedAt", ts(r#""album"."updatedAt""#)),
        ("thumbnailAssetId", plain(r#""album"."albumThumbnailAssetId""#)),
        ("isActivityEnabled", plain(r#""album"."isActivityEnabled""#)),
        ("order", plain(r#""album"."order""#)),
    ]
}

fn partner_owners(sql: &mut Sql, user: Uuid) -> String {
    let user = sql.param(user);
    format!(r#"(select "sharedById" from "partner" where "sharedWithId" = {user}::uuid)"#)
}

fn user_albums(sql: &mut Sql, user: Uuid) -> String {
    let user = sql.param(user);
    format!(r#"(select "album_user"."albumId" as "id" from "album_user" where "album_user"."userId" = {user}::uuid)"#)
}

/// an audit stream: `(auditId, data)` rows of `table` in id order.
async fn deletes(ctx: &Ctx<'_>, kind: &str, table: &str, fields: &[(&str, &str)], filter: &FilterSql<'_>) -> Flow {
    let q = ctx.query(kind);
    let mut sql = Sql::default();
    let id = format!(r#""{table}"."id""#);
    let window = window(&mut sql, &id, &q);
    let filter = filter(&mut sql);
    let data: Vec<(&str, String)> = fields.iter().map(|(k, e)| (*k, (*e).to_owned())).collect();
    sql.push(&format!(
        r#"select {id}::text, {} from "{table}" where {window} and {filter} order by {id} asc"#,
        object(&data)
    ));
    let rows = rows(ctx.state, sql, false).await?;
    ctx.send_rows(kind, rows).await
}

/// an upsert stream: `(updateId, data)` rows ordered by `updateId`.
async fn upserts(ctx: &Ctx<'_>, kind: &str, from: &str, column: &str, data: &str, filter: &FilterSql<'_>) -> Flow {
    upserts_with(ctx, kind, from, column, &|_| data.to_owned(), filter).await
}

/// `upserts` with a data object that binds parameters.
async fn upserts_with(
    ctx: &Ctx<'_>,
    kind: &str,
    from: &str,
    column: &str,
    data: &FilterSql<'_>,
    filter: &FilterSql<'_>,
) -> Flow {
    let q = ctx.query(kind);
    let mut sql = Sql::default();
    let data = data(&mut sql);
    let window = window(&mut sql, column, &q);
    let filter = filter(&mut sql);
    sql.push(&format!(
        r#"select {column}::text, {data} from {from} where {window} and {filter} order by {column} asc"#
    ));
    let rows = rows(ctx.state, sql, false).await?;
    ctx.send_rows(kind, rows).await
}

/// `getCreatedAfter` rows: the entity id and its `createId`.
async fn created_after(
    ctx: &Ctx<'_>,
    from: &str,
    id: &str,
    owner: &str,
    after: Option<&str>,
) -> ApiResult<Vec<(String, String)>> {
    created_after_where(ctx, from, id, owner, after, &|_| "true".into()).await
}

/// `created_after` with an extra filter on the entities.
async fn created_after_where(
    ctx: &Ctx<'_>,
    from: &str,
    id: &str,
    owner: &str,
    after: Option<&str>,
    extra: &FilterSql<'_>,
) -> ApiResult<Vec<(String, String)>> {
    let mut sql = Sql::default();
    let user = sql.param(ctx.user);
    let extra = extra(&mut sql);
    let mut filter = format!(r#"{owner} = {user}::uuid and {extra}"#);
    if let Some(after) = after {
        let after = sql.param(after);
        filter.push_str(&format!(r#" and "createId" >= {after}::uuid"#));
    }
    let now = sql.param(&ctx.now);
    sql.push(&format!(
        r#"select {id}::text, "createId"::text from {from} where {filter} and "createId" < {now}::uuid order by "createId" asc"#
    ));
    Ok(sql
        .text_rows(&mut ctx.state.db())
        .await?
        .into_iter()
        .map(|mut row| {
            let create = row.pop().flatten().unwrap_or_default();
            (row.pop().flatten().unwrap_or_default(), create)
        })
        .collect())
}

/// the partner and album backfill pattern: entities shared since the last checkpoint replay
/// their rows up to where the upserts already are, then the live upserts follow.
async fn backfills(
    ctx: &Ctx<'_>,
    backfill_kind: &str,
    upsert_kind: &str,
    entities: Vec<(String, String)>,
    query: &BackfillSql<'_>,
) -> Flow {
    let checkpoint = ctx.checkpoints.get(backfill_kind);
    if let Some(upsert) = ctx.checkpoints.get(upsert_kind) {
        for (entity, create_id) in &entities {
            if backfill_complete(create_id, checkpoint) {
                continue;
            }
            let start = start_id(create_id, checkpoint);
            let mut sql = Sql::default();
            let text = query(&mut sql, &upsert.update_id, start, entity);
            sql.push(&text);
            for row in rows(ctx.state, sql, false).await? {
                ctx.out.line(backfill_kind, &row.data, None, (create_id, Some(&row.first))).await?;
            }
            ctx.out.backfill_complete(backfill_kind, create_id).await?;
        }
    } else if let Some((_, last)) = entities.last() {
        ctx.backfill_checkpoint(backfill_kind, last).await?;
    }
    Ok(())
}

/// `AuthUserV2` makes `oauthId` nullable, where gallery's column keeps `''` for none and a newer
/// database keeps null.
async fn auth_users(ctx: &Ctx<'_>, kind: &str) -> Flow {
    let oauth_id =
        if kind == "AuthUserV2" { r#"nullif("user"."oauthId", '')"# } else { r#"coalesce("user"."oauthId", '')"# };
    let data = user(&[
        ("isAdmin", plain(r#""user"."isAdmin""#)),
        ("pinCode", plain(r#""user"."pinCode""#)),
        ("oauthId", plain(oauth_id)),
        ("storageLabel", plain(r#""user"."storageLabel""#)),
        ("quotaSizeInBytes", plain(r#""user"."quotaSizeInBytes""#)),
        ("quotaUsageInBytes", plain(r#""user"."quotaUsageInBytes""#)),
    ]);
    let user = ctx.user;
    upserts(ctx, kind, r#""user" as "user""#, r#""user"."updateId""#, &data, &|sql| {
        format!(r#""id" = {}::uuid"#, sql.param(user))
    })
    .await
}

async fn users(ctx: &Ctx<'_>) -> Flow {
    deletes(ctx, "UserDeleteV1", "user_audit", &[("userId", r#""userId""#)], &|_| "true".into()).await?;
    upserts(ctx, "UserV1", r#""user" as "user""#, r#""user"."updateId""#, &user(&[]), &|_| "true".into()).await
}

async fn partners(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    let either = move |sql: &mut Sql| {
        let (a, b) = (sql.param(user), sql.param(user));
        format!(r#"("sharedById" = {a}::uuid or "sharedWithId" = {b}::uuid)"#)
    };
    deletes(
        ctx,
        "PartnerDeleteV1",
        "partner_audit",
        &[("sharedById", r#""sharedById""#), ("sharedWithId", r#""sharedWithId""#)],
        &either,
    )
    .await?;
    let data = object(&[
        ("sharedById", plain(r#""partner"."sharedById""#)),
        ("sharedWithId", plain(r#""partner"."sharedWithId""#)),
        ("inTimeline", plain(r#""partner"."inTimeline""#)),
    ]);
    upserts(ctx, "PartnerV1", r#""partner" as "partner""#, r#""partner"."updateId""#, &data, &either).await
}

async fn assets(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(ctx, "AssetDeleteV1", "asset_audit", &[("assetId", r#""assetId""#)], &|sql| {
        format!(r#""ownerId" = {}::uuid"#, sql.param(user))
    })
    .await?;
    upserts(ctx, "AssetV2", r#""asset" as "asset""#, r#""asset"."updateId""#, &asset_v2("own", false), &|sql| {
        format!(r#""ownerId" = {}::uuid"#, sql.param(user))
    })
    .await
}

async fn stacks(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(ctx, "StackDeleteV1", "stack_audit", &[("stackId", r#""stackId""#)], &|sql| {
        format!(r#""userId" = {}::uuid"#, sql.param(user))
    })
    .await?;
    upserts(ctx, "StackV1", r#""stack" as "stack""#, r#""stack"."updateId""#, &stack(), &|sql| {
        format!(r#""ownerId" = {}::uuid"#, sql.param(user))
    })
    .await
}

async fn partner_entities(ctx: &Ctx<'_>, backfill_kind: &str) -> ApiResult<Vec<(String, String)>> {
    let after = ctx.checkpoints.get(backfill_kind).map(|c| c.update_id.as_str());
    created_after(ctx, r#""partner""#, r#""sharedById""#, r#""sharedWithId""#, after).await
}

async fn album_entities(ctx: &Ctx<'_>, backfill_kind: &str) -> ApiResult<Vec<(String, String)>> {
    let after = ctx.checkpoints.get(backfill_kind).map(|c| c.update_id.as_str());
    created_after(ctx, r#""album_user""#, r#""albumId""#, r#""userId""#, after).await
}

async fn partner_assets(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(ctx, "PartnerAssetDeleteV1", "asset_audit", &[("assetId", r#""assetId""#)], &|sql| {
        format!(r#""ownerId" in {}"#, partner_owners(sql, user))
    })
    .await?;
    let partners = partner_entities(ctx, "PartnerAssetBackfillV2").await?;
    let now = ctx.now.clone();
    backfills(ctx, "PartnerAssetBackfillV2", "PartnerAssetV2", partners, &|sql, before, after, partner| {
        let window = backfill_window(sql, r#""asset"."updateId""#, &now, before, after);
        let partner = sql.param(partner);
        let favorite = viewer_favorite(sql, user);
        format!(
            r#"select "asset"."updateId"::text, {} from "asset" as "asset" where {window} and "ownerId" = {partner}::uuid order by "asset"."updateId" asc"#,
            asset_v2(&favorite, true)
        )
    })
    .await?;
    upserts_with(
        ctx,
        "PartnerAssetV2",
        r#""asset" as "asset""#,
        r#""asset"."updateId""#,
        &|sql| asset_v2(&viewer_favorite(sql, user), true),
        &|sql| format!(r#""ownerId" in {}"#, partner_owners(sql, user)),
    )
    .await
}

async fn partner_stacks(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(ctx, "PartnerStackDeleteV1", "stack_audit", &[("stackId", r#""stackId""#)], &|sql| {
        format!(r#""userId" in {}"#, partner_owners(sql, user))
    })
    .await?;
    let partners = partner_entities(ctx, "PartnerStackBackfillV1").await?;
    let now = ctx.now.clone();
    backfills(ctx, "PartnerStackBackfillV1", "PartnerStackV1", partners, &|sql, before, after, partner| {
        let window = backfill_window(sql, r#""stack"."updateId""#, &now, before, after);
        let partner = sql.param(partner);
        format!(
            r#"select "stack"."updateId"::text, {} from "stack" as "stack" where {window} and "ownerId" = {partner}::uuid order by "stack"."updateId" asc"#,
            stack()
        )
    })
    .await?;
    upserts(ctx, "PartnerStackV1", r#""stack" as "stack""#, r#""stack"."updateId""#, &stack(), &|sql| {
        format!(r#""ownerId" in {}"#, partner_owners(sql, user))
    })
    .await
}

/// the album asset and album asset exif streams share one shape: backfill per album, updates of
/// rows the client already has up to `gate`, then new rows behind a first `SyncAckV1` for the updates.
async fn album_asset_like(
    ctx: &Ctx<'_>,
    kinds: (&str, &str, &str),
    entities: Vec<(String, String)>,
    gate: Option<&str>,
    backfill: &BackfillSql<'_>,
    updates: &UpdatesSql<'_>,
    creates: &CreatesSql<'_>,
) -> Flow {
    let (backfill_kind, update_kind, create_kind) = kinds;
    backfills(ctx, backfill_kind, create_kind, entities, backfill).await?;

    if let Some(gate) = gate {
        let q = ctx.query(update_kind);
        let mut sql = Sql::default();
        let text = updates(&mut sql, &q, gate);
        sql.push(&text);
        let rows = rows(ctx.state, sql, false).await?;
        ctx.send_rows(update_kind, rows).await?;
    }

    let q = ctx.query(create_kind);
    let mut sql = Sql::default();
    let text = creates(&mut sql, &q);
    sql.push(&text);
    let rows = rows(ctx.state, sql, false).await?;
    let mut first = true;
    for row in rows {
        if first {
            ctx.out.line("SyncAckV1", "{}", Some(update_kind), (&ctx.now, None)).await?;
            first = false;
        }
        ctx.out.line(create_kind, &row.data, None, (&row.first, None)).await?;
    }
    Ok(())
}

/// the updates of the album streams follow the create checkpoint.
fn create_gate<'a>(ctx: &'a Ctx<'_>, create_kind: &str) -> Option<&'a str> {
    ctx.checkpoints.get(create_kind).map(|c| c.update_id.as_str())
}

async fn album_assets(ctx: &Ctx<'_>) -> Flow {
    let (now, user) = (ctx.now.clone(), ctx.user);
    let albums = album_entities(ctx, "AlbumAssetBackfillV2").await?;
    album_asset_like(
        ctx,
        ("AlbumAssetBackfillV2", "AlbumAssetUpdateV2", "AlbumAssetCreateV2"),
        albums,
        create_gate(ctx, "AlbumAssetCreateV2"),
        &|sql, before, after, album| {
            let favorite = viewer_favorite(sql, user);
            let window = backfill_window(sql, r#""album_asset"."updateId""#, &now, before, after);
            let album = sql.param(album);
            format!(
                r#"select "album_asset"."updateId"::text, {} from "album_asset" as "album_asset" inner join "asset" on "asset"."id" = "album_asset"."assetId" where {window} and "album_asset"."albumId" = {album}::uuid order by "album_asset"."updateId" asc"#,
                asset_v2(&favorite, false)
            )
        },
        &|sql, q, create| {
            let favorite = viewer_favorite(sql, user);
            let window = window(sql, r#""asset"."updateId""#, q);
            let (create, user) = (sql.param(create), sql.param(user));
            format!(
                r#"select "asset"."updateId"::text, {} from "asset" as "asset" inner join "album_asset" on "album_asset"."assetId" = "asset"."id" inner join "album_user" on "album_user"."albumId" = "album_asset"."albumId" where {window} and "album_asset"."updateId" <= {create}::uuid and "album_user"."userId" = {user}::uuid order by "asset"."updateId" asc"#,
                asset_v2(&favorite, false)
            )
        },
        &|sql, q| {
            let window = window(sql, r#""album_asset"."updateId""#, q);
            let favorite = viewer_favorite(sql, user);
            let user = sql.param(user);
            format!(
                r#"select "album_asset"."updateId"::text, {} from "album_asset" as "album_asset" inner join "asset" on "asset"."id" = "album_asset"."assetId" inner join "album_user" on "album_user"."albumId" = "album_asset"."albumId" where {window} and "album_user"."userId" = {user}::uuid order by "album_asset"."updateId" asc"#,
                asset_v2(&favorite, false)
            )
        },
    )
    .await
}

async fn album_asset_exifs(ctx: &Ctx<'_>) -> Flow {
    let (now, user) = (ctx.now.clone(), ctx.user);
    let albums = album_entities(ctx, "AlbumAssetExifBackfillV1").await?;
    album_asset_like(
        ctx,
        ("AlbumAssetExifBackfillV1", "AlbumAssetExifUpdateV1", "AlbumAssetExifCreateV1"),
        albums,
        create_gate(ctx, "AlbumAssetExifCreateV1"),
        &|sql, before, after, album| {
            let window = backfill_window(sql, r#""album_asset"."updateId""#, &now, before, after);
            let album = sql.param(album);
            format!(
                r#"select "album_asset"."updateId"::text, {} from "album_asset" as "album_asset" inner join "asset_exif" on "asset_exif"."assetId" = "album_asset"."assetId" where {window} and "album_asset"."albumId" = {album}::uuid order by "album_asset"."updateId" asc"#,
                exif()
            )
        },
        &|sql, q, create| {
            let window = window(sql, r#""asset_exif"."updateId""#, q);
            let (create, user) = (sql.param(create), sql.param(user));
            format!(
                r#"select "asset_exif"."updateId"::text, {} from "asset_exif" as "asset_exif" inner join "album_asset" on "album_asset"."assetId" = "asset_exif"."assetId" inner join "album_user" on "album_user"."albumId" = "album_asset"."albumId" where {window} and "album_asset"."updateId" <= {create}::uuid and "album_user"."userId" = {user}::uuid order by "asset_exif"."updateId" asc"#,
                exif()
            )
        },
        &|sql, q| {
            let window = window(sql, r#""album_asset"."updateId""#, q);
            let user = sql.param(user);
            format!(
                r#"select "album_asset"."updateId"::text, {} from "album_asset" as "album_asset" inner join "asset_exif" on "asset_exif"."assetId" = "album_asset"."assetId" inner join "album" on "album"."id" = "album_asset"."albumId" left join "album_user" on "album_user"."albumId" = "album_asset"."albumId" where {window} and "album_user"."userId" = {user}::uuid order by "album_asset"."updateId" asc"#,
                exif()
            )
        },
    )
    .await
}

async fn album_deletes(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(ctx, "AlbumDeleteV1", "album_audit", &[("albumId", r#""albumId""#)], &|sql| {
        format!(r#""userId" = {}::uuid"#, sql.param(user))
    })
    .await
}

/// `album.getUpserts`, one row per album the user belongs to.
fn album_upserts_sql(sql: &mut Sql, q: &Query, data: &str) -> String {
    let window = window(sql, r#""album"."updateId""#, q);
    let user = sql.param(q.user);
    format!(
        r#"select distinct on ("album"."id", "album"."updateId") "album"."updateId"::text, {data} from "album" as "album" left join "album_user" as "album_users" on "album"."id" = "album_users"."albumId" where {window} and "album_users"."userId" = {user}::uuid order by "album"."updateId" asc"#
    )
}

async fn albums_v1(ctx: &Ctx<'_>) -> Flow {
    album_deletes(ctx).await?;
    let mut fields = album_v2();
    // `syncAlbumV2ToV1`: the owner from the album's users, appended.
    fields.push((
        "ownerId",
        plain(r#"(select "album_user"."userId" from "album_user" where "album_user"."albumId" = "album"."id" and "album_user"."role" = 'owner' limit 1)"#),
    ));
    let q = ctx.query("AlbumV1");
    let mut sql = Sql::default();
    let text = album_upserts_sql(&mut sql, &q, &object(&fields));
    sql.push(&text);
    let rows = rows(ctx.state, sql, false).await?;
    ctx.send_rows("AlbumV1", rows).await
}

async fn albums_v2(ctx: &Ctx<'_>) -> Flow {
    album_deletes(ctx).await?;
    let q = ctx.query("AlbumV2");
    let mut sql = Sql::default();
    let text = album_upserts_sql(&mut sql, &q, &object(&album_v2()));
    sql.push(&text);
    let rows = rows(ctx.state, sql, false).await?;
    ctx.send_rows("AlbumV2", rows).await
}

async fn album_users(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(
        ctx,
        "AlbumUserDeleteV1",
        "album_user_audit",
        &[("userId", r#""userId""#), ("albumId", r#""albumId""#)],
        &|sql| format!(r#""albumId" in {}"#, user_albums(sql, user)),
    )
    .await?;
    let data = object(&[
        ("albumId", plain(r#""album_user"."albumId""#)),
        ("userId", plain(r#""album_user"."userId""#)),
        ("role", plain(r#""album_user"."role""#)),
    ]);
    let albums = album_entities(ctx, "AlbumUserBackfillV1").await?;
    let now = ctx.now.clone();
    let backfill_data = data.clone();
    backfills(ctx, "AlbumUserBackfillV1", "AlbumUserV1", albums, &|sql, before, after, album| {
        let window = backfill_window(sql, r#""album_user"."updateId""#, &now, before, after);
        let album = sql.param(album);
        format!(
            r#"select "album_user"."updateId"::text, {backfill_data} from "album_user" as "album_user" where {window} and "albumId" = {album}::uuid order by "album_user"."updateId" asc"#
        )
    })
    .await?;
    upserts(ctx, "AlbumUserV1", r#""album_user" as "album_user""#, r#""album_user"."updateId""#, &data, &|sql| {
        let user = sql.param(user);
        format!(r#""album_user"."albumId" in (select "albumUsers"."albumId" as "id" from "album_user" as "albumUsers" where "albumUsers"."userId" = {user}::uuid)"#)
    })
    .await
}

async fn album_to_assets(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(
        ctx,
        "AlbumToAssetDeleteV1",
        "album_asset_audit",
        &[("assetId", r#""assetId""#), ("albumId", r#""albumId""#)],
        &|sql| format!(r#""albumId" in {}"#, user_albums(sql, user)),
    )
    .await?;
    let data =
        object(&[("assetId", plain(r#""album_asset"."assetId""#)), ("albumId", plain(r#""album_asset"."albumId""#))]);
    let albums = album_entities(ctx, "AlbumToAssetBackfillV1").await?;
    let now = ctx.now.clone();
    let backfill_data = data.clone();
    backfills(ctx, "AlbumToAssetBackfillV1", "AlbumToAssetV1", albums, &|sql, before, after, album| {
        let window = backfill_window(sql, r#""album_asset"."updateId""#, &now, before, after);
        let album = sql.param(album);
        format!(
            r#"select "album_asset"."updateId"::text, {backfill_data} from "album_asset" as "album_asset" where {window} and "album_asset"."albumId" = {album}::uuid order by "album_asset"."updateId" asc"#
        )
    })
    .await?;
    let q = ctx.query("AlbumToAssetV1");
    let mut sql = Sql::default();
    let window = window(&mut sql, r#""album_asset"."updateId""#, &q);
    let user = sql.param(user);
    sql.push(&format!(
        r#"select "album_asset"."updateId"::text, {data} from "album_asset" as "album_asset" inner join "album_user" on "album_user"."albumId" = "album_asset"."albumId" where {window} and "album_user"."userId" = {user}::uuid order by "album_asset"."updateId" asc"#
    ));
    let rows = rows(ctx.state, sql, false).await?;
    ctx.send_rows("AlbumToAssetV1", rows).await
}

async fn asset_exifs(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    upserts(ctx, "AssetExifV1", r#""asset_exif" as "asset_exif""#, r#""asset_exif"."updateId""#, &exif(), &|sql| {
        format!(r#""assetId" in (select "id" from "asset" where "ownerId" = {}::uuid)"#, sql.param(user))
    })
    .await
}

async fn partner_asset_exifs(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    let partners = partner_entities(ctx, "PartnerAssetExifBackfillV1").await?;
    let now = ctx.now.clone();
    backfills(ctx, "PartnerAssetExifBackfillV1", "PartnerAssetExifV1", partners, &|sql, before, after, partner| {
        let window = backfill_window(sql, r#""asset_exif"."updateId""#, &now, before, after);
        let partner = sql.param(partner);
        format!(
            r#"select "asset_exif"."updateId"::text, {} from "asset_exif" as "asset_exif" inner join "asset" on "asset"."id" = "asset_exif"."assetId" where {window} and "asset"."ownerId" = {partner}::uuid order by "asset_exif"."updateId" asc"#,
            exif()
        )
    })
    .await?;
    upserts(
        ctx,
        "PartnerAssetExifV1",
        r#""asset_exif" as "asset_exif""#,
        r#""asset_exif"."updateId""#,
        &exif(),
        &|sql| format!(r#""assetId" in (select "id" from "asset" where "ownerId" in {})"#, partner_owners(sql, user)),
    )
    .await
}

async fn asset_ocr(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    // gallery sends the whole audit row as the data, its id included.
    let q = ctx.query("AssetOcrDeleteV1");
    let mut sql = Sql::default();
    let window = window(&mut sql, r#""asset_ocr_audit"."id""#, &q);
    let owner = sql.param(user);
    let data = object(&[
        ("id", plain(r#""asset_ocr_audit"."id""#)),
        ("assetId", plain(r#""asset_ocr_audit"."assetId""#)),
        ("deletedAt", ts(r#""asset_ocr_audit"."deletedAt""#)),
    ]);
    sql.push(&format!(
        r#"select "asset_ocr_audit"."id"::text, {data} from "asset_ocr_audit" left join "asset" on "asset"."id" = "asset_ocr_audit"."assetId" where {window} and "asset"."ownerId" = {owner}::uuid order by "asset_ocr_audit"."id" asc"#
    ));
    let rows = rows(ctx.state, sql, false).await?;
    ctx.send_rows("AssetOcrDeleteV1", rows).await?;
    let t = |c: &str| format!(r#""asset_ocr"."{c}""#);
    let data = object(&[
        ("id", t("id")),
        ("assetId", t("assetId")),
        ("x1", t("x1")),
        ("y1", t("y1")),
        ("x2", t("x2")),
        ("y2", t("y2")),
        ("x3", t("x3")),
        ("y3", t("y3")),
        ("x4", t("x4")),
        ("y4", t("y4")),
        ("text", t("text")),
        ("boxScore", t("boxScore")),
        ("textScore", t("textScore")),
        ("isVisible", t("isVisible")),
    ]);
    upserts(
        ctx,
        "AssetOcrV1",
        r#""asset_ocr" as "asset_ocr" inner join "asset" on "asset"."id" = "asset_ocr"."assetId""#,
        r#""asset_ocr"."updateId""#,
        &data,
        &|sql| format!(r#""asset"."ownerId" = {}::uuid"#, sql.param(user)),
    )
    .await
}

async fn people(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(ctx, "PersonDeleteV1", "person_audit", &[("personId", r#""personGroupId""#)], &|sql| {
        format!(r#""ownerId" = {}::uuid"#, sql.param(user))
    })
    .await?;
    let t = |c: &str| format!(r#""person"."{c}""#);
    let data = object(&[
        ("id", t("personGroupId")),
        ("createdAt", ts(&t("createdAt"))),
        ("updatedAt", ts(&t("updatedAt"))),
        ("ownerId", t("ownerId")),
        ("name", t("name")),
        ("birthDate", date(&t("birthDate"))),
        ("isHidden", t("isHidden")),
        ("isFavorite", t("isFavorite")),
        ("color", t("color")),
        ("faceAssetId", t("faceAssetId")),
    ]);
    // stock clients do not know pets, a pet is a person whose group has a `person_pet` row.
    let fork_aware = ctx.fork_aware;
    upserts(ctx, "PersonV1", r#""person" as "person""#, r#""person"."updateId""#, &data, &|sql| {
        let owner = format!(r#""ownerId" = {}::uuid"#, sql.param(user));
        if fork_aware { owner } else { format!("{owner} and not {}", PERSON_IS_PET) }
    })
    .await
}

/// `personIsPet`.
const PERSON_IS_PET: &str =
    r#"exists (select from "person_pet" where "person_pet"."personGroupId" = "person"."personGroupId")"#;

/// `petFacePredicate`: a face with a pet embedding or on a pet person.
const PET_FACE: &str = r#"(exists (select 1 as "one" from "pet_search" where "pet_search"."faceId" = "asset_face"."id") or exists (select 1 as "one" from "person" inner join "person_pet" on "person_pet"."personGroupId" = "person"."personGroupId" where "person"."personGroupId" = "asset_face"."personGroupId"))"#;

/// `AssetFacesV2` streams the faces of the user's own assets, `AssetFacesV3` those of every asset
/// owned in the user's cluster group.
async fn asset_faces(ctx: &Ctx<'_>, kind: &str) -> Flow {
    let user = ctx.user;
    let v3 = kind == "AssetFaceV3";
    let owner = move |sql: &mut Sql| {
        let user = sql.param(user);
        if v3 {
            format!(
                r#""owner"."clusterGroupId" = (select "user"."clusterGroupId" from "user" where "user"."id" = {user}::uuid)"#
            )
        } else {
            format!(r#""asset"."ownerId" = {user}::uuid"#)
        }
    };
    let join = |table: &str| {
        if v3 {
            format!(
                r#"inner join "asset" on "asset"."id" = "{table}"."assetId" inner join "user" as "owner" on "owner"."id" = "asset"."ownerId""#
            )
        } else {
            format!(r#"left join "asset" on "asset"."id" = "{table}"."assetId""#)
        }
    };
    // the audit join lives in the filter, the table name keeps the id unambiguous.
    let q = ctx.query("AssetFaceDeleteV1");
    let mut sql = Sql::default();
    let window = window(&mut sql, r#""asset_face_audit"."id""#, &q);
    let owner_filter = owner(&mut sql);
    sql.push(&format!(
        r#"select "asset_face_audit"."id"::text, json_build_object('assetFaceId', "assetFaceId")::text from "asset_face_audit" {} where {window} and {owner_filter} order by "asset_face_audit"."id" asc"#,
        join("asset_face_audit"),
    ));
    let rows = rows(ctx.state, sql, false).await?;
    ctx.send_rows("AssetFaceDeleteV1", rows).await?;

    let t = |c: &str| format!(r#""asset_face"."{c}""#);
    let data = object(&[
        ("id", t("id")),
        ("assetId", t("assetId")),
        ("personId", t("personGroupId")),
        ("imageWidth", t("imageWidth")),
        ("imageHeight", t("imageHeight")),
        ("boundingBoxX1", t("boundingBoxX1")),
        ("boundingBoxY1", t("boundingBoxY1")),
        ("boundingBoxX2", t("boundingBoxX2")),
        ("boundingBoxY2", t("boundingBoxY2")),
        ("sourceType", t("sourceType")),
        ("isVisible", t("isVisible")),
        ("deletedAt", ts(&t("deletedAt"))),
    ]);
    let from = format!(r#""asset_face" as "asset_face" {}"#, join("asset_face"));
    let fork_aware = ctx.fork_aware;
    upserts(ctx, kind, &from, r#""asset_face"."updateId""#, &data, &|sql| {
        let owner = owner(sql);
        if fork_aware { owner } else { format!("{owner} and not {PET_FACE}") }
    })
    .await
}

async fn user_metadata(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(
        ctx,
        "UserMetadataDeleteV1",
        "user_metadata_audit",
        &[("userId", r#""userId""#), ("key", r#""key""#)],
        &|sql| format!(r#""userId" = {}::uuid"#, sql.param(user)),
    )
    .await?;
    let data = object(&[
        ("userId", plain(r#""user_metadata"."userId""#)),
        ("key", plain(r#""user_metadata"."key""#)),
        ("value", plain(r#""user_metadata"."value""#)),
    ]);
    upserts(
        ctx,
        "UserMetadataV1",
        r#""user_metadata" as "user_metadata""#,
        r#""user_metadata"."updateId""#,
        &data,
        &|sql| format!(r#""userId" = {}::uuid"#, sql.param(user)),
    )
    .await
}

async fn asset_metadata(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    let q = ctx.query("AssetMetadataDeleteV1");
    let mut sql = Sql::default();
    let window = window(&mut sql, r#""asset_metadata_audit"."id""#, &q);
    let owner = sql.param(user);
    sql.push(&format!(
        r#"select "asset_metadata_audit"."id"::text, json_build_object('assetId', "assetId", 'key', "key")::text from "asset_metadata_audit" left join "asset" on "asset"."id" = "asset_metadata_audit"."assetId" where {window} and "asset"."ownerId" = {owner}::uuid order by "asset_metadata_audit"."id" asc"#
    ));
    let rows = rows(ctx.state, sql, false).await?;
    ctx.send_rows("AssetMetadataDeleteV1", rows).await?;

    let data = object(&[
        ("assetId", plain(r#""asset_metadata"."assetId""#)),
        ("key", plain(r#""asset_metadata"."key""#)),
        ("value", plain(r#""asset_metadata"."value""#)),
    ]);
    upserts(
        ctx,
        "AssetMetadataV1",
        r#""asset_metadata" as "asset_metadata" inner join "asset" on "asset"."id" = "asset_metadata"."assetId""#,
        r#""asset_metadata"."updateId""#,
        &data,
        &|sql| format!(r#""asset"."ownerId" = {}::uuid"#, sql.param(user)),
    )
    .await
}

async fn asset_edits(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    let q = ctx.query("AssetEditDeleteV1");
    let mut sql = Sql::default();
    let window = window(&mut sql, r#""asset_edit_audit"."id""#, &q);
    let owner = sql.param(user);
    sql.push(&format!(
        r#"select "asset_edit_audit"."id"::text, json_build_object('editId', "editId")::text from "asset_edit_audit" inner join "asset" on "asset"."id" = "asset_edit_audit"."assetId" where {window} and "asset"."ownerId" = {owner}::uuid order by "asset_edit_audit"."id" asc"#
    ));
    let rows = rows(ctx.state, sql, false).await?;
    ctx.send_rows("AssetEditDeleteV1", rows).await?;

    let t = |c: &str| format!(r#""asset_edit"."{c}""#);
    let data = object(&[
        ("id", t("id")),
        ("assetId", t("assetId")),
        ("sequence", t("sequence")),
        ("action", t("action")),
        ("parameters", t("parameters")),
    ]);
    upserts(
        ctx,
        "AssetEditV1",
        r#""asset_edit" as "asset_edit" inner join "asset" on "asset"."id" = "asset_edit"."assetId""#,
        r#""asset_edit"."updateId""#,
        &data,
        &|sql| format!(r#""asset"."ownerId" = {}::uuid"#, sql.param(user)),
    )
    .await
}

/// `syncAssetFavoritesV1`: the viewer's own favorites, which never touch the asset's `updateId`.
async fn asset_favorites(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(ctx, "AssetFavoriteDeleteV1", "asset_favorite_audit", &[("assetId", r#""assetId""#)], &|sql| {
        format!(r#""userId" = {}::uuid"#, sql.param(user))
    })
    .await?;
    let data = object(&[("assetId", plain(r#""asset_favorite"."assetId""#))]);
    upserts(
        ctx,
        "AssetFavoriteV1",
        r#""asset_favorite" as "asset_favorite""#,
        r#""asset_favorite"."updateId""#,
        &data,
        &|sql| format!(r#""asset_favorite"."userId" = {}::uuid"#, sql.param(user)),
    )
    .await
}

async fn memories(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(ctx, "MemoryDeleteV1", "memory_audit", &[("memoryId", r#""memoryId""#)], &|sql| {
        format!(r#""userId" = {}::uuid"#, sql.param(user))
    })
    .await?;
    let t = |c: &str| format!(r#""memory"."{c}""#);
    let data = object(&[
        ("id", t("id")),
        ("createdAt", ts(&t("createdAt"))),
        ("updatedAt", ts(&t("updatedAt"))),
        ("deletedAt", ts(&t("deletedAt"))),
        ("ownerId", t("ownerId")),
        ("type", t("type")),
        ("data", t("data")),
        ("isSaved", t("isSaved")),
        ("memoryAt", ts(&t("memoryAt"))),
        ("seenAt", ts(&t("seenAt"))),
        ("showAt", ts(&t("showAt"))),
        ("hideAt", ts(&t("hideAt"))),
    ]);
    // clients that do not know the fork's memory types only get the upstream one.
    let fork_aware = ctx.fork_aware;
    upserts(ctx, "MemoryV1", r#""memory" as "memory""#, r#""memory"."updateId""#, &data, &|sql| {
        let owner = format!(r#""ownerId" = {}::uuid"#, sql.param(user));
        if fork_aware { owner } else { format!(r#"{owner} and "memory"."type" = 'on_this_day'"#) }
    })
    .await
}

async fn memory_assets(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(
        ctx,
        "MemoryToAssetDeleteV1",
        "memory_asset_audit",
        &[("memoryId", r#""memoryId""#), ("assetId", r#""assetId""#)],
        &|sql| format!(r#""memoryId" in (select "id" from "memory" where "ownerId" = {}::uuid)"#, sql.param(user)),
    )
    .await?;
    let data = object(&[
        ("memoryId", plain(r#""memory_asset"."memoriesId""#)),
        ("assetId", plain(r#""memory_asset"."assetId""#)),
    ]);
    upserts(
        ctx,
        "MemoryToAssetV1",
        r#""memory_asset" as "memory_asset""#,
        r#""memory_asset"."updateId""#,
        &data,
        &|sql| format!(r#""memoriesId" in (select "id" from "memory" where "ownerId" = {}::uuid)"#, sql.param(user)),
    )
    .await
}

// shared spaces and libraries.

/// `accessibleSpaces`: spaces the user created or is a member of.
fn accessible_spaces(sql: &mut Sql, user: Uuid) -> String {
    let (a, b) = (sql.param(user), sql.param(user));
    format!(
        r#"(select "shared_space"."id" from "shared_space" where "shared_space"."createdById" = {a}::uuid union select "shared_space_member"."spaceId" as "id" from "shared_space_member" where "shared_space_member"."userId" = {b}::uuid)"#
    )
}

/// `accessibleLibraries`: owned libraries that are not deleted, and those linked to the user's spaces.
fn accessible_libraries(sql: &mut Sql, user: Uuid) -> String {
    let owner = sql.param(user);
    let spaces = accessible_spaces(sql, user);
    format!(
        r#"(select "library"."id" from "library" where "library"."ownerId" = {owner}::uuid and "library"."deletedAt" is null union select "shared_space_library"."libraryId" as "id" from "shared_space_library" where "shared_space_library"."spaceId" in {spaces})"#
    )
}

/// `accessibleSpaceAlbums`: albums linked to the user's spaces that are not deleted.
fn accessible_space_albums(sql: &mut Sql, user: Uuid) -> String {
    let spaces = accessible_spaces(sql, user);
    format!(
        r#"(select "shared_space_album"."albumId" as "id" from "shared_space_album" inner join "album" on "album"."id" = "shared_space_album"."albumId" where "album"."deletedAt" is null and "shared_space_album"."spaceId" in {spaces})"#
    )
}

/// `spaceVisibilityGate`: hidden and locked assets never reach a space.
const SPACE_VISIBLE: &str = r#""asset"."visibility" in ('archive', 'timeline')"#;

/// `contributionVisibleToMember`: a contribution only reaches members of the space it came through.
fn contribution_visible(sql: &mut Sql, user: Uuid) -> String {
    let user = sql.param(user);
    format!(
        r#"exists (select 1 as "one" from "shared_space_album" inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_album"."spaceId" and "shared_space_member"."userId" = {user}::uuid where "shared_space_album"."albumId" = "album_space_asset"."albumId" and "shared_space_album"."spaceId" = "album_space_asset"."spaceId")"#
    )
}

/// the album asset tables a space album streams from: the owner's own rows, then contributions.
const SPACE_ALBUM_LINKS: [&str; 2] = ["album_asset", "album_space_asset"];

/// the contribution gate of a union arm, nothing for the owner's own rows.
fn contributed(sql: &mut Sql, link: &str, user: Uuid) -> String {
    if link == "album_space_asset" { format!(" and {}", contribution_visible(sql, user)) } else { String::new() }
}

/// a filter on the entity a backfill replays, given its id.
type EntitySql<'a> = dyn Fn(&mut Sql, &str) -> String + Sync + 'a;

async fn space_entities(ctx: &Ctx<'_>, backfill_kind: &str) -> ApiResult<Vec<(String, String)>> {
    let after = ctx.checkpoints.get(backfill_kind).map(|c| c.update_id.as_str());
    created_after(
        ctx,
        r#""shared_space_member""#,
        r#""shared_space_member"."spaceId""#,
        r#""shared_space_member"."userId""#,
        after,
    )
    .await
}

async fn library_entities(ctx: &Ctx<'_>, backfill_kind: &str) -> ApiResult<Vec<(String, String)>> {
    let after = ctx.checkpoints.get(backfill_kind).map(|c| c.update_id.as_str());
    let user = ctx.user;
    created_after_where(
        ctx,
        r#""library_user""#,
        r#""library_user"."libraryId""#,
        r#""library_user"."userId""#,
        after,
        &|sql| format!(r#""library_user"."libraryId" in {}"#, accessible_libraries(sql, user)),
    )
    .await
}

async fn space_album_entities(ctx: &Ctx<'_>, backfill_kind: &str) -> ApiResult<Vec<(String, String)>> {
    let after = ctx.checkpoints.get(backfill_kind).map(|c| c.update_id.as_str());
    let user = ctx.user;
    created_after_where(ctx, r#""shared_space_album_user""#, r#""albumId""#, r#""userId""#, after, &|sql| {
        format!(r#""albumId" in {}"#, accessible_space_albums(sql, user))
    })
    .await
}

/// a stream of rows kept per space: a backfill for each space the user joined, then the upserts.
async fn space_rows(
    ctx: &Ctx<'_>,
    kinds: (&str, &str),
    from: &str,
    column: &str,
    data: &str,
    backfill_filter: &EntitySql<'_>,
    filter: &FilterSql<'_>,
) -> Flow {
    let (backfill_kind, upsert_kind) = kinds;
    let spaces = space_entities(ctx, backfill_kind).await?;
    let now = ctx.now.clone();
    backfills(ctx, backfill_kind, upsert_kind, spaces, &|sql, before, after, space| {
        let window = backfill_window(sql, column, &now, before, after);
        let filter = backfill_filter(sql, space);
        format!(r#"select {column}::text, {data} from {from} where {window} and {filter} order by {column} asc"#)
    })
    .await?;
    upserts(ctx, upsert_kind, from, column, data, filter).await
}

fn in_spaces(column: &'static str, user: Uuid) -> impl Fn(&mut Sql) -> String + Sync {
    move |sql| format!(r#"{column} in {}"#, accessible_spaces(sql, user))
}

async fn shared_spaces(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(ctx, "SharedSpaceDeleteV1", "shared_space_audit", &[("spaceId", r#""spaceId""#)], &|sql| {
        format!(r#""userId" = {}::uuid"#, sql.param(user))
    })
    .await?;
    let t = |c: &str| format!(r#""shared_space"."{c}""#);
    let data = object(&[
        ("id", t("id")),
        ("name", t("name")),
        ("description", t("description")),
        ("color", t("color")),
        ("createdById", t("createdById")),
        ("thumbnailAssetId", t("thumbnailAssetId")),
        ("thumbnailCropY", t("thumbnailCropY")),
        ("faceRecognitionEnabled", t("faceRecognitionEnabled")),
        ("petsEnabled", t("petsEnabled")),
        ("lastActivityAt", ts(&t("lastActivityAt"))),
        ("createdAt", ts(&t("createdAt"))),
        ("updatedAt", ts(&t("updatedAt"))),
    ]);
    upserts(
        ctx,
        "SharedSpaceV1",
        r#""shared_space" as "shared_space""#,
        r#""shared_space"."updateId""#,
        &data,
        &in_spaces(r#""shared_space"."id""#, user),
    )
    .await
}

async fn shared_space_members(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(
        ctx,
        "SharedSpaceMemberDeleteV1",
        "shared_space_member_audit",
        &[("spaceId", r#""spaceId""#), ("userId", r#""userId""#)],
        &in_spaces(r#""spaceId""#, user),
    )
    .await?;
    let t = |c: &str| format!(r#""shared_space_member"."{c}""#);
    let data = object(&[
        ("spaceId", t("spaceId")),
        ("userId", t("userId")),
        ("role", t("role")),
        ("joinedAt", ts(&t("joinedAt"))),
        ("showInTimeline", t("showInTimeline")),
    ]);
    space_rows(
        ctx,
        ("SharedSpaceMemberBackfillV1", "SharedSpaceMemberV1"),
        r#""shared_space_member" as "shared_space_member""#,
        r#""shared_space_member"."updateId""#,
        &data,
        &|sql, space| format!(r#""shared_space_member"."spaceId" = {}::uuid"#, sql.param(space)),
        &in_spaces(r#""shared_space_member"."spaceId""#, user),
    )
    .await
}

async fn shared_space_assets(ctx: &Ctx<'_>) -> Flow {
    let (now, user) = (ctx.now.clone(), ctx.user);
    let spaces = space_entities(ctx, "SharedSpaceAssetBackfillV1").await?;
    album_asset_like(
        ctx,
        ("SharedSpaceAssetBackfillV1", "SharedSpaceAssetUpdateV1", "SharedSpaceAssetCreateV1"),
        spaces,
        create_gate(ctx, "SharedSpaceAssetCreateV1"),
        &|sql, before, after, space| {
            let favorite = viewer_favorite(sql, user);
            let window = backfill_window(sql, r#""shared_space_asset"."updateId""#, &now, before, after);
            let space = sql.param(space);
            format!(
                r#"select "shared_space_asset"."updateId"::text, {} from "shared_space_asset" as "shared_space_asset" inner join "asset" on "asset"."id" = "shared_space_asset"."assetId" where {window} and "shared_space_asset"."spaceId" = {space}::uuid and {SPACE_VISIBLE} and "asset"."deletedAt" is null order by "shared_space_asset"."updateId" asc"#,
                asset_v1(&favorite)
            )
        },
        &|sql, q, gate| {
            let favorite = viewer_favorite(sql, user);
            let window = window(sql, r#""asset"."updateId""#, q);
            let gate = sql.param(gate);
            let spaces = accessible_spaces(sql, user);
            format!(
                r#"select "asset"."updateId"::text, {} from "asset" as "asset" inner join "shared_space_asset" on "shared_space_asset"."assetId" = "asset"."id" where {window} and "shared_space_asset"."updateId" <= {gate}::uuid and "shared_space_asset"."spaceId" in {spaces} and {SPACE_VISIBLE} order by "asset"."updateId" asc"#,
                asset_v1(&favorite)
            )
        },
        &|sql, q| {
            let favorite = viewer_favorite(sql, user);
            let window = window(sql, r#""shared_space_asset"."updateId""#, q);
            let spaces = accessible_spaces(sql, user);
            format!(
                r#"select "shared_space_asset"."updateId"::text, {} from "shared_space_asset" as "shared_space_asset" inner join "asset" on "asset"."id" = "shared_space_asset"."assetId" where {window} and "shared_space_asset"."spaceId" in {spaces} and {SPACE_VISIBLE} and "asset"."deletedAt" is null order by "shared_space_asset"."updateId" asc"#,
                asset_v1(&favorite)
            )
        },
    )
    .await
}

async fn shared_space_to_assets(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(
        ctx,
        "SharedSpaceToAssetDeleteV1",
        "shared_space_asset_audit",
        &[("assetId", r#""assetId""#), ("spaceId", r#""spaceId""#)],
        &in_spaces(r#""spaceId""#, user),
    )
    .await?;
    let data = object(&[
        ("assetId", plain(r#""shared_space_asset"."assetId""#)),
        ("spaceId", plain(r#""shared_space_asset"."spaceId""#)),
    ]);
    space_rows(
        ctx,
        ("SharedSpaceToAssetBackfillV1", "SharedSpaceToAssetV1"),
        r#""shared_space_asset" as "shared_space_asset" inner join "asset" on "asset"."id" = "shared_space_asset"."assetId""#,
        r#""shared_space_asset"."updateId""#,
        &data,
        &|sql, space| {
            format!(
                r#""shared_space_asset"."spaceId" = {}::uuid and {SPACE_VISIBLE} and "asset"."deletedAt" is null"#,
                sql.param(space)
            )
        },
        &|sql| format!(r#""shared_space_asset"."spaceId" in {} and {SPACE_VISIBLE}"#, accessible_spaces(sql, user)),
    )
    .await
}

async fn shared_space_asset_exifs(ctx: &Ctx<'_>) -> Flow {
    let (now, user) = (ctx.now.clone(), ctx.user);
    let spaces = space_entities(ctx, "SharedSpaceAssetExifBackfillV1").await?;
    album_asset_like(
        ctx,
        ("SharedSpaceAssetExifBackfillV1", "SharedSpaceAssetExifUpdateV1", "SharedSpaceAssetExifCreateV1"),
        spaces,
        create_gate(ctx, "SharedSpaceAssetExifCreateV1"),
        &|sql, before, after, space| {
            let window = backfill_window(sql, r#""shared_space_asset"."updateId""#, &now, before, after);
            let space = sql.param(space);
            format!(
                r#"select "shared_space_asset"."updateId"::text, {} from "shared_space_asset" as "shared_space_asset" inner join "asset_exif" on "asset_exif"."assetId" = "shared_space_asset"."assetId" inner join "asset" on "asset"."id" = "shared_space_asset"."assetId" where {window} and "shared_space_asset"."spaceId" = {space}::uuid and {SPACE_VISIBLE} and "asset"."deletedAt" is null order by "shared_space_asset"."updateId" asc"#,
                exif()
            )
        },
        &|sql, q, gate| {
            let window = window(sql, r#""asset_exif"."updateId""#, q);
            let gate = sql.param(gate);
            let spaces = accessible_spaces(sql, user);
            format!(
                r#"select "asset_exif"."updateId"::text, {} from "asset_exif" as "asset_exif" inner join "shared_space_asset" on "shared_space_asset"."assetId" = "asset_exif"."assetId" inner join "asset" on "asset"."id" = "asset_exif"."assetId" where {window} and "shared_space_asset"."updateId" <= {gate}::uuid and "shared_space_asset"."spaceId" in {spaces} and {SPACE_VISIBLE} order by "asset_exif"."updateId" asc"#,
                exif()
            )
        },
        &|sql, q| {
            let window = window(sql, r#""shared_space_asset"."updateId""#, q);
            let spaces = accessible_spaces(sql, user);
            format!(
                r#"select "shared_space_asset"."updateId"::text, {} from "shared_space_asset" as "shared_space_asset" inner join "asset_exif" on "asset_exif"."assetId" = "shared_space_asset"."assetId" inner join "asset" on "asset"."id" = "shared_space_asset"."assetId" where {window} and "shared_space_asset"."spaceId" in {spaces} and {SPACE_VISIBLE} and "asset"."deletedAt" is null order by "shared_space_asset"."updateId" asc"#,
                exif()
            )
        },
    )
    .await
}

async fn libraries(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(ctx, "LibraryDeleteV1", "library_audit", &[("libraryId", r#""libraryId""#)], &|sql| {
        format!(r#""userId" = {}::uuid"#, sql.param(user))
    })
    .await?;
    let t = |c: &str| format!(r#""library"."{c}""#);
    let data = object(&[
        ("id", t("id")),
        ("name", t("name")),
        ("ownerId", t("ownerId")),
        ("createdAt", ts(&t("createdAt"))),
        ("updatedAt", ts(&t("updatedAt"))),
    ]);
    upserts(ctx, "LibraryV1", r#""library" as "library""#, r#""library"."updateId""#, &data, &|sql| {
        format!(r#""library"."id" in {}"#, accessible_libraries(sql, user))
    })
    .await
}

/// the library asset gate: the owner sees all of theirs, others what a space may show.
fn library_owner_or(sql: &mut Sql, user: Uuid, others: &str) -> String {
    format!(r#"("asset"."ownerId" = {}::uuid or {others})"#, sql.param(user))
}

async fn library_assets(ctx: &Ctx<'_>) -> Flow {
    let (now, user) = (ctx.now.clone(), ctx.user);
    let q = ctx.query("LibraryAssetDeleteV1");
    let mut sql = Sql::default();
    let direct = window(&mut sql, r#""library_asset_audit"."id""#, &q);
    let libraries = accessible_libraries(&mut sql, user);
    let purged = window(&mut sql, r#""shared_space_library_asset_audit"."id""#, &q);
    let purged_libraries = accessible_libraries(&mut sql, user);
    let (owner, partner) = (sql.param(user), sql.param(user));
    sql.push(&format!(
        r#"select "rows"."id"::text, json_build_object('assetId', "rows"."assetId")::text from (select "library_asset_audit"."id" as "id", "library_asset_audit"."assetId" as "assetId" from "library_asset_audit" where {direct} and "library_asset_audit"."libraryId" in {libraries} union select "shared_space_library_asset_audit"."id" as "id", "shared_space_library_asset_audit"."assetId" as "assetId" from "shared_space_library_asset_audit" inner join "asset" on "asset"."id" = "shared_space_library_asset_audit"."assetId" where {purged} and "shared_space_library_asset_audit"."libraryId" in {purged_libraries} and "asset"."ownerId" != {owner}::uuid and not exists (select 1 as "exists" from "partner" where "partner"."sharedById" = "asset"."ownerId" and "partner"."sharedWithId" = {partner}::uuid) order by "id" asc) as "rows""#
    ));
    let deleted = rows(ctx.state, sql, false).await?;
    ctx.send_rows("LibraryAssetDeleteV1", deleted).await?;

    let libraries = library_entities(ctx, "LibraryAssetBackfillV1").await?;
    backfills(ctx, "LibraryAssetBackfillV1", "LibraryAssetCreateV1", libraries, &|sql, before, after, library| {
        let favorite = viewer_favorite(sql, user);
        let window = backfill_window(sql, r#""asset"."updateId""#, &now, before, after);
        let library = sql.param(library);
        let gate = library_owner_or(sql, user, &format!(r#"({SPACE_VISIBLE} and "asset"."deletedAt" is null)"#));
        format!(
            r#"select "asset"."updateId"::text, {} from "asset" as "asset" where {window} and "asset"."libraryId" = {library}::uuid and {gate} order by "asset"."updateId" asc"#,
            asset_v1(&favorite)
        )
    })
    .await?;
    let q = ctx.query("LibraryAssetCreateV1");
    let mut sql = Sql::default();
    let favorite = viewer_favorite(&mut sql, user);
    let window = window(&mut sql, r#""asset"."updateId""#, &q);
    let libraries = accessible_libraries(&mut sql, user);
    let gate = library_owner_or(&mut sql, user, SPACE_VISIBLE);
    sql.push(&format!(
        r#"select "asset"."updateId"::text, {} from "asset" as "asset" where {window} and "asset"."libraryId" is not null and "asset"."libraryId" in {libraries} and {gate} order by "asset"."updateId" asc"#,
        asset_v1(&favorite)
    ));
    let rows = rows(ctx.state, sql, false).await?;
    ctx.send_rows("LibraryAssetCreateV1", rows).await
}

async fn library_asset_exifs(ctx: &Ctx<'_>) -> Flow {
    let (now, user) = (ctx.now.clone(), ctx.user);
    let libraries = library_entities(ctx, "LibraryAssetExifBackfillV1").await?;
    backfills(ctx, "LibraryAssetExifBackfillV1", "LibraryAssetExifCreateV1", libraries, &|sql, before, after, library| {
        let window = backfill_window(sql, r#""asset"."updateId""#, &now, before, after);
        let library = sql.param(library);
        let gate = library_owner_or(sql, user, &format!(r#"({SPACE_VISIBLE} and "asset"."deletedAt" is null)"#));
        format!(
            r#"select "asset"."updateId"::text, {} from "asset" as "asset" inner join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where {window} and "asset"."libraryId" = {library}::uuid and {gate} order by "asset"."updateId" asc"#,
            exif()
        )
    })
    .await?;
    upserts(
        ctx,
        "LibraryAssetExifCreateV1",
        r#""asset_exif" as "asset_exif" inner join "asset" on "asset"."id" = "asset_exif"."assetId""#,
        r#""asset_exif"."updateId""#,
        &exif(),
        &|sql| {
            let libraries = accessible_libraries(sql, user);
            let gate = library_owner_or(sql, user, SPACE_VISIBLE);
            format!(r#""asset"."libraryId" is not null and "asset"."libraryId" in {libraries} and {gate}"#)
        },
    )
    .await
}

async fn shared_space_libraries(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(
        ctx,
        "SharedSpaceLibraryDeleteV1",
        "shared_space_library_audit",
        &[("spaceId", r#""spaceId""#), ("libraryId", r#""libraryId""#)],
        &in_spaces(r#""spaceId""#, user),
    )
    .await?;
    let t = |c: &str| format!(r#""shared_space_library"."{c}""#);
    let data = object(&[
        ("spaceId", t("spaceId")),
        ("libraryId", t("libraryId")),
        ("addedById", t("addedById")),
        ("createdAt", ts(&t("createdAt"))),
        ("updatedAt", ts(&t("updatedAt"))),
    ]);
    space_rows(
        ctx,
        ("SharedSpaceLibraryBackfillV1", "SharedSpaceLibraryV1"),
        r#""shared_space_library" as "shared_space_library""#,
        r#""shared_space_library"."updateId""#,
        &data,
        &|sql, space| format!(r#""shared_space_library"."spaceId" = {}::uuid"#, sql.param(space)),
        &in_spaces(r#""shared_space_library"."spaceId""#, user),
    )
    .await
}

async fn shared_space_albums(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(ctx, "SharedSpaceAlbumDeleteV1", "shared_space_album_user_audit", &[("albumId", r#""albumId""#)], &|sql| {
        format!(r#""userId" = {}::uuid"#, sql.param(user))
    })
    .await?;
    let q = ctx.query("SharedSpaceAlbumV1");
    let mut sql = Sql::default();
    let window = window(&mut sql, r#""album"."updateId""#, &q);
    let albums = accessible_space_albums(&mut sql, user);
    sql.push(&format!(
        r#"select distinct on ("album"."id", "album"."updateId") "album"."updateId"::text, {} from "album" as "album" where {window} and "album"."id" in {albums} order by "album"."updateId" asc"#,
        object(&album_v2())
    ));
    let rows = rows(ctx.state, sql, false).await?;
    ctx.send_rows("SharedSpaceAlbumV1", rows).await
}

async fn shared_space_album_folders(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    // the audit row also carries the space, only the folder goes out.
    deletes(
        ctx,
        "SharedSpaceAlbumFolderDeleteV1",
        "shared_space_album_folder_audit",
        &[("folderId", r#""folderId""#)],
        &in_spaces(r#""spaceId""#, user),
    )
    .await?;
    let t = |c: &str| format!(r#""shared_space_album_folder"."{c}""#);
    let data = object(&[
        ("id", t("id")),
        ("spaceId", t("spaceId")),
        ("parentId", t("parentId")),
        ("name", t("name")),
        ("createdAt", ts(&t("createdAt"))),
        ("updatedAt", ts(&t("updatedAt"))),
    ]);
    space_rows(
        ctx,
        ("SharedSpaceAlbumFolderBackfillV1", "SharedSpaceAlbumFolderV1"),
        r#""shared_space_album_folder" as "shared_space_album_folder""#,
        r#""shared_space_album_folder"."updateId""#,
        &data,
        &|sql, space| format!(r#""shared_space_album_folder"."spaceId" = {}::uuid"#, sql.param(space)),
        &in_spaces(r#""shared_space_album_folder"."spaceId""#, user),
    )
    .await
}

async fn shared_space_album_links(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(
        ctx,
        "SharedSpaceAlbumLinkDeleteV1",
        "shared_space_album_audit",
        &[("spaceId", r#""spaceId""#), ("albumId", r#""albumId""#)],
        &in_spaces(r#""spaceId""#, user),
    )
    .await?;
    let t = |c: &str| format!(r#""shared_space_album"."{c}""#);
    let data = object(&[
        ("spaceId", t("spaceId")),
        ("albumId", t("albumId")),
        ("showInTimeline", t("showInTimeline")),
        ("folderId", t("folderId")),
        ("addedById", t("addedById")),
        ("createdAt", ts(&t("createdAt"))),
        ("updatedAt", ts(&t("updatedAt"))),
    ]);
    space_rows(
        ctx,
        ("SharedSpaceAlbumLinkBackfillV1", "SharedSpaceAlbumLinkV1"),
        r#""shared_space_album" as "shared_space_album" inner join "album" on "album"."id" = "shared_space_album"."albumId""#,
        r#""shared_space_album"."updateId""#,
        &data,
        &|sql, space| {
            format!(r#""shared_space_album"."spaceId" = {}::uuid and "album"."deletedAt" is null"#, sql.param(space))
        },
        &|sql| {
            format!(r#""shared_space_album"."spaceId" in {} and "album"."deletedAt" is null"#, accessible_spaces(sql, user))
        },
    )
    .await
}

async fn shared_space_album_hiddens(ctx: &Ctx<'_>) -> Flow {
    let user = ctx.user;
    deletes(
        ctx,
        "SharedSpaceAlbumHiddenDeleteV1",
        "shared_space_album_hidden_audit",
        &[("spaceId", r#""spaceId""#), ("albumId", r#""albumId""#), ("userId", r#""userId""#)],
        &|sql| format!(r#""userId" = {}::uuid"#, sql.param(user)),
    )
    .await?;
    let t = |c: &str| format!(r#""shared_space_album_hidden"."{c}""#);
    let data = object(&[("spaceId", t("spaceId")), ("albumId", t("albumId")), ("userId", t("userId"))]);
    space_rows(
        ctx,
        ("SharedSpaceAlbumHiddenBackfillV1", "SharedSpaceAlbumHiddenV1"),
        r#""shared_space_album_hidden" as "shared_space_album_hidden" inner join "album" on "album"."id" = "shared_space_album_hidden"."albumId""#,
        r#""shared_space_album_hidden"."updateId""#,
        &data,
        &|sql, space| {
            let (space, user) = (sql.param(space), sql.param(user));
            format!(
                r#""shared_space_album_hidden"."spaceId" = {space}::uuid and "shared_space_album_hidden"."userId" = {user}::uuid and "album"."deletedAt" is null"#
            )
        },
        &|sql| {
            format!(
                r#""shared_space_album_hidden"."userId" = {}::uuid and "album"."deletedAt" is null"#,
                sql.param(user)
            )
        },
    )
    .await
}

async fn shared_space_album_to_assets(ctx: &Ctx<'_>) -> Flow {
    let (now, user) = (ctx.now.clone(), ctx.user);
    let q = ctx.query("SharedSpaceAlbumToAssetDeleteV1");
    let mut sql = Sql::default();
    let own = window(&mut sql, r#""album_asset_audit"."id""#, &q);
    let own_albums = accessible_space_albums(&mut sql, user);
    let purged = window(&mut sql, r#""shared_space_album_asset_audit"."id""#, &q);
    let purged_albums = accessible_space_albums(&mut sql, user);
    let owner = sql.param(user);
    let removed = window(&mut sql, r#""album_space_asset_audit"."id""#, &q);
    let removed_albums = accessible_space_albums(&mut sql, user);
    sql.push(&format!(
        r#"select "rows"."id"::text, json_build_object('assetId', "rows"."assetId", 'albumId', "rows"."albumId")::text from (select "id", "assetId", "albumId" from "album_asset_audit" where {own} and "albumId" in {own_albums} union select "shared_space_album_asset_audit"."id" as "id", "shared_space_album_asset_audit"."assetId" as "assetId", "shared_space_album_asset_audit"."albumId" as "albumId" from "shared_space_album_asset_audit" inner join "asset" on "asset"."id" = "shared_space_album_asset_audit"."assetId" where {purged} and "shared_space_album_asset_audit"."albumId" in {purged_albums} and "asset"."ownerId" != {owner}::uuid union select "id", "assetId", "albumId" from "album_space_asset_audit" where {removed} and "albumId" in {removed_albums} order by "id" asc) as "rows""#
    ));
    let deleted = rows(ctx.state, sql, false).await?;
    ctx.send_rows("SharedSpaceAlbumToAssetDeleteV1", deleted).await?;

    let data = r#"json_build_object('assetId', "rows"."assetId", 'albumId', "rows"."albumId")::text"#;
    let link_columns = |link: &str| {
        format!(r#""{link}"."assetId" as "assetId", "{link}"."albumId" as "albumId", "{link}"."updateId""#)
    };
    let albums = space_album_entities(ctx, "SharedSpaceAlbumToAssetBackfillV1").await?;
    backfills(ctx, "SharedSpaceAlbumToAssetBackfillV1", "SharedSpaceAlbumToAssetV1", albums, &|sql, before, after, album| {
        let arms: Vec<String> = SPACE_ALBUM_LINKS
            .iter()
            .map(|link| {
                let album = sql.param(album);
                let window = backfill_window(sql, &format!(r#""{link}"."updateId""#), &now, before, after);
                let contributed = contributed(sql, link, user);
                format!(
                    r#"select {} from "{link}" inner join "asset" on "asset"."id" = "{link}"."assetId" where "{link}"."albumId" = {album}::uuid and {window} and {SPACE_VISIBLE}{contributed} and "asset"."deletedAt" is null"#,
                    link_columns(link)
                )
            })
            .collect();
        format!(r#"select "rows"."updateId"::text, {data} from ({} order by "updateId" asc) as "rows""#, arms.join(" union "))
    })
    .await?;

    let q = ctx.query("SharedSpaceAlbumToAssetV1");
    let mut sql = Sql::default();
    let arms: Vec<String> = SPACE_ALBUM_LINKS
        .iter()
        .map(|link| {
            let grantee = sql.param(user);
            let albums = accessible_space_albums(&mut sql, user);
            let window = window(&mut sql, &format!(r#""{link}"."updateId""#), &q);
            let contributed = contributed(&mut sql, link, user);
            format!(
                r#"select {} from "{link}" inner join "asset" on "asset"."id" = "{link}"."assetId" inner join "shared_space_album_user" on "shared_space_album_user"."albumId" = "{link}"."albumId" where "shared_space_album_user"."userId" = {grantee}::uuid and "{link}"."albumId" in {albums} and {window} and {SPACE_VISIBLE}{contributed}"#,
                link_columns(link)
            )
        })
        .collect();
    sql.push(&format!(
        r#"select "rows"."updateId"::text, {data} from ({} order by "updateId" asc) as "rows""#,
        arms.join(" union ")
    ));
    let rows = rows(ctx.state, sql, false).await?;
    ctx.send_rows("SharedSpaceAlbumToAssetV1", rows).await
}

/// the updates of the space album streams wait for both the create and the album to asset checkpoints.
fn space_album_gate<'a>(ctx: &'a Ctx<'_>, create_kind: &str) -> Option<&'a str> {
    ctx.checkpoints.get(create_kind)?;
    ctx.checkpoints.get("SharedSpaceAlbumToAssetV1").map(|c| c.update_id.as_str())
}

async fn shared_space_album_assets(ctx: &Ctx<'_>) -> Flow {
    let (now, user) = (ctx.now.clone(), ctx.user);
    // the arms select the raw columns, the union compares those, the outer query shapes them.
    let select = |sql: &mut Sql, key: &str| {
        let favorite = viewer_favorite(sql, user);
        format!(r#"{}, {favorite} as "isFavorite", {key}"#, columns("asset", &SHARED_ASSET_COLUMNS))
    };
    let wrap = |arms: Vec<String>| {
        format!(
            r#"select "asset"."updateId"::text, {} from ({} order by "updateId" asc) as "asset""#,
            asset_v2(r#""asset"."isFavorite""#, false),
            arms.join(" union ")
        )
    };
    let albums = space_album_entities(ctx, "SharedSpaceAlbumAssetBackfillV1").await?;
    album_asset_like(
        ctx,
        ("SharedSpaceAlbumAssetBackfillV1", "SharedSpaceAlbumAssetUpdateV1", "SharedSpaceAlbumAssetCreateV1"),
        albums,
        space_album_gate(ctx, "SharedSpaceAlbumAssetCreateV1"),
        &|sql, before, after, album| {
            let arms = SPACE_ALBUM_LINKS
                .iter()
                .map(|link| {
                    let select = select(sql, &format!(r#""{link}"."updateId""#));
                    let album = sql.param(album);
                    let window = backfill_window(sql, &format!(r#""{link}"."updateId""#), &now, before, after);
                    let contributed = contributed(sql, link, user);
                    format!(
                        r#"select {select} from "{link}" inner join "asset" on "asset"."id" = "{link}"."assetId" inner join "album" on "album"."id" = "{link}"."albumId" where "{link}"."albumId" = {album}::uuid and "album"."deletedAt" is null and {window} and {SPACE_VISIBLE}{contributed} and "asset"."deletedAt" is null"#
                    )
                })
                .collect();
            wrap(arms)
        },
        &|sql, q, gate| {
            let arms = SPACE_ALBUM_LINKS
                .iter()
                .map(|link| {
                    let select = select(sql, r#""asset"."updateId""#);
                    let window = window(sql, r#""asset"."updateId""#, q);
                    let (gate, grantee) = (sql.param(gate), sql.param(user));
                    let albums = accessible_space_albums(sql, user);
                    let contributed = contributed(sql, link, user);
                    format!(
                        r#"select {select} from "asset" inner join "{link}" on "{link}"."assetId" = "asset"."id" inner join "shared_space_album_user" on "shared_space_album_user"."albumId" = "{link}"."albumId" where {window} and "{link}"."updateId" <= {gate}::uuid and "shared_space_album_user"."userId" = {grantee}::uuid and "{link}"."albumId" in {albums} and {SPACE_VISIBLE}{contributed}"#
                    )
                })
                .collect();
            wrap(arms)
        },
        &|sql, q| {
            let arms = SPACE_ALBUM_LINKS
                .iter()
                .map(|link| {
                    let select = select(sql, &format!(r#""{link}"."updateId""#));
                    let grantee = sql.param(user);
                    let albums = accessible_space_albums(sql, user);
                    let window = window(sql, &format!(r#""{link}"."updateId""#), q);
                    let contributed = contributed(sql, link, user);
                    format!(
                        r#"select {select} from "{link}" inner join "asset" on "asset"."id" = "{link}"."assetId" inner join "shared_space_album_user" on "shared_space_album_user"."albumId" = "{link}"."albumId" where "shared_space_album_user"."userId" = {grantee}::uuid and "{link}"."albumId" in {albums} and {window} and {SPACE_VISIBLE}{contributed} and "asset"."deletedAt" is null"#
                    )
                })
                .collect();
            wrap(arms)
        },
    )
    .await
}

async fn shared_space_album_asset_exifs(ctx: &Ctx<'_>) -> Flow {
    let (now, user) = (ctx.now.clone(), ctx.user);
    let select = |key: &str| format!("{}, {key}", columns("asset_exif", &EXIF_COLUMNS));
    let wrap = |arms: Vec<String>| {
        format!(
            r#"select "asset_exif"."updateId"::text, {} from ({} order by "updateId" asc) as "asset_exif""#,
            exif(),
            arms.join(" union ")
        )
    };
    let albums = space_album_entities(ctx, "SharedSpaceAlbumAssetExifBackfillV1").await?;
    album_asset_like(
        ctx,
        ("SharedSpaceAlbumAssetExifBackfillV1", "SharedSpaceAlbumAssetExifUpdateV1", "SharedSpaceAlbumAssetExifCreateV1"),
        albums,
        space_album_gate(ctx, "SharedSpaceAlbumAssetExifCreateV1"),
        &|sql, before, after, album| {
            let arms = SPACE_ALBUM_LINKS
                .iter()
                .map(|link| {
                    let album = sql.param(album);
                    let window = backfill_window(sql, &format!(r#""{link}"."updateId""#), &now, before, after);
                    let contributed = contributed(sql, link, user);
                    format!(
                        r#"select {} from "{link}" inner join "asset_exif" on "asset_exif"."assetId" = "{link}"."assetId" inner join "album" on "album"."id" = "{link}"."albumId" inner join "asset" on "asset"."id" = "{link}"."assetId" where "{link}"."albumId" = {album}::uuid and "album"."deletedAt" is null and {window} and {SPACE_VISIBLE}{contributed} and "asset"."deletedAt" is null"#,
                        select(&format!(r#""{link}"."updateId""#))
                    )
                })
                .collect();
            wrap(arms)
        },
        &|sql, q, gate| {
            let arms = SPACE_ALBUM_LINKS
                .iter()
                .map(|link| {
                    let window = window(sql, r#""asset_exif"."updateId""#, q);
                    let (gate, grantee) = (sql.param(gate), sql.param(user));
                    let albums = accessible_space_albums(sql, user);
                    let contributed = contributed(sql, link, user);
                    format!(
                        r#"select {} from "asset_exif" inner join "{link}" on "{link}"."assetId" = "asset_exif"."assetId" inner join "asset" on "asset"."id" = "asset_exif"."assetId" inner join "shared_space_album_user" on "shared_space_album_user"."albumId" = "{link}"."albumId" where {window} and "{link}"."updateId" <= {gate}::uuid and "shared_space_album_user"."userId" = {grantee}::uuid and "{link}"."albumId" in {albums} and {SPACE_VISIBLE}{contributed}"#,
                        select(r#""asset_exif"."updateId""#)
                    )
                })
                .collect();
            wrap(arms)
        },
        &|sql, q| {
            let arms = SPACE_ALBUM_LINKS
                .iter()
                .map(|link| {
                    let grantee = sql.param(user);
                    let albums = accessible_space_albums(sql, user);
                    let window = window(sql, &format!(r#""{link}"."updateId""#), q);
                    let contributed = contributed(sql, link, user);
                    format!(
                        r#"select {} from "{link}" inner join "asset_exif" on "asset_exif"."assetId" = "{link}"."assetId" inner join "asset" on "asset"."id" = "{link}"."assetId" inner join "shared_space_album_user" on "shared_space_album_user"."albumId" = "{link}"."albumId" where "shared_space_album_user"."userId" = {grantee}::uuid and "{link}"."albumId" in {albums} and {window} and {SPACE_VISIBLE}{contributed} and "asset"."deletedAt" is null"#,
                        select(&format!(r#""{link}"."updateId""#))
                    )
                })
                .collect();
            wrap(arms)
        },
    )
    .await
}

fn deprecated(kind: &str, replacement: &str) -> Stop {
    Stop::Error(ApiError::bad_request(format!(
        "SyncRequestType.{kind} is deprecated, use SyncRequestType.{replacement} instead"
    )))
}

async fn run_types(ctx: &Ctx<'_>, types: &[String]) -> Flow {
    for kind in ORDER {
        if !types.iter().any(|t| t == kind) {
            continue;
        }
        match kind {
            "AssetsV1" => return Err(deprecated("AssetsV1", "AssetsV2")),
            "PartnerAssetsV1" => return Err(deprecated("PartnerAssetsV1", "PartnerAssetsV2")),
            "AlbumAssetsV1" => return Err(deprecated("AlbumAssetsV1", "AlbumAssetsV2")),
            "AssetFacesV1" => return Err(deprecated("AssetFacesV1", "AssetFacesV2")),
            "AuthUsersV1" => auth_users(ctx, "AuthUserV1").await?,
            "AuthUsersV2" => auth_users(ctx, "AuthUserV2").await?,
            "UsersV1" => users(ctx).await?,
            "PartnersV1" => partners(ctx).await?,
            "AssetsV2" => assets(ctx).await?,
            "StacksV1" => stacks(ctx).await?,
            "PartnerAssetsV2" => partner_assets(ctx).await?,
            "PartnerStacksV1" => partner_stacks(ctx).await?,
            "AlbumAssetsV2" => album_assets(ctx).await?,
            "AlbumsV1" => albums_v1(ctx).await?,
            "AlbumsV2" => albums_v2(ctx).await?,
            "AlbumUsersV1" => album_users(ctx).await?,
            "AlbumToAssetsV1" => album_to_assets(ctx).await?,
            "AssetExifsV1" => asset_exifs(ctx).await?,
            "AlbumAssetExifsV1" => album_asset_exifs(ctx).await?,
            "AssetOcrV1" => asset_ocr(ctx).await?,
            "PartnerAssetExifsV1" => partner_asset_exifs(ctx).await?,
            "PeopleV1" => people(ctx).await?,
            "AssetFacesV2" => asset_faces(ctx, "AssetFaceV2").await?,
            "AssetFacesV3" => asset_faces(ctx, "AssetFaceV3").await?,
            "UserMetadataV1" => user_metadata(ctx).await?,
            "AssetMetadataV1" => asset_metadata(ctx).await?,
            "AssetEditsV1" => asset_edits(ctx).await?,
            "MemoriesV1" => memories(ctx).await?,
            "MemoryToAssetsV1" => memory_assets(ctx).await?,
            "SharedSpacesV1" => shared_spaces(ctx).await?,
            "SharedSpaceMembersV1" => shared_space_members(ctx).await?,
            "SharedSpaceAssetsV1" => shared_space_assets(ctx).await?,
            "SharedSpaceToAssetsV1" => shared_space_to_assets(ctx).await?,
            "SharedSpaceAssetExifsV1" => shared_space_asset_exifs(ctx).await?,
            "LibrariesV1" => libraries(ctx).await?,
            "SharedSpaceLibrariesV1" => shared_space_libraries(ctx).await?,
            "LibraryAssetsV1" => library_assets(ctx).await?,
            "LibraryAssetExifsV1" => library_asset_exifs(ctx).await?,
            "SharedSpaceAlbumsV1" => shared_space_albums(ctx).await?,
            "SharedSpaceAlbumFoldersV1" => shared_space_album_folders(ctx).await?,
            "SharedSpaceAlbumLinksV1" => shared_space_album_links(ctx).await?,
            "SharedSpaceAlbumHiddensV1" => shared_space_album_hiddens(ctx).await?,
            "SharedSpaceAlbumToAssetsV1" => shared_space_album_to_assets(ctx).await?,
            "SharedSpaceAlbumAssetsV1" => shared_space_album_assets(ctx).await?,
            "SharedSpaceAlbumAssetExifsV1" => shared_space_album_asset_exifs(ctx).await?,
            "AssetFavoritesV1" => asset_favorites(ctx).await?,
            _ => {}
        }
    }
    Ok(())
}

/// `needsFullSync`: a complete ack older than 30 days means the audit tables may have been pruned.
fn needs_full_sync(checkpoints: &Checkpoints) -> bool {
    let Some(complete) = checkpoints.get("SyncCompleteV1") else {
        return false;
    };
    let hex: String = complete.update_id.replace('-', "").chars().take(12).collect();
    // `Number.parseInt` reads the leading hex digits and stops at the first other character.
    let digits: String = hex.chars().take_while(char::is_ascii_hexdigit).collect();
    let Ok(millis) = i64::from_str_radix(&digits, 16) else {
        // `NaN` compares false, so no full sync.
        return false;
    };
    let now = jiff::Timestamp::now().as_millisecond();
    millis < now - MAX_DAYS * 24 * 60 * 60 * 1000
}

async fn run(state: AppState, out: Out, user: Uuid, session: Uuid, types: Vec<String>, reset: bool) -> Flow {
    let mut db = state.db();
    if reset {
        reset_progress(&mut db, session).await?;
    }
    let mut sql = Sql::default();
    let id = sql.param(session);
    sql.push(&format!(r#"select "isPendingSyncReset"::text from "session" where "id" = {id}::uuid"#));
    if sql.text(&mut db).await?.as_deref() == Some("true") {
        out.line("SyncResetV1", "{}", None, ("reset", None)).await?;
        return Ok(());
    }

    let mut sql = Sql::default();
    let id = sql.param(session);
    sql.push(&format!(r#"select "type", "ack" from "session_sync_checkpoint" where "sessionId" = {id}::uuid"#));
    let checkpoints: Checkpoints = sql
        .text_rows(&mut db)
        .await?
        .into_iter()
        .map(|row| {
            let kind = row.first().cloned().flatten().unwrap_or_default();
            let ack = from_ack(&row.get(1).cloned().flatten().unwrap_or_default());
            (kind, ack)
        })
        .collect();
    if needs_full_sync(&checkpoints) {
        out.line("SyncResetV1", "{}", None, ("reset", None)).await?;
        return Ok(());
    }

    let mut sql = Sql::default();
    sql.push(r#"select imora_uuid_v7(now() - interval '1 millisecond')::text"#);
    let now = sql.text(&mut db).await?.unwrap_or_default();
    drop(db);

    let ctx = Ctx {
        state: &state,
        out: &out,
        now: now.clone(),
        user,
        session,
        checkpoints: &checkpoints,
        fork_aware: types.iter().any(|t| FORK_TYPES.contains(&t.as_str())),
    };
    run_types(&ctx, &types).await?;
    out.line("SyncCompleteV1", "{}", None, (&now, None)).await?;
    Ok(())
}

/// `getSyncStream`: an error before the first line is answered as json, one after it leaves the
/// response open, like express once the headers went out.
pub async fn stream(
    state: AppState,
    auth: &AuthContext,
    types: Vec<String>,
    reset: bool,
) -> ApiResult<axum::response::Response> {
    let session = auth.session.as_ref().ok_or_else(session_required)?.id;
    let user = auth.user.id;
    let (tx, mut rx) = mpsc::channel::<Event>(64);
    let task_tx = tx.clone();
    tokio::spawn(async move {
        let out = Out { tx: task_tx.clone() };
        // the work runs in its own task, so a panic still reaches the client as an error.
        let work = tokio::spawn(run(state, out, user, session, types, reset));
        let error = match work.await {
            Ok(Ok(()) | Err(Stop::Closed)) => return,
            Ok(Err(Stop::Error(error))) => error,
            Err(panic) => ApiError::internal(panic),
        };
        let _ = task_tx.send(Event::Fail(error)).await;
    });
    drop(tx);

    let first = rx.recv().await;
    let first = match first {
        Some(Event::Fail(error)) => return Err(error),
        Some(Event::Line(bytes)) => Some(bytes),
        None => None,
    };
    let rest = futures_util::stream::unfold(rx, |mut rx| async move {
        match rx.recv().await {
            Some(Event::Line(bytes)) => Some((Ok::<Bytes, std::io::Error>(bytes), rx)),
            // once lines went out gallery's error handler cannot answer, so the response stays
            // open without another byte until the client gives up.
            Some(Event::Fail(error)) => {
                tracing::error!("{}", error.message);
                std::future::pending::<()>().await;
                None
            }
            None => None,
        }
    });
    let body = match first {
        Some(first) => Body::from_stream(futures_util::StreamExt::chain(
            futures_util::stream::once(async move { Ok::<Bytes, std::io::Error>(first) }),
            rest,
        )),
        None => Body::empty(),
    };
    Ok(axum::response::Response::builder()
        .status(200)
        .header("content-type", "application/jsonlines+json")
        .body(body)
        .expect("sync response"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acks_split_in_three() {
        assert_eq!(
            from_ack("AlbumAssetBackfillV2|a|b|c"),
            Ack { kind: "AlbumAssetBackfillV2".into(), update_id: "a".into(), extra_id: Some("b|c".into()) }
        );
        assert_eq!(from_ack("SyncResetV1"), Ack { kind: "SyncResetV1".into(), update_id: "".into(), extra_id: None });
        assert_eq!(to_ack("AssetV2", "x", None), "AssetV2|x");
        assert_eq!(to_ack("SyncAckV1", "x", Some("complete")), "SyncAckV1|x|complete");
    }

    #[test]
    fn old_complete_acks_ask_for_a_full_sync() {
        let at = |millis: i64| {
            let hex = format!("{millis:012x}");
            let id = format!("{}-{}-7000-8000-000000000000", &hex[..8], &hex[8..12]);
            HashMap::from([(
                "SyncCompleteV1".to_string(),
                Ack { kind: "SyncCompleteV1".into(), update_id: id, extra_id: None },
            )])
        };
        let now = jiff::Timestamp::now().as_millisecond();
        assert!(!needs_full_sync(&at(now - 1000)));
        assert!(needs_full_sync(&at(now - 31 * 24 * 3600 * 1000)));
        assert!(!needs_full_sync(&HashMap::new()));
    }
}
