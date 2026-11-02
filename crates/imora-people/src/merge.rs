//! merging people: upstream's `mergePeople` on person groups, then gallery's identities of the merged groups
//! merged too, so a face's identity stays its group's. gallery's own merge across owners is gone, as its
//! design for adopting upstream's person groups decides.

use std::collections::{HashMap, HashSet};

use axum::http::StatusCode;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{edit, uuid_of};
use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    jobs::{JobItem, Jobs},
    person_sidecar,
};

/// `MergePersonDto`.
pub struct MergePerson {
    pub ids: Vec<Uuid>,
}

impl Dto for MergePerson {
    fn validate(v: &mut Validator) -> Self {
        let ids = v.uuid_list("ids", false).unwrap_or_default();
        v.refine_max_items("ids", 20);
        v.optional_bool("confirmCrossOwner");
        Self { ids }
    }
}

/// `ScopedPersonProfileRefDto`.
pub struct ProfileRef {
    kind: String,
    id: Uuid,
    space_id: Option<Uuid>,
}

fn profile_ref(v: &mut Validator) -> ProfileRef {
    let kind = v.enum_value("type", &["person", "space-person"]);
    let id = v.uuid("id");
    let space_id = v.optional_uuid("spaceId");
    if !v.has_aborting_issue() && kind == "space-person" && space_id.is_none() && v.raw("spaceId").is_none() {
        v.refine("spaceId", false, "spaceId is required for space-person refs");
    }
    ProfileRef { kind, id, space_id }
}

/// `MergeScopedPeopleDto`.
pub struct MergeScoped {
    target: ProfileRef,
    sources: Vec<ProfileRef>,
}

impl Dto for MergeScoped {
    fn validate(v: &mut Validator) -> Self {
        let target = v.object("target", profile_ref);
        let sources = v.object_list("sources", false, 1, profile_ref).unwrap_or_default();
        v.refine_max_items("sources", 20);
        v.optional_bool("confirmCrossOwner");
        Self { target: target.unwrap_or(ProfileRef { kind: String::new(), id: Uuid::nil(), space_id: None }), sources }
    }
}

/// `DetachScopedPersonDto`.
pub struct Detach {
    profile: ProfileRef,
}

impl Dto for Detach {
    fn validate(v: &mut Validator) -> Self {
        let profile = v.object("profile", profile_ref);
        Self { profile: profile.unwrap_or(ProfileRef { kind: String::new(), id: Uuid::nil(), space_id: None }) }
    }
}

/// a lock merges and recognition take on the people they change, so they never interleave.
async fn advisory_lock(tx: &mut dyn imora_core::db::Executor, identity: Option<Uuid>) -> ApiResult<()> {
    let mut sql = Sql::default();
    match identity {
        None => sql.push("select pg_advisory_xact_lock(hashtext('identity-merge-propagation'))::text"),
        Some(id) => {
            let id = sql.param(id);
            sql.push(&format!(
                "select pg_advisory_xact_lock(hashtext('identity-merge-propagation'), hashtext({id}))::text"
            ))
        }
    };
    sql.try_execute(tx).await.map_err(ApiError::internal)?;
    Ok(())
}

/// runs `statement` with `$S` and `$T` bound to the source and target people.
async fn execute(tx: &mut dyn imora_core::db::Executor, statement: &str, source: Uuid, target: Uuid) -> ApiResult<()> {
    let mut sql = Sql::default();
    let (s, t) = (sql.param(source), sql.param(target));
    sql.push(&statement.replace("$S", &s).replace("$T", &t));
    sql.try_execute(tx).await.map_err(ApiError::internal)?;
    Ok(())
}

