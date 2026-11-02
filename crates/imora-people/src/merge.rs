//! merging people, gallery's `IdentityMergePropagationService` for people in personal libraries.
//!
//! a merge fans out to every profile on the merged identities. profiles of shared spaces and merges
//! that would collapse another user's people are not implemented and fail instead.

use std::collections::{BTreeMap, HashSet};

use axum::http::StatusCode;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{edit, find, uuid_of};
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

#[derive(Clone)]
struct Profile {
    id: Uuid,
    owner: Uuid,
    identity: Option<Uuid>,
    name: String,
    face_count: i64,
}

/// `getMergePropagationProfiles`, people only: a space profile on the identities is not implemented.
async fn profiles(
    tx: &mut dyn imora_core::db::Executor,
    people: Option<&[Uuid]>,
    identities: &[Uuid],
) -> ApiResult<Vec<Profile>> {
    let mut sql = Sql::default();
    let filter = match people {
        Some(ids) => format!(r#""person"."personGroupId" = any({})"#, sql.uuids(ids)),
        None => format!(r#""person_identity"."identityId" = any({})"#, sql.uuids(identities)),
    };
    sql.push(&format!(
        r#"select json_build_object('id', "person"."personGroupId", 'owner', "person"."ownerId", 'identity', "person_identity"."identityId",
          'name', "person"."name", 'faceCount', (select count(*)::int as "faceCount" from "asset_face"
            where "asset_face"."personGroupId" = "person"."personGroupId"))::text
        from "person" left join "person_identity" on "person_identity"."personGroupId" = "person"."personGroupId"
        where {filter}"#
    ));
    let rows = sql.json_rows(tx).await?;
    if people.is_none() {
        let mut sql = Sql::default();
        let ids = sql.uuids(identities);
        sql.push(&format!(r#"select "id" from "shared_space_person" where "identityId" = any({ids})"#));
        if !sql.uuids_column(tx).await?.is_empty() {
            return Err(ApiError::unsupported("merging people of shared spaces"));
        }
    }
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some(Profile {
                id: uuid_of(&row["id"])?,
                owner: uuid_of(&row["owner"])?,
                identity: uuid_of(&row["identity"]),
                name: row["name"].as_str().unwrap_or_default().to_string(),
                face_count: row["faceCount"].as_i64().unwrap_or(0),
            })
        })
        .collect())
}

/// `lockPeopleForMerge`.
async fn lock_people(tx: &mut dyn imora_core::db::Executor, ids: &[Uuid]) -> ApiResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut unique: Vec<Uuid> = ids.iter().copied().collect::<HashSet<_>>().into_iter().collect();
    unique.sort();
    let mut sql = Sql::default();
    let list = sql.uuids(&unique);
    sql.push(&format!(
        r#"select "personGroupId" from "person" where "personGroupId" = any({list}) order by "personGroupId" for update"#
    ));
    if sql.uuids_column(tx).await?.len() != unique.len() {
        return Err(ApiError::internal("Person profile not found"));
    }
    Ok(())
}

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

/// `sortMergeSources`: most faces, then named, then id.
fn sort_sources(profiles: &mut [Profile]) {
    profiles.sort_by(|a, b| {
        b.face_count
            .cmp(&a.face_count)
            .then((!b.name.trim().is_empty()).cmp(&!a.name.trim().is_empty()))
            .then(a.id.to_string().cmp(&b.id.to_string()))
    });
}

fn choose_survivor(profiles: &[Profile], target_identity: Uuid, initiating: Option<Uuid>) -> Profile {
    if let Some(found) = profiles.iter().find(|p| Some(p.id) == initiating) {
        return found.clone();
    }
    let mut on_target: Vec<Profile> =
        profiles.iter().filter(|p| p.identity == Some(target_identity)).cloned().collect();
    sort_sources(&mut on_target);
    if let Some(first) = on_target.into_iter().next() {
        return first;
    }
    let mut all = profiles.to_vec();
    sort_sources(&mut all);
    all.remove(0)
}

struct Plan {
    target_identity: Uuid,
    source_identities: Vec<Uuid>,
    merges: Vec<(Uuid, Vec<Uuid>)>,
    repoints: Vec<Uuid>,
}

