//! face suggestions: faces near a named person that a human confirms, rejects or ignores.
//!
//! gallery's scan job fills the queue of pending suggestions, imora only reads and resolves it.

use serde_json::{Value, json};
use uuid::Uuid;

use super::{edit, find, uuid_of};
use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::{Sql, iso_sql},
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    system_config::SystemConfig,
};

/// `PersonFaceSuggestionParamsDto`.
pub struct SuggestionParams {
    pub id: Uuid,
    pub asset_face_id: Uuid,
}

impl Dto for SuggestionParams {
    fn validate(v: &mut Validator) -> Self {
        Self { id: v.uuid("id"), asset_face_id: v.uuid("assetFaceId") }
    }
}

/// `PersonFaceSuggestionPageQueryDto`.
pub struct SuggestionPage {
    page: i64,
    size: i64,
}

impl Dto for SuggestionPage {
    fn validate(v: &mut Validator) -> Self {
        Self {
            page: v.optional_coerced_int("page", 1, i64::MAX).unwrap_or(1),
            size: v.optional_coerced_int("size", 1, 100).unwrap_or(50),
        }
    }
}

/// `applyPendingEligibility` and `excludeNegativeVerdict` on `fpv`, `af` and `asset`.
fn eligible(sql: &mut Sql, max: f64, suggestion_max: f64, negative: &str) -> String {
    let (max, suggestion_max) = (sql.param(max), sql.param(suggestion_max));
    format!(
        r#""fpv"."status" = 'pending' and "fpv"."distance" > {max}::float8 and "fpv"."distance" <= {suggestion_max}::float8
        and "af"."personGroupId" is null and "af"."deletedAt" is null and "af"."isVisible" is true
        and "asset"."deletedAt" is null and "asset"."isOffline" is false and "asset"."visibility" in ('archive', 'timeline')
        and not exists (select from "face_identity_face" as "fif" where "fif"."assetFaceId" = "fpv"."assetFaceId" and "fif"."source" = 'manual')
        and not exists (select from "face_person_verdict" as "neg" where "neg"."assetFaceId" = "fpv"."assetFaceId"
          and "neg"."status" in ('rejected', 'ignored') and ({negative}))"#
    )
}

