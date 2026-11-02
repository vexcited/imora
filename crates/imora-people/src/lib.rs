//! people and faces, gallery's `PersonService` and the face identity reads behind its people page.
//!
//! gallery queues jobs after several of these writes (person thumbnails, space metadata backfills,
//! suggestion scans, file deletes), so these take the job queue and queue the same ones.

pub mod edit;
pub mod faces;
pub mod list;
pub mod merge;
pub mod suggestions;
pub mod thumbnail;

pub mod cluster_groups;
pub mod sharing;

pub mod face_repair;
use serde_json::Value;
use uuid::Uuid;

use imora_core::{
    asset_response::map_person,
    db::raw::{Sql, iso_sql},
    error::{ApiError, ApiResult},
    person_sidecar,
    spaces::has_space_membership,
};

/// a person row as json, with its dates written the way gallery's driver hands them over.
pub fn person_json(table: &str) -> String {
    person_json_with(table, "")
}

/// [`person_json`] with upstream's `withSharing` for the `viewer`, an sql expression.
pub fn person_json_shared(table: &str, viewer: &str) -> String {
    person_json_with(table, &format!(", {}", sharing::sharing_fields(table, viewer)))
}

fn person_json_with(table: &str, extra: &str) -> String {
    format!(
        r#"json_build_object('personGroupId', {t}."personGroupId", 'ownerId', {t}."ownerId", 'name', {t}.name,
          'birthDate', to_char({t}."birthDate", 'YYYY-MM-DD'), 'thumbnailPath', {t}."thumbnailPath",
          'isHidden', {t}."isHidden", 'isFavorite', {t}."isFavorite", 'color', {t}.color,
          'updatedAt', {updated}, 'type', {kind}, 'species', {species},
          'faceAssetId', {t}."faceAssetId", 'identityId', {identity}{extra})::text"#,
        t = table,
        updated = iso_sql(&format!(r#"{table}."updatedAt""#)),
        kind = person_sidecar::kind(table),
        species = person_sidecar::species(table),
        identity = person_sidecar::identity_id(table),
    )
}

/// `getByGroupId` with the sharing arrays, the viewer's own person.
pub async fn find_shared(db: &mut dyn imora_core::db::Executor, viewer: Uuid, id: Uuid) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let (viewer, id) = (sql.param(viewer), sql.param(id));
    sql.push(&format!(
        r#"select {} from "person" where "person"."personGroupId" = {id}::uuid and "person"."ownerId" = {viewer}::uuid"#,
        person_json_shared(r#""person""#, &viewer)
    ));
    sql.json_row(db).await
}

/// `getByGroupId`: the owner's person in the group. a group holds one person per owner who has it, its own
/// library's or one shared with them.
pub async fn find(db: &mut dyn imora_core::db::Executor, owner: Uuid, id: Uuid) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let (owner, id) = (sql.param(owner), sql.param(id));
    sql.push(&format!(
        r#"select {} from "person" where "person"."personGroupId" = {id}::uuid and "person"."ownerId" = {owner}::uuid"#,
        person_json(r#""person""#)
    ));
    sql.json_row(db).await
}

/// `findOrFail(..., 'Person')`.
pub async fn find_or_fail(db: &mut dyn imora_core::db::Executor, owner: Uuid, id: Uuid) -> ApiResult<Value> {
    find(db, owner, id).await?.ok_or_else(|| ApiError::bad_request("Person not found"))
}

pub fn uuid_of(value: &Value) -> Option<Uuid> {
    value.as_str().and_then(|s| s.parse().ok())
}

/// `mapPerson`.
pub fn map(person: &Value) -> Value {
    let mut mapped = map_person(person);
    sharing::map_sharing(&mut mapped);
    mapped
}

/// `accessibleTimelineAssetPredicate` for a viewer without timeline spaces, the only form imora answers.
pub fn own_asset(user: &str) -> String {
    format!(r#"asset."ownerId" = {user}::uuid"#)
}

/// the faces a viewer counts on people, upstream's `visibleFaces` on their own photos, their partners' and those
/// of albums shared with them. `user` is an sql expression.
pub fn visible_face(user: &str) -> String {
    format!(
        r#""asset_face"."deletedAt" is null and "asset_face"."isVisible" is true and "asset_face"."assetVisibility" = 'timeline'
        and "asset_face"."assetDeletedAt" is null and {}"#,
        viewer_face(user)
    )
}

/// a face on the viewer's photo, their partner's, or one of an album shared with them, by the face's owner.
pub fn viewer_face(user: &str) -> String {
    format!(
        r#"("asset_face"."ownerId" = {user}::uuid
          or "asset_face"."ownerId" in (select "partner"."sharedById" from "partner"
            inner join "user" on "user"."id" = "partner"."sharedById" and "user"."deletedAt" is null
            where "partner"."sharedWithId" = {user}::uuid)
          or exists (select 1 from "album_asset"
            inner join "album" on "album"."id" = "album_asset"."albumId" and "album"."deletedAt" is null
            inner join "album_user" on "album_user"."albumId" = "album"."id" and "album_user"."userId" = {user}::uuid
            where "album_asset"."assetId" = "asset_face"."assetId"))"#
    )
}

/// `resolveMinimumFaceCount`: the user's people preference, which defaults to three.
pub fn minimum_faces(user: &str) -> String {
    format!(
        r#"coalesce((select (value -> 'people' ->> 'minimumFaces')::int from user_metadata
          where "userId" = {user}::uuid and key = 'preferences'), 3)"#
    )
}