/// `buildPlanFromOrigins`, grouped by owner with the survivor of the actor's scope pinned.
async fn build_plan(
    tx: &mut dyn imora_core::db::Executor,
    actor: Uuid,
    target: &Profile,
    sources: &[Profile],
) -> ApiResult<Plan> {
    let target_identity = target.identity.ok_or_else(|| ApiError::bad_request("Target person identity not found"))?;
    let mut source_identities: Vec<Uuid> = Vec::new();
    for identity in sources.iter().filter_map(|p| p.identity) {
        if identity != target_identity && !source_identities.contains(&identity) {
            source_identities.push(identity);
        }
    }
    let mut identities = vec![target_identity];
    identities.extend(&source_identities);
    let attached = profiles(tx, None, &identities).await?;

    let mut groups: BTreeMap<String, Vec<Profile>> = BTreeMap::new();
    for profile in attached {
        groups.entry(profile.owner.to_string()).or_default().push(profile);
    }
    let mut plan = Plan { target_identity, source_identities, merges: Vec::new(), repoints: Vec::new() };
    for (owner, group) in groups {
        let initiating = (owner == target.owner.to_string()).then_some(target.id);
        let survivor = choose_survivor(&group, target_identity, initiating);
        let mut rest: Vec<Profile> = group.into_iter().filter(|p| p.id != survivor.id).collect();
        sort_sources(&mut rest);
        if !rest.is_empty() {
            if owner != actor.to_string() {
                return Err(ApiError::unsupported("merges that combine another user's people"));
            }
            plan.merges.push((survivor.id, rest.iter().map(|p| p.id).collect()));
        } else if survivor.identity != Some(target_identity) {
            plan.repoints.push(survivor.id);
        }
    }
    Ok(plan)
}