/// `getFaceSuggestions`, owners only.
pub async fn list(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid, dto: SuggestionPage) -> ApiResult<Value> {
    access::require(db, auth, Permission::PersonUpdate, &[id]).await?;
    let config = SystemConfig::load_cached(db).await?.machine_learning.facial_recognition;
    let empty = json!({ "total": 0, "items": [] });
    if !config.suggestions_enabled() {
        return Ok(empty);
    }

    // only named, visible people are scanned.
    let mut sql = Sql::default();
    let group = sql.param(id);
    sql.push(&format!(
        r#"select json_build_object('identityId', "person"."identityId")::text from "person"
        where "person"."personGroupId" = {group}::uuid and "person"."name" != '' and "person"."isHidden" = false and "person"."type" = 'person'"#
    ));
    let Some(scannable) = sql.json_row(db).await? else {
        return Ok(empty);
    };

    let from = |sql: &mut Sql| {
        let group = sql.param(id);
        let mut negative = format!(r#""neg"."personGroupId" = {group}::uuid"#);
        if let Some(identity) = uuid_of(&scannable["identityId"]) {
            negative.push_str(&format!(r#" or "neg"."identityId" = {}::uuid"#, sql.param(identity)));
        }
        let conditions = eligible(sql, config.max_distance, config.suggestions.max_distance, &negative);
        format!(
            r#"from "face_person_verdict" as "fpv" inner join "asset_face" as "af" on "af"."id" = "fpv"."assetFaceId"
            inner join "asset" on "asset"."id" = "af"."assetId"
            where "fpv"."personGroupId" = {group}::uuid and {conditions}"#
        )
    };

    let mut sql = Sql::default();
    let tail = from(&mut sql);
    sql.push(&format!("select count(*)::text {tail}"));
    let total: i64 = sql.text(db).await?.and_then(|n| n.parse().ok()).unwrap_or(0);

    let mut sql = Sql::default();
    let tail = from(&mut sql);
    let (limit, offset) = (sql.param(dto.size), sql.param((dto.page - 1) * dto.size));
    sql.push(&format!(
        r#"select json_build_object('assetFaceId', "fpv"."assetFaceId", 'assetId', "af"."assetId", 'distance', "fpv"."distance",
          'imageWidth', "af"."imageWidth", 'imageHeight', "af"."imageHeight", 'boundingBoxX1', "af"."boundingBoxX1",
          'boundingBoxX2', "af"."boundingBoxX2", 'boundingBoxY1', "af"."boundingBoxY1", 'boundingBoxY2', "af"."boundingBoxY2",
          'fileCreatedAt', {created})::text
        {tail} order by "fpv"."distance" asc limit {limit}::int offset {offset}::int"#,
        created = iso_sql(r#""asset"."fileCreatedAt""#),
    ));
    let items: Vec<Value> = sql
        .json_rows(db)
        .await?
        .into_iter()
        .map(|mut item| {
            if item["fileCreatedAt"].is_null() {
                item.as_object_mut().map(|i| i.shift_remove("fileCreatedAt"));
            }
            item
        })
        .collect();
    Ok(json!({ "total": total, "items": items }))
}

/// `confirmFaceSuggestion`: claim the queue row, then place the face on the person in one transaction.
pub async fn confirm(
    db: &mut imora_core::db::Db,
    jobs: &imora_core::jobs::Jobs,
    auth: &AuthContext,
    params: SuggestionParams,
) -> ApiResult<Value> {
    let config = SystemConfig::load_cached(db).await?.machine_learning.facial_recognition;
    if !config.suggestions_enabled() {
        return Ok(json!({ "acted": false }));
    }
    let SuggestionParams { id, asset_face_id: face } = params;
    access::require(db, auth, Permission::PersonUpdate, &[id]).await?;
    access::require(db, auth, Permission::PersonCreate, &[face]).await?;
    let person = find(db, id).await?.ok_or_else(|| ApiError::bad_request("Person not found"))?;

    // `getFaceById`, which fails without a live face.
    let mut sql = Sql::default();
    let (viewer, face_param) = (sql.param(auth.user.id), sql.param(face));
    sql.push(&format!(
        r#"select json_build_object('person', (select to_json(obj) from (select "person".* from "person"
          where "person"."personGroupId" = "asset_face"."personGroupId"
          order by case when "person"."ownerId" = {viewer}::uuid then 0 else 1 end limit 1) as obj))::text
        from "asset_face" where "asset_face"."id" = {face_param}::uuid and "asset_face"."deletedAt" is null"#
    ));
    let row = sql.json_row(db).await?.ok_or_else(|| ApiError::internal("no result"))?;

    let mut tx = db.transaction().await?;
    let mut sql = Sql::default();
    let (group, face_param) = (sql.param(id), sql.param(face));
    let negative = format!(r#""neg"."personGroupId" = {group}::uuid or "neg"."identityId" = "person"."identityId""#);
    let conditions = eligible(&mut sql, config.max_distance, config.suggestions.max_distance, &negative);
    sql.push(&format!(
        r#"delete from "face_person_verdict" where "id" in (select "fpv"."id" as "id" from "face_person_verdict" as "fpv"
          inner join "asset_face" as "af" on "af"."id" = "fpv"."assetFaceId"
          inner join "asset" on "asset"."id" = "af"."assetId"
          left join "person" on "person"."personGroupId" = "fpv"."personGroupId"
          where "fpv"."personGroupId" = {group}::uuid and "fpv"."assetFaceId" = {face_param}::uuid and {conditions})
        returning "id""#
    ));
    if sql.uuids_column(&mut tx).await?.is_empty() {
        tx.commit().await?;
        return Ok(json!({ "acted": false }));
    }

    let mut sql = Sql::default();
    let (group, face_param) = (sql.param(id), sql.param(face));
    sql.push(&format!(
        r#"update "asset_face" set "personGroupId" = {group}::uuid where "asset_face"."id" = {face_param}::uuid"#
    ));
    sql.try_execute(&mut tx).await.map_err(ApiError::internal)?;
    let mut sql = Sql::default();
    let face_param = sql.param(face);
    sql.push(&format!(
        r#"delete from "face_person_verdict" where "assetFaceId" = {face_param}::uuid and "status" = 'pending'"#
    ));
    sql.try_execute(&mut tx).await.map_err(ApiError::internal)?;
    let identity = edit::ensure_identity(&mut tx, id).await?;
    edit::replace_face_identity(&mut tx, face, identity, "manual").await?;
    let mut sql = Sql::default();
    let (face_param, group, identity_param) = (sql.param(face), sql.param(id), sql.param(identity));
    sql.push(&format!(
        r#"delete from "face_person_verdict" where "assetFaceId" = any(array[{face_param}::uuid]) and "status" in ('rejected', 'ignored')
          and ("face_person_verdict"."personGroupId" = {group}::uuid or "face_person_verdict"."identityId" = {identity_param}::uuid)"#
    ));
    sql.try_execute(&mut tx).await.map_err(ApiError::internal)?;
    tx.commit().await?;

    if person["faceAssetId"].is_null() {
        let items = edit::new_feature_photo(db, &[(person["ownerId"].clone(), id)]).await?;
        edit::queue(jobs, items).await?;
    }
    let other = &row["person"];
    if other.is_object()
        && other["faceAssetId"].as_str() == Some(&face.to_string())
        && let Some(group) = uuid_of(&other["personGroupId"])
    {
        let items = edit::new_feature_photo(db, &[(other["ownerId"].clone(), group)]).await?;
        edit::queue(jobs, items).await?;
    }
    Ok(json!({ "acted": true }))
}

/// `markRejected` and `markIgnored`, stamped with the person's identity and the actor.
pub async fn mark(
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    params: SuggestionParams,
    status: &str,
) -> ApiResult<Value> {
    let SuggestionParams { id, asset_face_id: face } = params;
    access::require(db, auth, Permission::PersonUpdate, &[id]).await?;
    access::require(db, auth, Permission::PersonCreate, &[face]).await?;
    let identity = edit::ensure_identity(db, id).await?;
    let mut sql = Sql::default();
    let (group, face, identity, status, actor) =
        (sql.param(id), sql.param(face), sql.param(identity), sql.param(status), sql.param(auth.user.id));
    sql.push(&format!(
        r#"insert into "face_person_verdict" ("personGroupId", "assetFaceId", "identityId", "status", "source", "actorId", "distance")
        values ({group}::uuid, {face}::uuid, {identity}::uuid, {status}, 'suggestion', {actor}::uuid, null)
        on conflict ("personGroupId", "assetFaceId") where "personGroupId" is not null do update
        set "status" = {status}, "identityId" = coalesce(excluded."identityId", "face_person_verdict"."identityId"),
          "source" = 'suggestion', "actorId" = {actor}::uuid, "updatedAt" = now()
        returning "id""#
    ));
    let acted = !sql.uuids_column(db).await?.is_empty();
    Ok(json!({ "acted": acted }))
}
