//! immich's cluster groups: users in one cluster group have their faces recognised together, so the same human
//! is one person group for all of them, each member with a person of their own in it.

use serde_json::{Value, json};
use uuid::Uuid;

use super::sharing::map_user;
use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::{Sql, iso_sql},
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    jobs::{JobItem, Jobs},
};

/// `ClusterGroupRequestCreateDto`.
pub struct RequestCreate {
    user_id: Uuid,
}

impl Dto for RequestCreate {
    fn validate(v: &mut Validator) -> Self {
        Self { user_id: v.uuid("userId") }
    }
}

const REQUEST: &str = r#"json_build_object('id', "cluster_group_request"."id",
  'clusterGroupId', "cluster_group_request"."clusterGroupId", 'userId', "cluster_group_request"."userId",
  'createdAt', "#;

fn request_json() -> String {
    format!(r#"{REQUEST}{})::text"#, iso_sql(r#""cluster_group_request"."createdAt""#))
}

/// `searchRequests`, oldest first.
async fn search(db: &mut imora_core::db::Db, user: Option<Uuid>, group: Option<Uuid>) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let mut filters = vec!["true".to_string()];
    if let Some(user) = user {
        filters.push(format!(r#""cluster_group_request"."userId" = {}::uuid"#, sql.param(user)));
    }
    if let Some(group) = group {
        filters.push(format!(r#""cluster_group_request"."clusterGroupId" = {}::uuid"#, sql.param(group)));
    }
    sql.push(&format!(
        r#"select {} from "cluster_group_request" where {} order by "cluster_group_request"."createdAt" asc"#,
        request_json(),
        filters.join(" and ")
    ));
    Ok(Value::Array(sql.json_rows(db).await?))
}

/// `ClusterGroupService.getRequests`: the invites the user received.
pub async fn requests(db: &mut imora_core::db::Db, auth: &AuthContext) -> ApiResult<Value> {
    search(db, Some(auth.user.id), None).await
}

/// `ClusterGroupService.getRequestsForGroup`: the invites a cluster group sent.
pub async fn group_requests(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    access::require(db, auth, Permission::ClusterGroupRead, &[id]).await?;
    search(db, None, Some(id)).await
}

/// `ClusterGroupService.getUsers`: the members, the user first, then by name.
pub async fn users(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    access::require(db, auth, Permission::ClusterGroupRead, &[id]).await?;
    let mut sql = Sql::default();
    let (group, user) = (sql.param(id), sql.param(auth.user.id));
    sql.push(&format!(
        r#"select json_build_object('id', "id", 'name', "name", 'email', "email", 'avatarColor', "avatarColor",
          'profileImagePath', "profileImagePath", 'profileChangedAt', {})::text
        from "user" where "user"."clusterGroupId" = {group}::uuid and "user"."deletedAt" is null
        order by "user"."id" = {user}::uuid desc, "user"."name" asc"#,
        iso_sql(r#""user"."profileChangedAt""#)
    ));
    Ok(Value::Array(sql.json_rows(db).await?.iter().map(map_user).collect()))
}

/// `ClusterGroupService.createRequest`: whether the invite is new, and the invite. the notification for a new
/// one is the caller's.
pub async fn create_request(
    db: &mut imora_core::db::Db,
    auth: &AuthContext,
    id: Uuid,
    dto: RequestCreate,
) -> ApiResult<(bool, Value)> {
    access::require(db, auth, Permission::ClusterGroupRequestCreate, &[id]).await?;
    if dto.user_id == auth.user.id {
        return Err(ApiError::bad_request("Cannot request to join your own cluster group"));
    }
    let mut sql = Sql::default();
    let user = sql.param(dto.user_id);
    sql.push(&format!(r#"select "id" from "user" where "id" = {user}::uuid and "deletedAt" is null"#));
    if sql.uuids_column(db).await?.is_empty() {
        return Err(ApiError::bad_request("User not found"));
    }
    let mut sql = Sql::default();
    let (group, user) = (sql.param(id), sql.param(dto.user_id));
    // the update is pointless, but makes the conflicting row come back.
    sql.push(&format!(
        r#"insert into "cluster_group_request" ("clusterGroupId", "userId") values ({group}::uuid, {user}::uuid)
        on conflict ("clusterGroupId", "userId") do update set "clusterGroupId" = "excluded"."clusterGroupId"
        returning json_build_object('inserted', xmax = 0, 'request', {})::text"#,
        request_json().trim_end_matches("::text")
    ));
    let row = sql.json_row(db).await?.ok_or_else(|| ApiError::bad_request("Request not found"))?;
    Ok((row["inserted"] == true, row["request"].clone()))
}

/// `ClusterGroupService.acceptRequest`: the user moves into the inviting cluster group.
pub async fn accept(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    access::require(db, auth, Permission::ClusterGroupRequestRead, &[id]).await?;
    let mut sql = Sql::default();
    let request = sql.param(id);
    sql.push(&format!(
        r#"select "clusterGroupId" from "cluster_group_request" where "cluster_group_request"."id" = {request}::uuid"#
    ));
    let group =
        sql.uuids_column(db).await?.into_iter().next().ok_or_else(|| ApiError::bad_request("Request not found"))?;
    let mut tx = db.transaction().await?;
    reassign_cluster(&mut tx, auth.user.id, group).await?;
    set_cluster(&mut tx, auth.user.id, group).await?;
    let mut sql = Sql::default();
    let request = sql.param(id);
    sql.push(&format!(r#"delete from "cluster_group_request" where "cluster_group_request"."id" = {request}::uuid"#));
    sql.try_execute(&mut tx).await.map_err(ApiError::internal)?;
    tx.commit().await?;
    Ok(())
}

/// `ClusterGroupService.deleteRequest`: declined by the invited user, or taken back by the group.
pub async fn delete_request(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    access::require(db, auth, Permission::ClusterGroupRequestDelete, &[id]).await?;
    let mut sql = Sql::default();
    let request = sql.param(id);
    sql.push(&format!(r#"delete from "cluster_group_request" where "cluster_group_request"."id" = {request}::uuid"#));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

/// `ClusterGroupService.regeneratePeople`: recognition runs again for the faces of the group's members only.
pub async fn regenerate(db: &mut imora_core::db::Db, jobs: &Jobs, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    access::require(db, auth, Permission::ClusterGroupAdmin, &[id]).await?;
    let job = JobItem::new("FacialRecognitionQueueAll", json!({ "clusterGroupId": id, "force": true }));
    jobs.queue(job).await.map_err(ApiError::internal)
}

/// `ClusterGroupService.leave`: the user moves into a new cluster group of their own.
pub async fn leave(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    access::require(db, auth, Permission::ClusterGroupLeave, &[id]).await?;
    let mut sql = Sql::default();
    let (group, user) = (sql.param(id), sql.param(auth.user.id));
    sql.push(&format!(
        r#"select "user"."id" from "user" where "user"."clusterGroupId" = {group}::uuid and "user"."id" != {user}::uuid
          and "user"."deletedAt" is null limit 1"#
    ));
    if sql.uuids_column(db).await?.is_empty() {
        return Err(ApiError::bad_request("Cannot leave a cluster group without any other members"));
    }
    let mut tx = db.transaction().await?;
    let mut sql = Sql::default();
    sql.push(r#"insert into "cluster_group" default values returning "id""#);
    let group = sql.uuids_column(&mut tx).await?.into_iter().next().ok_or_else(|| ApiError::internal("no result"))?;
    reassign_cluster(&mut tx, auth.user.id, group).await?;
    set_cluster(&mut tx, auth.user.id, group).await?;
    tx.commit().await?;
    Ok(())
}

async fn set_cluster(tx: &mut dyn imora_core::db::Executor, user: Uuid, group: Uuid) -> ApiResult<()> {
    let mut sql = Sql::default();
    let (group, user) = (sql.param(group), sql.param(user));
    sql.push(&format!(r#"update "user" set "clusterGroupId" = {group}::uuid where "user"."id" = {user}::uuid"#));
    sql.try_execute(tx).await.map_err(ApiError::internal)?;
    Ok(())
}

/// `personRepository.reassignCluster`: a person group only the user has people in moves to the new cluster as it
/// is, every other one the user has a person in gets a fresh group for the user, which takes the user's person
/// and the faces on the user's photos. gallery's design hooks the fork rows on: the fresh group keeps the old
/// group's identity and species, so the user still sees one card, and the user's face review verdicts and
/// declines follow their faces.
pub async fn reassign_cluster(tx: &mut dyn imora_core::db::Executor, user: Uuid, cluster: Uuid) -> ApiResult<()> {
    let mut sql = Sql::default();
    let (cluster_param, user_param) = (sql.param(cluster), sql.param(user));
    sql.push(&format!(
        r#"update "person_group" set "clusterGroupId" = {cluster_param}::uuid
        where "person_group"."id" in (select "person"."personGroupId" from "person" where "person"."ownerId" = {user_param}::uuid)
          and not exists (select from "person" where "person"."personGroupId" = "person_group"."id"
            and "person"."ownerId" != {user_param}::uuid)"#
    ));
    sql.try_execute(tx).await.map_err(ApiError::internal)?;

    let mut sql = Sql::default();
    let user_param = sql.param(user);
    sql.push(&format!(
        r#"select distinct "person"."personGroupId" from "person"
        where "person"."ownerId" = {user_param}::uuid and exists (select from "person" as "other"
          where "other"."personGroupId" = "person"."personGroupId" and "other"."ownerId" != {user_param}::uuid)"#
    ));
    let old = sql.uuids_column(tx).await?;
    if old.is_empty() {
        return Ok(());
    }
    let new: Vec<Uuid> = old.iter().map(|_| Uuid::new_v4()).collect();
    // every statement binds the cluster as $1, the user as $2, and the moves as $3 and $4.
    let moves = r#"(select * from unnest($3::uuid[], $4::uuid[]) as "m"("oldId", "newId")) as "move""#;
    let statements = [
        format!(r#"insert into "person_group" ("id", "clusterGroupId") select "move"."newId", $1::uuid from {moves}"#),
        format!(
            r#"insert into "person_identity" ("personGroupId", "identityId") select "move"."newId", "person_identity"."identityId"
            from {moves} inner join "person_identity" on "person_identity"."personGroupId" = "move"."oldId""#
        ),
        format!(
            r#"insert into "person_pet" ("personGroupId", "species") select "move"."newId", "person_pet"."species"
            from {moves} inner join "person_pet" on "person_pet"."personGroupId" = "move"."oldId""#
        ),
        format!(
            r#"update "person" set "personGroupId" = "move"."newId" from {moves}
            where "person"."personGroupId" = "move"."oldId" and "person"."ownerId" = $2::uuid"#
        ),
        format!(
            r#"update "asset_face" set "personGroupId" = "move"."newId" from {moves}
            where "asset_face"."personGroupId" = "move"."oldId" and "asset_face"."ownerId" = $2::uuid"#
        ),
        // upstream leaves synced clients with the person under its old id, the audit row drops it.
        format!(
            r#"insert into "person_audit" ("personGroupId", "ownerId") select "move"."oldId", $2::uuid from {moves}"#
        ),
        format!(
            r#"update "face_person_verdict" set "personGroupId" = "move"."newId" from {moves}, "asset_face"
            where "face_person_verdict"."personGroupId" = "move"."oldId" and "asset_face"."id" = "face_person_verdict"."assetFaceId"
              and "asset_face"."ownerId" = $2::uuid"#
        ),
        format!(
            r#"update "face_repair_decline" set "suspectedOwnerId" = "move"."newId" from {moves}, "asset_face"
            where "face_repair_decline"."suspectedOwnerId" = "move"."oldId" and "asset_face"."id" = "face_repair_decline"."assetFaceId"
              and "asset_face"."ownerId" = $2::uuid"#
        ),
    ];
    for statement in statements {
        let mut sql = Sql::default();
        sql.param(cluster);
        sql.param(user);
        sql.uuids(&old);
        sql.uuids(&new);
        sql.push(&statement);
        sql.try_execute(tx).await.map_err(ApiError::internal)?;
    }
    Ok(())
}