/// `mergePersonProfile`: the source's faces and verdicts move to the target, blank fields are
/// filled in from the source, then the source is deleted with its empty group.
/// `mergePersonProfile`: whether the target needs a new feature face, and the source's thumbnail.
async fn merge_profile(
    tx: &mut dyn imora_core::db::Executor,
    source: Uuid,
    target: Uuid,
    identity: Uuid,
) -> ApiResult<(bool, Option<String>)> {
    let mut sql = Sql::default();
    let ids = sql.uuids(&[source, target]);
    sql.push(&format!(
        r#"select json_build_object('id', "personGroupId", 'name', "name", 'birthDate', to_char("birthDate", 'YYYY-MM-DD'),
          'color', "color", 'species', {}, 'faceAssetId', "faceAssetId", 'thumbnailPath', "thumbnailPath")::text
        from "person" where "personGroupId" = any({ids})"#,
        person_sidecar::species(r#""person""#)
    ));
    let rows = sql.json_rows(tx).await?;
    let row = |id: Uuid| rows.iter().find(|r| uuid_of(&r["id"]) == Some(id)).cloned();
    let (Some(target_row), Some(source_row)) = (row(target), row(source)) else {
        return Err(ApiError::internal("Person profile not found"));
    };
    let blank = |value: &Value| value.as_str().is_none_or(|s| s.trim().is_empty());

    let mut sql = Sql::default();
    let (group, identity) = (sql.param(target), sql.param(identity));
    sql.push(&person_sidecar::set_identity(&format!("{group}::uuid"), Some(&format!("{identity}::uuid"))));
    sql.try_execute(tx).await.map_err(ApiError::internal)?;

    let mut sql = Sql::default();
    // the survivor is always touched, as when its identity lived on the row.
    let mut sets = vec![r#""name" = "person"."name""#.to_string()];
    if blank(&target_row["name"]) && !blank(&source_row["name"]) {
        sets.push(format!(r#""name" = {}"#, sql.param(source_row["name"].as_str().unwrap_or_default())));
    }
    if target_row["birthDate"].is_null() && !source_row["birthDate"].is_null() {
        sets.push(format!(
            r#""birthDate" = {}::date"#,
            sql.param(source_row["birthDate"].as_str().unwrap_or_default())
        ));
    }
    if blank(&target_row["color"]) && !blank(&source_row["color"]) {
        sets.push(format!(r#""color" = {}"#, sql.param(source_row["color"].as_str().unwrap_or_default())));
    }
    let target_param = sql.param(target);
    sql.push(&format!(r#"update "person" set {} where "personGroupId" = {target_param}::uuid"#, sets.join(", ")));
    sql.try_execute(tx).await.map_err(ApiError::internal)?;

    // only lands when the survivor is a pet, its species lives on its `person_pet` row.
    if blank(&target_row["species"]) && !blank(&source_row["species"]) {
        let mut sql = Sql::default();
        let (species, group) = (sql.param(source_row["species"].as_str().unwrap_or_default()), sql.param(target));
        sql.push(&format!(r#"update "person_pet" set "species" = {species} where "personGroupId" = {group}::uuid"#));
        sql.try_execute(tx).await.map_err(ApiError::internal)?;
    }

    execute(
        tx,
        r#"update "asset_face" set "personGroupId" = $T::uuid where "personGroupId" = $S::uuid"#,
        source,
        target,
    )
    .await?;

    // `retargetVerdictPersonId`: a human negative outranks the survivor's pending suggestion.
    execute(
        tx,
        r#"update "face_person_verdict" as "survivor" set "status" = src."status", "source" = src."source",
          "actorId" = src."actorId", "identityId" = coalesce(survivor."identityId", src."identityId"), "distance" = null,
          "updatedAt" = now()
        from "face_person_verdict" as "src"
        where "src"."assetFaceId" = "survivor"."assetFaceId" and "survivor"."personGroupId" = $T::uuid
          and "survivor"."status" = 'pending' and "src"."personGroupId" = $S::uuid and "src"."status" in ('rejected', 'ignored')"#,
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

    let needs_repair = match uuid_of(&target_row["faceAssetId"]) {
        None => true,
        Some(face) => {
            let mut sql = Sql::default();
            let (face, person) = (sql.param(face), sql.param(target));
            sql.push(&format!(
                r#"select "asset_face"."id" from "asset_face" where "asset_face"."id" = {face}::uuid
                and "asset_face"."personGroupId" = {person}::uuid and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true"#
            ));
            sql.uuids_column(tx).await?.is_empty()
        }
    };

    let mut sql = Sql::default();
    let id = sql.param(source);
    sql.push(&format!(r#"delete from "person" where "personGroupId" = {id}::uuid returning "personGroupId""#));
    if sql.uuids_column(tx).await?.is_empty() {
        return Err(ApiError::internal("Person profile not found"));
    }
    execute(
        tx,
        r#"delete from "person_group" where "id" = $S::uuid and not exists
          (select "person"."personGroupId" from "person" where "person"."personGroupId" = "person_group"."id")"#,
        source,
        target,
    )
    .await?;
    let thumbnail = source_row["thumbnailPath"].as_str().filter(|path| !path.is_empty()).map(str::to_string);
    Ok((needs_repair, thumbnail))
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

/// `mergeIdentitiesAfterProfileResolution`, the human merge may mix types and the target's wins.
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
    let (id, list) = (sql.param(target), sql.uuids(&sources));
    sql.push(&format!(
        r#"select "source_person"."personGroupId" from "person" as "source_person"
        inner join "person_identity" as "source_identity" on "source_identity"."personGroupId" = "source_person"."personGroupId"
        inner join "person" as "target_person" on "target_person"."ownerId" = "source_person"."ownerId"
        inner join "person_identity" as "target_identity" on "target_identity"."personGroupId" = "target_person"."personGroupId"
          and "target_identity"."identityId" = {id}::uuid
        where "source_identity"."identityId" = any({list})"#
    ));
    if !sql.uuids_column(tx).await?.is_empty() {
        return Err(ApiError::internal("Cannot merge face identities with unresolved profile conflicts"));
    }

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

/// what a merge queues once it committed, `ExecutedPlanFollowUps`.
#[derive(Default)]
struct FollowUps {
    deleted_thumbnails: Vec<String>,
    feature_face_jobs: Vec<JobItem>,
}

/// locks the plan's identities and people, then merges, `executePlanInTransaction`.
async fn execute_plan(tx: &mut dyn imora_core::db::Executor, plan: &Plan) -> ApiResult<FollowUps> {
    let mut follow_ups = FollowUps::default();
    let mut identities: Vec<Uuid> = vec![plan.target_identity];
    identities.extend(&plan.source_identities);
    let mut unique: Vec<String> = identities.iter().map(Uuid::to_string).collect::<HashSet<_>>().into_iter().collect();
    unique.sort();
    for identity in unique {
        advisory_lock(tx, identity.parse().ok()).await?;
    }
    let mut people: Vec<Uuid> =
        plan.merges.iter().flat_map(|(t, s)| std::iter::once(*t).chain(s.iter().copied())).collect();
    people.extend(&plan.repoints);
    lock_people(tx, &people).await?;

    for (target, sources) in &plan.merges {
        let mut repair = false;
        for source in sources {
            let (needs_repair, thumbnail) = merge_profile(tx, *source, *target, plan.target_identity).await?;
            repair |= needs_repair;
            follow_ups.deleted_thumbnails.extend(thumbnail);
        }
        link_person_faces(tx, *target, plan.target_identity).await?;
        if repair && let Some(person) = find(tx, *target).await? {
            let jobs = edit::new_feature_photo(tx, &[(person["ownerId"].clone(), *target)]).await?;
            follow_ups.feature_face_jobs.extend(jobs);
        }
    }
    for person in &plan.repoints {
        let mut sql = Sql::default();
        let (identity, id) = (sql.param(plan.target_identity), sql.param(person));
        sql.push(&person_sidecar::set_identity(&format!("{id}::uuid"), Some(&format!("{identity}::uuid"))));
        sql.try_execute(tx).await.map_err(ApiError::internal)?;
    }
    merge_identities(tx, plan.target_identity, &plan.source_identities).await?;
    Ok(follow_ups)
}

/// `queueFollowUpsBestEffort`: the space metadata backfill, feature face thumbnails and the source
/// thumbnails' `FileDelete`, deduplicated. the merge already committed, so a failure is only logged.
async fn queue_follow_ups(jobs: &Jobs, plan: &Plan, follow_ups: FollowUps) {
    let mut items =
        vec![JobItem::new("SharedSpacePersonMetadataBackfill", json!({ "identityId": plan.target_identity }))];
    let mut seen = HashSet::new();
    items.extend(follow_ups.feature_face_jobs);
    items.retain(|item| seen.insert(format!("{}:{}", item.name, item.data)));
    let mut files: Vec<String> = Vec::new();
    for file in follow_ups.deleted_thumbnails {
        if !files.contains(&file) {
            files.push(file);
        }
    }
    if !files.is_empty() {
        items.push(JobItem::new("FileDelete", json!({ "files": files })));
    }
    for item in items {
        if let Err(error) = jobs.queue(item).await {
            tracing::error!("Failed to queue merge propagation follow-up jobs: {error}");
            return;
        }
    }
}

/// `mergePersonalPeople`, run in one transaction.
async fn merge_personal(
    db: &mut imora_core::db::Db,
    jobs: &Jobs,
    actor: Uuid,
    target: Uuid,
    sources: &[Uuid],
) -> ApiResult<()> {
    let mut tx = db.transaction().await?;
    advisory_lock(&mut tx, None).await?;
    let mut source_ids: Vec<Uuid> = Vec::new();
    for id in sources {
        if *id != target && !source_ids.contains(id) {
            source_ids.push(*id);
        }
    }
    let mut origin = vec![target];
    origin.extend(&source_ids);
    lock_people(&mut tx, &origin).await?;
    let found = profiles(&mut tx, Some(&origin), &[]).await?;
    let target_profile = found
        .iter()
        .find(|p| p.id == target && p.owner == actor)
        .cloned()
        .ok_or_else(|| ApiError::bad_request("Target person not found"))?;
    let mut source_profiles = Vec::new();
    for id in &source_ids {
        let profile = found
            .iter()
            .find(|p| p.id == *id && p.owner == target_profile.owner)
            .cloned()
            .ok_or_else(|| ApiError::bad_request("Source person not found"))?;
        source_profiles.push(profile);
    }
    let (target_profile, source_profiles) = ensure_identities(&mut tx, target_profile, source_profiles).await?;
    let plan = build_plan(&mut tx, actor, &target_profile, &source_profiles).await?;
    let follow_ups = execute_plan(&mut tx, &plan).await?;
    tx.commit().await?;
    queue_follow_ups(jobs, &plan, follow_ups).await;
    Ok(())
}

async fn ensure_identities(
    tx: &mut dyn imora_core::db::Executor,
    target: Profile,
    sources: Vec<Profile>,
) -> ApiResult<(Profile, Vec<Profile>)> {
    let target = Profile { identity: Some(edit::ensure_identity(tx, target.id).await?), ..target };
    let mut ensured = Vec::new();
    for source in sources {
        let identity = edit::ensure_identity(tx, source.id).await?;
        ensured.push(Profile { identity: Some(identity), ..source });
    }
    Ok((target, ensured))
}

/// `PersonService.mergePerson`, the legacy `POST /people/:id/merge`.
pub async fn merge_into(
    db: &mut imora_core::db::Db,
    jobs: &Jobs,
    auth: &AuthContext,
    id: Uuid,
    dto: MergePerson,
) -> ApiResult<Value> {
    if dto.ids.is_empty() {
        return Err(ApiError::bad_request("No people selected for merge"));
    }
    if dto.ids.contains(&id) {
        return Err(ApiError::bad_request("Cannot merge a person into themselves"));
    }
    access::require(db, auth, Permission::PersonUpdate, &[id]).await?;
    if find(db, id).await?.is_none() {
        return Err(ApiError::bad_request("Person not found"));
    }
    let allowed = access::check(db, auth, Permission::PersonMerge, &dto.ids.iter().copied().collect()).await?;
    let mut failures = Vec::new();
    for merge_id in &dto.ids {
        if !allowed.contains(merge_id) {
            failures.push(json!({ "id": merge_id, "success": false, "error": "no_permission" }));
            continue;
        }
        if find(db, *merge_id).await?.is_none() {
            failures.push(json!({ "id": merge_id, "success": false, "error": "not_found" }));
        }
    }
    if !failures.is_empty() {
        return Ok(Value::Array(failures));
    }
    merge_personal(db, jobs, auth.user.id, id, &dto.ids).await?;
    Ok(Value::Array(dto.ids.iter().map(|id| json!({ "id": id, "success": true })).collect()))
}

/// `PersonService.mergePeople`, the first id survives.
pub async fn merge(db: &mut imora_core::db::Db, jobs: &Jobs, auth: &AuthContext, dto: MergePerson) -> ApiResult<Value> {
    if dto.ids.len() < 2 {
        return Err(ApiError::bad_request("At least two people are required for merging"));
    }
    if dto.ids.iter().collect::<HashSet<_>>().len() != dto.ids.len() {
        return Err(ApiError::bad_request("Cannot merge a person into themselves"));
    }
    let (id, rest) = (dto.ids[0], dto.ids[1..].to_vec());
    merge_into(db, jobs, auth, id, MergePerson { ids: rest }).await
}

/// `mergeScopedProfiles`, `POST /people/same-person`.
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

    let mut tx = db.transaction().await?;
    advisory_lock(&mut tx, None).await?;
    let mut origins = Vec::new();
    for profile in &refs {
        let found = profiles(&mut tx, Some(&[profile.id]), &[]).await?;
        match found.into_iter().find(|p| p.owner == actor) {
            Some(found) => origins.push(found),
            None => return Err(not_accessible()),
        }
    }
    let target = origins.remove(0);
    let mut sources: Vec<Profile> = Vec::new();
    for origin in origins {
        if origin.id != target.id && !sources.iter().any(|s| s.id == origin.id) {
            sources.push(origin);
        }
    }
    let mut people = vec![target.id];
    people.extend(sources.iter().map(|s| s.id));
    lock_people(&mut tx, &people).await?;
    let (target, sources) = ensure_identities(&mut tx, target, sources).await?;
    let plan = build_plan(&mut tx, actor, &target, &sources).await?;
    let follow_ups = execute_plan(&mut tx, &plan).await?;
    tx.commit().await?;
    queue_follow_ups(jobs, &plan, follow_ups).await;
    Ok(())
}

fn not_accessible() -> ApiError {
    ApiError::with_body(
        StatusCode::BAD_REQUEST,
        json!({ "code": "merge_not_accessible", "message": "One or more people were not found or are not accessible" }),
    )
}

/// `detachScopedPerson`: the person leaves its identity for a fresh one.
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
    let mut sql = Sql::default();
    let (identity_param, id) = (sql.param(identity), sql.param(dto.profile.id));
    sql.push(&person_sidecar::set_identity(&format!("{id}::uuid"), Some(&format!("{identity_param}::uuid"))));
    sql.try_execute(&mut tx).await.map_err(ApiError::internal)?;

    let faces = face_ids(&mut tx, dto.profile.id).await?;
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

async fn face_ids(db: &mut dyn imora_core::db::Executor, person: Uuid) -> ApiResult<Vec<Uuid>> {
    let mut sql = Sql::default();
    let id = sql.param(person);
    sql.push(&format!(r#"select "id" from "asset_face" where "personGroupId" = {id}::uuid"#));
    sql.uuids_column(db).await
}