/// `retargetDeclinePersonId`: a cleanup mute follows the survivor, merged with its own.
async fn retarget_declines(tx: &mut dyn imora_core::db::Executor, source: Uuid, survivor: Uuid) -> ApiResult<()> {
    let mut sql = Sql::default();
    let ids = sql.uuids(&[source, survivor]);
    sql.push(&format!(
        r#"select json_build_object('id', "id", 'personGroupId', "personGroupId", 'suspectedOwnerIds', "suspectedOwnerIds")::text
        from "face_repair_decline" where "type" = 'person' and "personGroupId" = any({ids})"#
    ));
    let rows = sql.json_rows(tx).await?;
    let Some(from) = rows.iter().find(|r| uuid_of(&r["personGroupId"]) == Some(source)) else {
        return Ok(());
    };
    let from_id = from["id"].as_str().unwrap_or_default().to_string();
    match rows.iter().find(|r| uuid_of(&r["personGroupId"]) == Some(survivor)) {
        None => {
            let mut sql = Sql::default();
            let (group, id) = (sql.param(survivor), sql.param(&from_id));
            sql.push(&format!(
                r#"update "face_repair_decline" set "personGroupId" = {group}::uuid where "id" = {id}::uuid"#
            ));
            sql.try_execute(tx).await.map_err(ApiError::internal)?;
        }
        Some(kept) => {
            let mut owners: Vec<String> = Vec::new();
            for row in [kept, from] {
                for owner in row["suspectedOwnerIds"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    if !owners.iter().any(|o| o == owner) {
                        owners.push(owner.to_string());
                    }
                }
            }
            let mut sql = Sql::default();
            let (list, id) = (sql.param(json!(owners)), sql.param(kept["id"].as_str().unwrap_or_default()));
            sql.push(&format!(
                r#"update "face_repair_decline" set "suspectedOwnerIds" = {list}::jsonb where "id" = {id}::uuid"#
            ));
            sql.try_execute(tx).await.map_err(ApiError::internal)?;
            let mut sql = Sql::default();
            let id = sql.param(&from_id);
            sql.push(&format!(r#"delete from "face_repair_decline" where "id" = {id}::uuid"#));
            sql.try_execute(tx).await.map_err(ApiError::internal)?;
        }
    }
    Ok(())
}

/// `linkPersonFaces` for the human merge: every live face of the person joins the identity and
/// keeps its source.
async fn link_person_faces(tx: &mut dyn imora_core::db::Executor, person: Uuid, identity: Uuid) -> ApiResult<()> {
    let mut sql = Sql::default();
    let (identity_param, person) = (sql.param(identity), sql.param(person));
    sql.push(&format!(
        r#"insert into "face_identity_face" ("assetFaceId", "identityId", "source", "confidence")
        select "asset_face"."id" as "assetFaceId", {identity_param}::uuid as "identityId", 'manual' as "source", null as "confidence"
        from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId"
        left join "face_identity_face" on "face_identity_face"."assetFaceId" = "asset_face"."id"
        where "asset_face"."personGroupId" = {person}::uuid and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true
          and "asset"."deletedAt" is null
          and ("face_identity_face"."identityId" is null or "face_identity_face"."identityId" != {identity_param}::uuid)
        on conflict ("assetFaceId") do update set "identityId" = {identity_param}::uuid, "confidence" = null"#
    ));
    sql.try_execute(tx).await.map_err(ApiError::internal)?;
    Ok(())
}

/// `mergeIdentities` for a human merge: every group and face on the sources moves to the target identity, an
/// owner may hold several people on it. it may mix types and the target's wins.
async fn merge_identities(tx: &mut dyn imora_core::db::Executor, target: Uuid, sources: &[Uuid]) -> ApiResult<()> {
    let sources: Vec<Uuid> = sources.iter().copied().filter(|id| *id != target).collect();
    if sources.is_empty() {
        return Ok(());
    }
    let mut sql = Sql::default();
    let id = sql.param(target);
    sql.push(&format!(r#"select "type" from "face_identity" where "id" = {id}::uuid"#));
    let kind = sql.text(tx).await?.ok_or_else(|| ApiError::internal("Target face identity not found"))?;

    let mut sql = Sql::default();
    let mut all = sources.clone();
    all.push(target);
    let list = sql.uuids(&all);
    sql.push(&person_sidecar::clear_orphan_identities(&list));
    sql.try_execute(tx).await.map_err(ApiError::internal)?;
    for table in ["face_identity_face", "person_identity", "shared_space_person", "face_person_verdict"] {
        let mut sql = Sql::default();
        let (id, list) = (sql.param(target), sql.uuids(&sources));
        sql.push(&format!(r#"update "{table}" set "identityId" = {id}::uuid where "identityId" = any({list})"#));
        sql.try_execute(tx).await.map_err(ApiError::internal)?;
        if table == "shared_space_person" {
            // a person's type is its `person_pet` row, the retyped people are touched so sync delivers them again.
            let mut sql = Sql::default();
            let id = sql.param(target);
            let retype = if kind == "pet" {
                format!(
                    r#"insert into "person_pet" ("personGroupId") select "person_identity"."personGroupId" from "person_identity"
                    inner join "person" on "person"."personGroupId" = "person_identity"."personGroupId"
                    where "person_identity"."identityId" = {id}::uuid on conflict do nothing returning "personGroupId""#
                )
            } else {
                format!(
                    r#"delete from "person_pet" where "personGroupId" in (select "personGroupId" from "person_identity"
                    where "identityId" = {id}::uuid) returning "personGroupId""#
                )
            };
            sql.push(&format!(
                r#"with "retyped" as ({retype})
                update "person" set "name" = "person"."name" where "personGroupId" in (select "personGroupId" from "retyped")"#
            ));
            sql.try_execute(tx).await.map_err(ApiError::internal)?;
            let mut sql = Sql::default();
            let (kind_param, id) = (sql.param(&kind), sql.param(target));
            sql.push(&format!(
                r#"update "shared_space_person" set "type" = {kind_param} where "identityId" = {id}::uuid and "type" != {kind_param}"#
            ));
            sql.try_execute(tx).await.map_err(ApiError::internal)?;
        }
    }

    let mut sql = Sql::default();
    let list = sql.uuids(&sources);
    sql.push(&format!(
        r#"delete from "face_identity" where "id" in (select "face_identity"."id" from "face_identity"
          left join "person_identity" on "person_identity"."identityId" = "face_identity"."id"
          left join "person" on "person"."personGroupId" = "person_identity"."personGroupId"
          left join "shared_space_person" on "shared_space_person"."identityId" = "face_identity"."id"
          left join "face_identity_face" on "face_identity_face"."identityId" = "face_identity"."id"
          where "face_identity"."id" = any({list}) and "person"."personGroupId" is null
            and "shared_space_person"."id" is null and "face_identity_face"."assetFaceId" is null)"#
    ));
    sql.try_execute(tx).await.map_err(ApiError::internal)?;
    Ok(())
}

/// one owner's person in a group being merged.
#[derive(Clone)]
struct Row {
    owner: Uuid,
    group: Uuid,
    name: String,
    birth_date: Option<String>,
    face: Option<Uuid>,
    thumbnail: String,
}

/// what a merge queues once it committed.
#[derive(Default)]
struct FollowUps {
    identity: Option<Uuid>,
    thumbnails: Vec<String>,
    feature_faces: Vec<JobItem>,
}

/// the rows of the groups, locked in a fixed order.
async fn lock_rows(tx: &mut dyn imora_core::db::Executor, groups: &[Uuid]) -> ApiResult<Vec<Row>> {
    let mut sql = Sql::default();
    let list = sql.uuids(groups);
    sql.push(&format!(
        r#"select json_build_object('owner', "ownerId", 'group', "personGroupId", 'name', "name",
          'birthDate', to_char("birthDate", 'YYYY-MM-DD'), 'face', "faceAssetId", 'thumbnail', "thumbnailPath")::text
        from "person" where "personGroupId" = any({list}) order by "personGroupId", "ownerId" for update"#
    ));
    Ok(sql
        .json_rows(tx)
        .await?
        .iter()
        .filter_map(|row| {
            Some(Row {
                owner: uuid_of(&row["owner"])?,
                group: uuid_of(&row["group"])?,
                name: row["name"].as_str().unwrap_or_default().to_string(),
                birth_date: row["birthDate"].as_str().map(str::to_string),
                face: uuid_of(&row["face"]),
                thumbnail: row["thumbnail"].as_str().unwrap_or_default().to_string(),
            })
        })
        .collect())
}

/// runs `statement` with `$S`, `$T` and `$O` bound to the source group, the target group and the owner.
async fn execute_for(
    tx: &mut dyn imora_core::db::Executor,
    statement: &str,
    source: Uuid,
    target: Uuid,
    owner: Uuid,
) -> ApiResult<()> {
    let mut sql = Sql::default();
    let (s, t, o) = (sql.param(source), sql.param(target), sql.param(owner));
    sql.push(&statement.replace("$S", &s).replace("$T", &t).replace("$O", &o));
    sql.try_execute(tx).await.map_err(ApiError::internal)?;
    Ok(())
}

/// the owner's faces of the source group move to the target group, with their face review verdicts and
/// declines. a human negative on the source outranks a pending suggestion on the target.
async fn move_faces(tx: &mut dyn imora_core::db::Executor, source: Uuid, target: Uuid, owner: Uuid) -> ApiResult<()> {
    let statements = [
        r#"update "face_person_verdict" as "survivor" set "status" = src."status", "source" = src."source",
          "actorId" = src."actorId", "identityId" = coalesce(survivor."identityId", src."identityId"), "distance" = null,
          "updatedAt" = now()
        from "face_person_verdict" as "src", "asset_face"
        where "src"."assetFaceId" = "survivor"."assetFaceId" and "survivor"."personGroupId" = $T::uuid
          and "survivor"."status" = 'pending' and "src"."personGroupId" = $S::uuid and "src"."status" in ('rejected', 'ignored')
          and "asset_face"."id" = "src"."assetFaceId" and "asset_face"."ownerId" = $O::uuid"#,
        r#"delete from "face_person_verdict" using "asset_face" where "face_person_verdict"."personGroupId" = $S::uuid
          and "asset_face"."id" = "face_person_verdict"."assetFaceId" and "asset_face"."ownerId" = $O::uuid
          and "face_person_verdict"."assetFaceId" in (select "survivor"."assetFaceId" from "face_person_verdict" as "survivor"
            where "survivor"."personGroupId" = $T::uuid)"#,
        r#"update "face_person_verdict" set "personGroupId" = $T::uuid from "asset_face"
          where "face_person_verdict"."personGroupId" = $S::uuid and "asset_face"."id" = "face_person_verdict"."assetFaceId"
            and "asset_face"."ownerId" = $O::uuid"#,
        r#"delete from "face_repair_decline" using "asset_face" where "face_repair_decline"."suspectedOwnerId" = $S::uuid
          and "asset_face"."id" = "face_repair_decline"."assetFaceId" and "asset_face"."ownerId" = $O::uuid
          and exists (select from "face_repair_decline" as "kept" where "kept"."suspectedOwnerId" = $T::uuid
            and "kept"."assetFaceId" = "face_repair_decline"."assetFaceId")"#,
        r#"update "face_repair_decline" set "suspectedOwnerId" = $T::uuid from "asset_face"
          where "face_repair_decline"."suspectedOwnerId" = $S::uuid and "asset_face"."id" = "face_repair_decline"."assetFaceId"
            and "asset_face"."ownerId" = $O::uuid"#,
        r#"update "asset_face" set "personGroupId" = $T::uuid where "personGroupId" = $S::uuid and "ownerId" = $O::uuid"#,
    ];
    for statement in statements {
        execute_for(tx, statement, source, target, owner).await?;
    }
    Ok(())
}

/// a source group left without people goes like upstream's `deleteEmptyGroups`, its faces of owners without a
/// person unassigned. its group level fork rows go to the target first: the species when the target is a pet
/// without one, the person cleanup mutes, and verdicts on faces of owners not in the merge.
async fn retire_group(tx: &mut dyn imora_core::db::Executor, source: Uuid, target: Uuid) -> ApiResult<()> {
    let mut sql = Sql::default();
    let id = sql.param(source);
    sql.push(&format!(r#"select "ownerId" from "person" where "personGroupId" = {id}::uuid limit 1"#));
    if !sql.uuids_column(tx).await?.is_empty() {
        return Ok(());
    }
    execute(
        tx,
        r#"update "person_pet" set "species" = (select "species" from "person_pet" as "source" where "source"."personGroupId" = $S::uuid)
          where "personGroupId" = $T::uuid and "species" is null"#,
        source,
        target,
    )
    .await?;
    execute(
        tx,
        r#"delete from "face_person_verdict" where "personGroupId" = $S::uuid and "assetFaceId" in
          (select "survivor"."assetFaceId" from "face_person_verdict" as "survivor" where "survivor"."personGroupId" = $T::uuid)"#,
        source,
        target,
    )
    .await?;
    execute(
        tx,
        r#"update "face_person_verdict" set "personGroupId" = $T::uuid where "personGroupId" = $S::uuid"#,
        source,
        target,
    )
    .await?;
    retarget_declines(tx, source, target).await?;
    execute(
        tx,
        r#"delete from "person_group" where "id" = $S::uuid and not exists
          (select "person"."personGroupId" from "person" where "person"."personGroupId" = "person_group"."id")"#,
        source,
        target,
    )
    .await
}

/// upstream's `mergePeople` in one transaction: `target` takes `sources`, owner by owner. the actor's rows always
/// merge. another owner with no person in the target group has theirs moved there, one with both keeps the
/// target, fills its blank name and birth date from the source and takes its faces, unless both have a name or
/// both a birth date, then their two people stay apart. the identities of the groups merge into the target's.
/// returns the sources merged for the actor.
async fn merge_groups(
    tx: &mut dyn imora_core::db::Executor,
    actor: Uuid,
    target: Uuid,
    sources: &[Uuid],
) -> ApiResult<(HashSet<Uuid>, FollowUps)> {
    advisory_lock(tx, None).await?;
    let mut groups = vec![target];
    groups.extend(sources);
    let mut identities = Vec::new();
    for group in &groups {
        identities.push(edit::ensure_identity(tx, *group).await?);
    }
    let rows = lock_rows(tx, &groups).await?;
    let mut owners = vec![actor];
    for row in &rows {
        if !owners.contains(&row.owner) {
            owners.push(row.owner);
        }
    }
    let mut targets: HashMap<Uuid, Row> =
        rows.iter().filter(|row| row.group == target).map(|row| (row.owner, row.clone())).collect();
    let mut merged = HashSet::new();
    let mut follow_ups = FollowUps { identity: Some(identities[0]), ..Default::default() };

    for source in sources {
        for owner in &owners {
            let Some(from) = rows.iter().find(|row| row.group == *source && row.owner == *owner) else { continue };
            let into = targets.get(owner).cloned();
            if *owner != actor
                && let Some(into) = &into
                && ((!into.name.is_empty() && !from.name.is_empty())
                    || (into.birth_date.is_some() && from.birth_date.is_some()))
            {
                continue;
            }
            let Some(into) = into else {
                // `updateGroupId`: the owner's person and faces move into the target group as they are.
                move_faces(tx, *source, target, *owner).await?;
                execute_for(
                    tx,
                    r#"update "person" set "personGroupId" = $T::uuid where "personGroupId" = $S::uuid and "ownerId" = $O::uuid"#,
                    *source,
                    target,
                    *owner,
                )
                .await?;
                targets.insert(*owner, Row { group: target, ..from.clone() });
                continue;
            };
            let mut sql = Sql::default();
            let mut sets = vec![r#""name" = "person"."name""#.to_string()];
            let mut filled = into.clone();
            if into.name.is_empty() && !from.name.is_empty() {
                sets.push(format!(r#""name" = {}"#, sql.param(&from.name)));
                filled.name = from.name.clone();
            }
            if into.birth_date.is_none()
                && let Some(date) = &from.birth_date
            {
                sets.push(format!(r#""birthDate" = {}::date"#, sql.param(date)));
                filled.birth_date = Some(date.clone());
            }
            let (group, owner_param) = (sql.param(target), sql.param(owner));
            sql.push(&format!(
                r#"update "person" set {} where "personGroupId" = {group}::uuid and "ownerId" = {owner_param}::uuid"#,
                sets.join(", ")
            ));
            sql.try_execute(tx).await.map_err(ApiError::internal)?;
            targets.insert(*owner, filled);
            move_faces(tx, *source, target, *owner).await?;
            execute_for(
                tx,
                r#"delete from "person" where "personGroupId" = $S::uuid and "ownerId" = $O::uuid"#,
                *source,
                target,
                *owner,
            )
            .await?;
            if !from.thumbnail.is_empty() {
                follow_ups.thumbnails.push(from.thumbnail.clone());
            }
            if into.face.is_none() {
                follow_ups.feature_faces.extend(edit::new_feature_photo(tx, &[(json!(owner), target)]).await?);
            }
            if *owner == actor {
                merged.insert(*source);
            }
        }
        retire_group(tx, *source, target).await?;
    }
    for identity in identities.iter().skip(1) {
        advisory_lock(tx, Some(*identity)).await?;
    }
    merge_identities(tx, identities[0], &identities[1..]).await?;
    link_person_faces(tx, target, identities[0]).await?;
    Ok((merged, follow_ups))
}

/// queued once the merge committed, so a failure is only logged.
async fn queue_follow_ups(jobs: &Jobs, follow_ups: FollowUps) {
    let mut items = Vec::new();
    if let Some(identity) = follow_ups.identity {
        items.push(JobItem::new("SharedSpacePersonMetadataBackfill", json!({ "identityId": identity })));
    }
    let mut seen = HashSet::new();
    items.extend(follow_ups.feature_faces);
    items.retain(|item| seen.insert(format!("{}:{}", item.name, item.data)));
    let mut files: Vec<String> = Vec::new();
    for file in follow_ups.thumbnails {
        if !files.contains(&file) {
            files.push(file);
        }
    }
    if !files.is_empty() {
        items.push(JobItem::new("FileDelete", json!({ "files": files })));
    }
    for item in items {
        if let Err(error) = jobs.queue(item).await {
            tracing::error!("Failed to queue merge follow-up jobs: {error}");
            return;
        }
    }
}

/// `PersonService.mergePeople`, `POST /people/merge`: the first id survives. the caller needs a person of their own
/// in every group, in the admin role when it is another owner's.
pub async fn merge(db: &mut imora_core::db::Db, jobs: &Jobs, auth: &AuthContext, dto: MergePerson) -> ApiResult<Value> {
    if dto.ids.len() < 2 {
        return Err(ApiError::bad_request("At least two people are required for merging"));
    }
    if dto.ids.iter().collect::<HashSet<_>>().len() != dto.ids.len() {
        return Err(ApiError::bad_request("Cannot merge a person into themselves"));
    }
    let me = auth.user.id;
    let people: Vec<(Uuid, Uuid)> = dto.ids.iter().map(|id| (*id, me)).collect();
    let allowed: HashSet<Uuid> =
        access::check_person(db, me, Permission::PersonMerge, &people).await?.into_iter().map(|(id, _)| id).collect();
    let mut results: Vec<(Uuid, Value)> = dto
        .ids
        .iter()
        .map(|id| {
            let error = if allowed.contains(id) { "not_found" } else { "no_permission" };
            (*id, json!({ "id": id, "success": false, "error": error }))
        })
        .collect();
    let ordered: Vec<Uuid> = dto.ids.iter().copied().filter(|id| allowed.contains(id)).collect();
    if let Some((target, sources)) = ordered.split_first() {
        let mut tx = db.transaction().await?;
        let (merged, follow_ups) = merge_groups(&mut tx, me, *target, sources).await?;
        tx.commit().await?;
        queue_follow_ups(jobs, follow_ups).await;
        for (id, result) in results.iter_mut() {
            if *id == *target || merged.contains(id) {
                *result = json!({ "id": id, "success": true });
            }
        }
    }
    Ok(Value::Array(results.into_iter().map(|(_, result)| result).collect()))
}

/// the legacy `POST /people/:id/merge`, upstream's `mergePeople` with the path id first.
pub async fn merge_into(
    db: &mut imora_core::db::Db,
    jobs: &Jobs,
    auth: &AuthContext,
    id: Uuid,
    dto: MergePerson,
) -> ApiResult<Value> {
    let mut ids = vec![id];
    ids.extend(dto.ids);
    merge(db, jobs, auth, MergePerson { ids }).await
}

/// `mergeScopedProfiles`, `POST /people/same-person`: the caller's people merge like `mergePeople` does.
pub async fn merge_scoped(
    db: &mut imora_core::db::Db,
    jobs: &Jobs,
    auth: &AuthContext,
    dto: MergeScoped,
) -> ApiResult<()> {
    let actor = auth.user.id;
    let refs: Vec<&ProfileRef> = std::iter::once(&dto.target).chain(dto.sources.iter()).collect();
    if refs.iter().any(|r| r.kind == "space-person") {
        if imora_core::spaces::has_space_membership(db, actor).await? {
            return Err(ApiError::unsupported("merging people of shared spaces"));
        }
        return Err(not_accessible());
    }
    let mut ids: Vec<Uuid> = Vec::new();
    for profile in &refs {
        if !ids.contains(&profile.id) {
            ids.push(profile.id);
        }
    }
    let people: Vec<(Uuid, Uuid)> = ids.iter().map(|id| (*id, actor)).collect();
    if access::check_person(db, actor, Permission::PersonMerge, &people).await?.len() != ids.len() {
        return Err(not_accessible());
    }
    let Some((target, sources)) = ids.split_first() else { return Ok(()) };
    if sources.is_empty() {
        return Ok(());
    }
    let mut tx = db.transaction().await?;
    let (_, follow_ups) = merge_groups(&mut tx, actor, *target, sources).await?;
    tx.commit().await?;
    queue_follow_ups(jobs, follow_ups).await;
    Ok(())
}

fn not_accessible() -> ApiError {
    ApiError::with_body(
        StatusCode::BAD_REQUEST,
        json!({ "code": "merge_not_accessible", "message": "One or more people were not found or are not accessible" }),
    )
}

/// `detachScopedPerson`: the person leaves its identity for a fresh one. a person other owners share a group with
/// moves out of it first, the group's identity is theirs too.
pub async fn detach(db: &mut imora_core::db::Db, jobs: &Jobs, auth: &AuthContext, dto: Detach) -> ApiResult<()> {
    let actor = auth.user.id;
    let not_found = || ApiError::bad_request("Person was not found or is not accessible");
    if dto.profile.kind == "space-person" {
        if dto.profile.space_id.is_some() && imora_core::spaces::has_space_membership(db, actor).await? {
            return Err(ApiError::unsupported("separating people of shared spaces"));
        }
        return Err(not_found());
    }

    // `resolveRepairProfile`.
    let mut sql = Sql::default();
    let (id, user) = (sql.param(dto.profile.id), sql.param(actor));
    sql.push(&format!(
        r#"select json_build_object('identityId', "person_identity"."identityId", 'representativeFaceId', "person"."faceAssetId",
          'identityType', "face_identity"."type")::text
        from "person"
        inner join "person_identity" on "person_identity"."personGroupId" = "person"."personGroupId"
        inner join "face_identity" on "face_identity"."id" = "person_identity"."identityId"
        where "person"."personGroupId" = {id}::uuid and "person"."ownerId" = {user}::uuid"#
    ));
    let profile = sql.json_row(db).await?.filter(|p| !p["identityId"].is_null()).ok_or_else(not_found)?;

    // `areProfileBackingFacesRepairable`.
    let faces = face_ids(db, dto.profile.id).await?;
    if !faces.is_empty() {
        let mut sql = Sql::default();
        let (list, id, user) = (sql.uuids(&faces), sql.param(dto.profile.id), sql.param(actor));
        sql.push(&format!(
            r#"select "asset_face"."id" from "asset_face" inner join "person" on "person"."personGroupId" = "asset_face"."personGroupId"
            where "asset_face"."id" = any({list}) and "person"."personGroupId" != {id}::uuid and "person"."ownerId" != {user}::uuid limit 1"#
        ));
        let foreign = !sql.uuids_column(db).await?.is_empty();
        let mut sql = Sql::default();
        let (list, user) = (sql.uuids(&faces), sql.param(actor));
        sql.push(&format!(
            r#"select coalesce("shared_space_member"."role", '') from "shared_space_person_face"
            inner join "shared_space_person" on "shared_space_person"."id" = "shared_space_person_face"."personId"
            left join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_person"."spaceId"
              and "shared_space_member"."userId" = {user}::uuid
            where "shared_space_person_face"."assetFaceId" = any({list})"#
        ));
        let roles = sql.text_rows(db).await?;
        let unrepairable =
            roles.iter().any(|r| !matches!(r.first().cloned().flatten().as_deref(), Some("owner" | "editor")));
        if foreign || unrepairable {
            return Err(ApiError::forbidden("Cannot detach a profile whose faces also back inaccessible profiles"));
        }
    }

    // `detachScopedProfile`.
    let old_identity = uuid_of(&profile["identityId"]).unwrap_or_default();
    let representative = uuid_of(&profile["representativeFaceId"]);
    let mut tx = db.transaction().await?;
    let mut sql = Sql::default();
    let kind = sql.param(profile["identityType"].as_str().unwrap_or("person"));
    let face = match representative {
        Some(face) => format!("{}::uuid", sql.param(face)),
        None => "null".into(),
    };
    sql.push(&format!(
        r#"insert into "face_identity" ("type", "representativeFaceId") values ({kind}, {face}) returning "id""#
    ));
    let identity =
        sql.uuids_column(&mut tx).await?.into_iter().next().ok_or_else(|| ApiError::internal("no result"))?;
    let group = own_group(&mut tx, actor, dto.profile.id).await?;
    let mut sql = Sql::default();
    let (identity_param, id) = (sql.param(identity), sql.param(group));
    sql.push(&person_sidecar::set_identity(&format!("{id}::uuid"), Some(&format!("{identity_param}::uuid"))));
    sql.try_execute(&mut tx).await.map_err(ApiError::internal)?;

    let faces = face_ids(&mut tx, group).await?;
    if !faces.is_empty() {
        let mut sql = Sql::default();
        let (identity_param, list) = (sql.param(identity), sql.uuids(&faces));
        sql.push(&format!(
            r#"update "face_identity_face" set "identityId" = {identity_param}::uuid where "assetFaceId" = any({list})"#
        ));
        sql.try_execute(&mut tx).await.map_err(ApiError::internal)?;
        if let Some(face) = representative.filter(|f| faces.contains(f)) {
            let mut sql = Sql::default();
            let old = sql.param(old_identity);
            sql.push(&format!(
                r#"select "assetFaceId" from "face_identity_face" where "identityId" = {old}::uuid order by "updatedAt" desc"#
            ));
            let replacement = sql.uuids_column(&mut tx).await?.into_iter().next();
            let _ = face;
            let mut sql = Sql::default();
            let value = match replacement {
                Some(r) => format!("{}::uuid", sql.param(r)),
                None => "null".into(),
            };
            let old = sql.param(old_identity);
            sql.push(&format!(
                r#"update "face_identity" set "representativeFaceId" = {value} where "id" = {old}::uuid"#
            ));
            sql.try_execute(&mut tx).await.map_err(ApiError::internal)?;
        }
    }
    tx.commit().await?;
    edit::queue(jobs, vec![JobItem::new("SharedSpacePersonMetadataBackfill", json!({}))]).await
}

/// the group of the user's person when only they have one in it. other owners keep the group and its identity,
/// the user's person moves to a fresh group with the faces on the user's photos, like leaving a cluster group.
async fn own_group(tx: &mut dyn imora_core::db::Executor, user: Uuid, group: Uuid) -> ApiResult<Uuid> {
    let mut sql = Sql::default();
    let (id, owner) = (sql.param(group), sql.param(user));
    sql.push(&format!(
        r#"select "ownerId" from "person" where "personGroupId" = {id}::uuid and "ownerId" != {owner}::uuid limit 1"#
    ));
    if sql.uuids_column(tx).await?.is_empty() {
        return Ok(group);
    }
    let fresh = Uuid::new_v4();
    let statements = [
        r#"insert into "person_group" ("id", "clusterGroupId") select $T::uuid, "clusterGroupId" from "person_group" where "id" = $S::uuid"#,
        r#"insert into "person_pet" ("personGroupId", "species") select $T::uuid, "species" from "person_pet" where "personGroupId" = $S::uuid"#,
        r#"update "person" set "personGroupId" = $T::uuid where "personGroupId" = $S::uuid and "ownerId" = $O::uuid"#,
        r#"update "asset_face" set "personGroupId" = $T::uuid where "personGroupId" = $S::uuid and "ownerId" = $O::uuid"#,
        r#"insert into "person_audit" ("personGroupId", "ownerId") values ($S::uuid, $O::uuid)"#,
    ];
    for statement in statements {
        execute_for(tx, statement, group, fresh, user).await?;
    }
    Ok(fresh)
}

async fn face_ids(db: &mut dyn imora_core::db::Executor, person: Uuid) -> ApiResult<Vec<Uuid>> {
    let mut sql = Sql::default();
    let id = sql.param(person);
    sql.push(&format!(r#"select "id" from "asset_face" where "personGroupId" = {id}::uuid"#));
    sql.uuids_column(db).await
}