pub struct ResolvedTokens {
    pub person_ids: Vec<Uuid>,
    pub identity_ids: Vec<Uuid>,
    pub inaccessible: bool,
}

/// `resolveScopedPersonTokens` for the personal timeline: owned people resolve to their identity.
pub async fn resolve_person_tokens(
    db: &mut imora_core::db::Db,
    user: Uuid,
    tokens: &[String],
    with_shared_spaces: bool,
) -> ApiResult<ResolvedTokens> {
    let mut resolved = ResolvedTokens { person_ids: Vec::new(), identity_ids: Vec::new(), inaccessible: false };
    let mut own: Vec<Uuid> = Vec::new();
    let mut space_people = false;
    let mut seen = std::collections::HashSet::new();

    for token in tokens.iter().filter(|t| !t.is_empty()) {
        if !seen.insert(token.clone()) {
            continue;
        }
        if let Some(id) = token.strip_prefix("person:") {
            own.extend(id.parse::<Uuid>().ok());
        } else if token.starts_with("space-person:") {
            space_people = true;
        } else if let Ok(id) = token.parse::<Uuid>() {
            if with_shared_spaces {
                own.push(id);
            } else if !resolved.person_ids.contains(&id) {
                resolved.person_ids.push(id);
            }
        }
    }

    if !own.is_empty() {
        let mut sql = Sql::default();
        let (user, ids) = (sql.param(user), sql.uuids(&own));
        sql.push(&format!(
            r#"select json_build_object('id', "personGroupId", 'identityId', {})::text from "person"
            where "ownerId" = {user}::uuid and "personGroupId" = any({ids})"#,
            person_sidecar::identity_id(r#""person""#)
        ));
        let rows = sql.json_rows(db).await?;
        for id in own {
            let row = rows.iter().find(|row| uuid_of(&row["id"]) == Some(id));
            match row {
                None => resolved.inaccessible = true,
                Some(row) => match uuid_of(&row["identityId"]) {
                    Some(identity) if !resolved.identity_ids.contains(&identity) => {
                        resolved.identity_ids.push(identity)
                    }
                    Some(_) => {}
                    None if !resolved.person_ids.contains(&id) => resolved.person_ids.push(id),
                    None => {}
                },
            }
        }
    }

    if space_people {
        // a space profile only resolves for members of its space.
        if has_space_membership(db, user).await? {
            return Err(ApiError::unsupported("filtering by shared space people"));
        }
        resolved.inaccessible = true;
    }
    Ok(resolved)
}
