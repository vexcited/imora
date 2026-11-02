//! changing people and faces: create, update, delete, reassign and the face editor.

use std::collections::HashSet;

use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{find_or_fail, find_shared, list, map, person_json, uuid_of};
use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    jobs::{JobItem, Jobs},
    person_sidecar,
};
use imora_js as js;

/// the fields `PersonCreateDto` and `PersonUpdateDto` share, in schema order.
#[derive(Default)]
pub struct PersonFields {
    name: Option<String>,
    birth_date: Option<Option<String>>,
    is_hidden: Option<bool>,
    is_favorite: Option<bool>,
    color: Option<Option<String>>,
}

fn person_fields(v: &mut Validator) -> PersonFields {
    PersonFields {
        name: v.optional_string("name"),
        birth_date: v.optional_birth_date("birthDate"),
        is_hidden: v.optional_bool("isHidden"),
        is_favorite: v.optional_bool("isFavorite"),
        color: v.optional_hex_color("color"),
    }
}

pub struct PersonCreate(PersonFields);

impl Dto for PersonCreate {
    fn validate(v: &mut Validator) -> Self {
        Self(person_fields(v))
    }
}

pub struct PersonUpdate {
    fields: PersonFields,
    feature_face_asset_id: Option<Uuid>,
    user_id: Option<Uuid>,
}

fn person_update(v: &mut Validator) -> PersonUpdate {
    let fields = person_fields(v);
    let feature_face_asset_id = v.optional_uuid("featureFaceAssetId");
    let user_id = v.optional_uuid("userId");
    let any = ["name", "birthDate", "isHidden", "isFavorite", "color", "featureFaceAssetId"]
        .iter()
        .any(|key| v.raw(key).is_some_and(|value| !value.is_null() || *key == "birthDate" || *key == "color"));
    v.refine_root(
        any,
        "At least one of the following fields is required: name, birthDate, isHidden, isFavorite, color, featureFaceAssetId",
    );
    PersonUpdate { fields, feature_face_asset_id, user_id }
}

impl PersonUpdate {
    fn has_shared(&self) -> bool {
        self.fields.name.is_some() || self.fields.birth_date.is_some()
    }

    fn has_personal(&self) -> bool {
        self.fields.is_hidden.is_some()
            || self.fields.is_favorite.is_some()
            || self.fields.color.is_some()
            || self.feature_face_asset_id.is_some()
    }
}

impl Dto for PersonUpdate {
    fn validate(v: &mut Validator) -> Self {
        person_update(v)
    }
}

/// `PeopleUpdateDto`.
pub struct PeopleUpdate {
    people: Vec<(Uuid, PersonUpdate)>,
}

impl Dto for PeopleUpdate {
    fn validate(v: &mut Validator) -> Self {
        let people = v
            .object_list("people", false, 0, |v| {
                let update = person_update(v);
                (v.uuid("id"), update)
            })
            .unwrap_or_default();
        Self { people }
    }
}

/// `AssetFaceUpdateDto`.
pub struct FaceUpdate {
    data: Vec<(Uuid, Uuid, Option<Uuid>)>,
}

impl Dto for FaceUpdate {
    fn validate(v: &mut Validator) -> Self {
        let data = v
            .object_list("data", false, 0, |v| (v.uuid("personId"), v.uuid("assetId"), v.optional_uuid("userId")))
            .unwrap_or_default();
        Self { data }
    }
}

/// `PeopleDeleteDto`: the people, whose `userId`'s rows go, the caller's by default.
pub struct PeopleDelete {
    pub ids: Vec<Uuid>,
    pub user_id: Option<String>,
}

impl Dto for PeopleDelete {
    fn validate(v: &mut Validator) -> Self {
        Self { ids: v.uuid_list("ids", false).unwrap_or_default(), user_id: v.optional_string("userId") }
    }
}

/// `PersonDeleteDto`, which defaults to `{}`.
pub struct PersonDelete {
    pub user_id: Option<String>,
}

impl Dto for PersonDelete {
    fn validate(v: &mut Validator) -> Self {
        Self { user_id: v.optional_string("userId") }
    }
}

/// `FaceDto`.
pub struct FaceId {
    pub id: Uuid,
}

impl Dto for FaceId {
    fn validate(v: &mut Validator) -> Self {
        Self { id: v.uuid("id") }
    }
}

/// `AssetFaceCreateDto`.
pub struct FaceCreate {
    person_id: Uuid,
    asset_id: Uuid,
    image_width: i64,
    image_height: i64,
    x: i64,
    y: i64,
    width: i64,
    height: i64,
}

impl Dto for FaceCreate {
    fn validate(v: &mut Validator) -> Self {
        Self {
            person_id: v.uuid("personId"),
            asset_id: v.uuid("assetId"),
            image_width: v.int("imageWidth"),
            image_height: v.int("imageHeight"),
            x: v.int("x"),
            y: v.int("y"),
            width: v.int("width"),
            height: v.int("height"),
        }
    }
}

/// `AssetFaceDeleteDto`.
pub struct FaceDelete {
    force: bool,
}

impl Dto for FaceDelete {
    fn validate(v: &mut Validator) -> Self {
        Self { force: v.bool("force") }
    }
}

/// `RepresentativeFaceUpdateDto`.
pub struct RepresentativeFace {
    asset_face_id: Uuid,
}

impl Dto for RepresentativeFace {
    fn validate(v: &mut Validator) -> Self {
        Self { asset_face_id: v.uuid("assetFaceId") }
    }
}

/// the `set` list of a person update, with the key columns kysely always writes back.
fn person_sets(sql: &mut Sql, owner: &Value, group: Uuid, face: Option<Uuid>, fields: &PersonFields) -> Vec<String> {
    let mut sets = vec![
        format!(r#""ownerId" = {}::uuid"#, sql.param(owner.as_str().unwrap_or_default())),
        format!(r#""personGroupId" = {}::uuid"#, sql.param(group)),
    ];
    if let Some(face) = face {
        sets.push(format!(r#""faceAssetId" = {}::uuid"#, sql.param(face)));
    }
    if let Some(name) = &fields.name {
        sets.push(format!(r#""name" = {}"#, sql.param(name)));
    }
    match &fields.birth_date {
        Some(Some(date)) => sets.push(format!(r#""birthDate" = {}::date"#, sql.param(date))),
        Some(None) => sets.push(r#""birthDate" = null"#.into()),
        None => {}
    }
    if let Some(hidden) = fields.is_hidden {
        sets.push(format!(r#""isHidden" = {}::boolean"#, sql.param(hidden)));
    }
    if let Some(favorite) = fields.is_favorite {
        sets.push(format!(r#""isFavorite" = {}::boolean"#, sql.param(favorite)));
    }
    match &fields.color {
        Some(Some(color)) => sets.push(format!(r#""color" = {}"#, sql.param(color))),
        Some(None) => sets.push(r#""color" = null"#.into()),
        None => {}
    }
    sets
}

/// `personRepository.update`, which fails when the row is gone.
async fn update_row(
    db: &mut dyn imora_core::db::Executor,
    owner: &Value,
    group: Uuid,
    face: Option<Uuid>,
    fields: &PersonFields,
) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let sets = person_sets(&mut sql, owner, group, face, fields);
    let (owner, id) = (sql.param(owner.as_str().unwrap_or_default()), sql.param(group));
    sql.push(&format!(
        r#"update "person" set {} where "person"."ownerId" = {owner}::uuid and "person"."personGroupId" = {id}::uuid
        returning {}"#,
        sets.join(", "),
        person_json(r#""person""#)
    ));
    sql.json_row(db).await?.ok_or_else(|| ApiError::internal("no result"))
}

/// `PersonService.create`: a new person with its own group.
pub async fn create(db: &mut imora_core::db::Db, auth: &AuthContext, dto: PersonCreate) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let user = sql.param(auth.user.id);
    sql.push(&format!(
        r#"insert into "person_group" ("clusterGroupId") select "user"."clusterGroupId" from "user" where "user"."id" = {user}::uuid returning "id""#
    ));
    let group = sql.uuids_column(db).await?.into_iter().next().ok_or_else(|| ApiError::internal("no result"))?;

    let fields = dto.0;
    let mut sql = Sql::default();
    let mut columns = vec![r#""ownerId""#.to_string(), r#""personGroupId""#.to_string()];
    let mut values = vec![format!("{}::uuid", sql.param(auth.user.id)), format!("{}::uuid", sql.param(group))];
    if let Some(name) = &fields.name {
        columns.push(r#""name""#.into());
        values.push(sql.param(name));
    }
    if let Some(date) = &fields.birth_date {
        columns.push(r#""birthDate""#.into());
        values.push(date.as_ref().map_or("null".into(), |d| format!("{}::date", sql.param(d))));
    }
    if let Some(hidden) = fields.is_hidden {
        columns.push(r#""isHidden""#.into());
        values.push(format!("{}::boolean", sql.param(hidden)));
    }
    if let Some(favorite) = fields.is_favorite {
        columns.push(r#""isFavorite""#.into());
        values.push(format!("{}::boolean", sql.param(favorite)));
    }
    if let Some(color) = &fields.color {
        columns.push(r#""color""#.into());
        values.push(color.as_ref().map_or("null".into(), |c| sql.param(c)));
    }
    sql.push(&format!(
        r#"insert into "person" ({}) values ({}) returning {}"#,
        columns.join(", "),
        values.join(", "),
        person_json(r#""person""#)
    ));
    let person = sql.json_row(db).await?.ok_or_else(|| ApiError::internal("no result"))?;
    Ok(map(&person))
}

/// `PersonService.update`. a name or birth date change without `userId` also reaches every owner who gave the
/// caller write access to the person, upstream's `updateForWritableOwners`. with `userId`, only that owner's
/// person changes, and only its name and birth date when it is not the caller's.
pub async fn update(
    db: &mut imora_core::db::Db,
    jobs: &Jobs,
    auth: &AuthContext,
    id: Uuid,
    dto: PersonUpdate,
) -> ApiResult<Value> {
    let me = auth.user.id;
    let target = dto.user_id.unwrap_or(me);
    if target != me && dto.has_personal() {
        return Err(ApiError::bad_request("Only name and birthDate can be updated for other users"));
    }
    access::require_person(db, auth, Permission::PersonUpdate, &[(id, target)]).await?;
    let person = find_or_fail(db, target, id).await?;
    if dto.user_id.is_none() && dto.has_shared() {
        update_writable_owners(db, me, id, &dto.fields).await?;
    }
    let mut face = None;
    if let Some(asset) = dto.feature_face_asset_id {
        access::require(db, auth, Permission::AssetRead, &[asset]).await?;
        let mut sql = Sql::default();
        let (asset, group) = (sql.param(asset), sql.param(id));
        sql.push(&format!(
            r#"select "asset_face"."id" from "asset_face"
            inner join "asset" on "asset"."id" = "asset_face"."assetId" and "asset"."isOffline" = false
            where "asset_face"."assetId" = {asset}::uuid and "asset_face"."personGroupId" = {group}::uuid and "asset_face"."deletedAt" is null"#
        ));
        face = Some(
            sql.uuids_column(db)
                .await?
                .into_iter()
                .next()
                .ok_or_else(|| ApiError::bad_request("Invalid assetId for feature face or asset is offline"))?,
        );
    }
    let updated = update_row(db, &person["ownerId"], id, face, &dto.fields).await?;
    if face.is_some() {
        queue(jobs, vec![thumbnail_job(&person["ownerId"], id)]).await?;
    }
    if let Some(identity) = uuid_of(&updated["identityId"])
        && dto.has_shared()
    {
        let job = JobItem::new("SharedSpacePersonMetadataBackfill", json!({ "identityId": identity }));
        queue(jobs, vec![job]).await?;
    }
    let recognition =
        imora_core::system_config::SystemConfig::load_cached(db).await?.machine_learning.facial_recognition;
    let scannable = updated["name"].as_str().is_some_and(|name| !name.trim().is_empty())
        && updated["isHidden"] != json!(true)
        && updated["type"] == json!("person");
    if recognition.suggestions_enabled() && scannable && person["name"] != updated["name"] {
        queue(jobs, vec![JobItem::new("PersonSuggestionScan", json!({ "id": id, "ownerId": person["ownerId"] }))])
            .await?;
    }
    // upstream answers the updated row with its owner's sharing.
    Ok(map(&find_shared(db, target, id).await?.unwrap_or(updated)))
}

/// `updateForWritableOwners`: the name and birth date of the owners who shared the person with `user` in the
/// write or admin role.
async fn update_writable_owners(
    db: &mut imora_core::db::Db,
    user: Uuid,
    group: Uuid,
    fields: &PersonFields,
) -> ApiResult<()> {
    let mut sql = Sql::default();
    let mut sets = Vec::new();
    if let Some(name) = &fields.name {
        sets.push(format!(r#""name" = {}"#, sql.param(name)));
    }
    match &fields.birth_date {
        Some(Some(date)) => sets.push(format!(r#""birthDate" = {}::date"#, sql.param(date))),
        Some(None) => sets.push(r#""birthDate" = null"#.into()),
        None => {}
    }
    if sets.is_empty() {
        return Ok(());
    }
    let (group, user) = (sql.param(group), sql.param(user));
    sql.push(&format!(
        r#"update "person" set {} where "person"."personGroupId" = {group}::uuid and "person"."ownerId" in (
          select "person_user"."sharedById" from "person_user" where "person_user"."personGroupId" = {group}::uuid
            and "person_user"."sharedWithId" = {user}::uuid and "person_user"."role" in ('write', 'admin'))"#,
        sets.join(", ")
    ));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

/// `PersonService.updateAll`, which reports each failure as unknown.
pub async fn update_all(
    db: &mut imora_core::db::Db,
    jobs: &Jobs,
    auth: &AuthContext,
    dto: PeopleUpdate,
) -> ApiResult<Value> {
    let mut results = Vec::new();
    for (id, person) in dto.people {
        // the bulk path leaves `color` out.
        let fields = PersonFields { color: None, ..person.fields };
        let update = PersonUpdate { fields, ..person };
        match self::update(db, jobs, auth, id, update).await {
            Ok(_) => results.push(json!({ "id": id, "success": true })),
            Err(error) => {
                if error.status.is_server_error() {
                    tracing::error!("Unable to update {id} : {}", error.message);
                }
                results.push(json!({ "id": id, "success": false, "error": "unknown" }));
            }
        }
    }
    Ok(Value::Array(results))
}

/// `PersonService.deleteAll`: the owner's people go, the caller's by default, other owners' people in the same
/// groups stay.
pub async fn delete_all(
    db: &mut imora_core::db::Db,
    jobs: &Jobs,
    auth: &AuthContext,
    dto: PeopleDelete,
) -> ApiResult<()> {
    // a `userId` that is no user id matches no person, like upstream's access check on it.
    let owner = match &dto.user_id {
        None => auth.user.id,
        Some(id) => id.parse().map_err(|_| ApiError::bad_request("Not found or no person.delete access"))?,
    };
    let people: Vec<(Uuid, Uuid)> = dto.ids.iter().map(|id| (*id, owner)).collect();
    access::require_person(db, auth, Permission::PersonDelete, &people).await?;
    if dto.ids.is_empty() {
        return Ok(());
    }
    // `removeAllPersonGroups`: the thumbnails go through a `FileDelete` job.
    let mut sql = Sql::default();
    let (owner, list) = (sql.param(owner), sql.uuids(&dto.ids));
    sql.push(&format!(
        r#"delete from "person" where "ownerId" = {owner}::uuid and "person"."personGroupId" = any({list})
        returning "thumbnailPath""#
    ));
    let files: Vec<String> = sql
        .text_rows(db)
        .await?
        .into_iter()
        .filter_map(|row| row.into_iter().next().flatten())
        .filter(|path| !path.is_empty())
        .collect();
    if !files.is_empty() {
        queue(jobs, vec![JobItem::new("FileDelete", json!({ "files": files }))]).await?;
    }
    delete_empty_groups(db).await?;
    queue(jobs, vec![JobItem::new("SharedSpacePersonMetadataBackfill", json!({}))]).await
}

pub async fn delete_empty_groups(db: &mut dyn imora_core::db::Executor) -> ApiResult<()> {
    let mut sql = Sql::default();
    sql.push(
        r#"delete from "person_group" where not exists (select "person"."personGroupId" from "person" where "person"."personGroupId" = "person_group"."id")"#,
    );
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

/// `ensurePersonIdentity`: the person's identity, minted when it has none yet.
pub async fn ensure_identity(db: &mut dyn imora_core::db::Executor, person: Uuid) -> ApiResult<Uuid> {
    let mut sql = Sql::default();
    let id = sql.param(person);
    sql.push(&format!(
        r#"select json_build_object('identityId', {}, 'type', {}, 'faceAssetId', "faceAssetId")::text
        from "person" where "personGroupId" = {id}::uuid order by "faceAssetId" is null, "createdAt", "ownerId" limit 1"#,
        person_sidecar::identity_id(r#""person""#),
        person_sidecar::kind(r#""person""#),
    ));
    let row = sql.json_row(db).await?.ok_or_else(|| ApiError::internal("no result"))?;
    if let Some(identity) = uuid_of(&row["identityId"]) {
        return Ok(identity);
    }
    let mut sql = Sql::default();
    let kind = sql.param(row["type"].as_str().unwrap_or("person"));
    let face = match uuid_of(&row["faceAssetId"]) {
        Some(face) => format!("{}::uuid", sql.param(face)),
        None => "null".into(),
    };
    sql.push(&format!(
        r#"insert into "face_identity" ("type", "representativeFaceId") values ({kind}, {face}) returning "id""#
    ));
    let identity = sql.uuids_column(db).await?.into_iter().next().ok_or_else(|| ApiError::internal("no result"))?;
    let mut sql = Sql::default();
    let (identity_param, id) = (sql.param(identity), sql.param(person));
    sql.push(&person_sidecar::set_identity(&format!("{id}::uuid"), Some(&format!("{identity_param}::uuid"))));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(identity)
}

/// `replaceFaceIdentity`, a human placement keeps its `manual` source.
pub async fn replace_face_identity(
    db: &mut dyn imora_core::db::Executor,
    face: Uuid,
    identity: Uuid,
    source: &str,
) -> ApiResult<()> {
    let mut sql = Sql::default();
    let (face, identity, source) = (sql.param(face), sql.param(identity), sql.param(source));
    sql.push(&format!(
        r#"insert into "face_identity_face" ("assetFaceId", "identityId", "source", "confidence")
        values ({face}::uuid, {identity}::uuid, {source}, null)
        on conflict ("assetFaceId") do update set "identityId" = {identity}::uuid,
          "source" = CASE WHEN "face_identity_face"."source" = 'manual' THEN 'manual' ELSE {source} END, "confidence" = null"#
    ));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

/// `FaceAssignmentService.assignFaces` for a human placement: the faces move onto the person unless
/// `in_place`, then the ones on it take its identity as `manual`, lose their pending suggestions and the
/// rejected or ignored verdicts against it. run it in one transaction, a face moved without its identity
/// is resolved back to the old person by the identity backfill.
pub async fn assign_faces(
    tx: &mut dyn imora_core::db::Executor,
    person: Uuid,
    faces: &[Uuid],
    in_place: bool,
) -> ApiResult<()> {
    if faces.is_empty() {
        return Ok(());
    }
    let ids: Vec<String> = faces.iter().map(Uuid::to_string).collect();
    if !in_place {
        let mut sql = Sql::default();
        let (group, list) = (sql.param(person), sql.param(format!("{{{}}}", ids.join(","))));
        sql.push(&format!(
            r#"update "asset_face" set "personGroupId" = {group}::uuid from "asset"
            where "asset_face"."assetId" = "asset"."id" and "asset_face"."id" = any({list}::uuid[])"#
        ));
        sql.try_execute(tx).await.map_err(ApiError::internal)?;
    }
    let identity = ensure_identity(tx, person).await?.to_string();
    let person = person.to_string();
    let written = crate::face_repair::replace_identities(tx, &ids, &identity, "manual", Some(&person))
        .await
        .map_err(ApiError::internal)?;
    if written.is_empty() {
        return Ok(());
    }
    crate::face_repair::drain_pending(tx, &written).await.map_err(ApiError::internal)?;
    crate::face_repair::clear_negative(tx, &person, &identity, &written).await.map_err(ApiError::internal)?;
    Ok(())
}

/// `createNewFeaturePhoto`: the first face left becomes the representative. returns the thumbnail
/// jobs to queue, after the commit when it runs in a transaction.
pub async fn new_feature_photo(
    db: &mut dyn imora_core::db::Executor,
    people: &[(Value, Uuid)],
) -> ApiResult<Vec<JobItem>> {
    let mut jobs = Vec::new();
    for (owner, group) in people {
        let mut sql = Sql::default();
        let (id, own) = (sql.param(group), sql.param(owner.as_str().unwrap_or_default()));
        sql.push(&format!(
            r#"select "asset_face"."id" from "asset_face" where "asset_face"."personGroupId" = {id}::uuid
            and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true
            order by "asset_face"."ownerId" = {own}::uuid desc limit 1"#
        ));
        if let Some(face) = sql.uuids_column(db).await?.into_iter().next() {
            update_row(db, owner, *group, Some(face), &PersonFields::default()).await?;
            jobs.push(thumbnail_job(owner, *group));
        }
    }
    Ok(jobs)
}

/// `PersonGenerateThumbnail` for one person.
pub fn thumbnail_job(owner: &Value, group: Uuid) -> JobItem {
    JobItem::new("PersonGenerateThumbnail", json!({ "ownerId": owner, "personGroupId": group }))
}

/// `jobRepository.queueAll`, turned into an api error when redis refuses it.
pub async fn queue(jobs: &Jobs, items: Vec<JobItem>) -> ApiResult<()> {
    jobs.queue_all(items).await.map_err(ApiError::internal)
}

/// `getFaces` and `getFacesByIds`, the face row with the viewer's person, else the face owner's.
/// gallery's own statement runs inside, so faces tied on the sort keep its order.
fn faces_with_person(sql: &mut Sql, viewer: Uuid, filter: &str) -> String {
    let viewer = sql.param(viewer);
    format!(
        r#"select json_build_object('face', to_jsonb(q) - 'person', 'person', q."person")::text from (
          select "asset_face".*, (select to_json(obj) from (select "person".*, {sidecars}, {sharing} from "person"
            where "person"."personGroupId" = "asset_face"."personGroupId"
              and ("person"."ownerId" = {viewer}::uuid or "person"."ownerId" = "asset_face"."ownerId")
            order by case when "person"."ownerId" = {viewer}::uuid then 0 else 1 end limit 1) as obj) as "person"
          from "asset_face" {filter}) as q"#,
        sidecars = person_sidecar::columns(r#""person""#),
        sharing = super::sharing::sharing_columns(r#""person""#, &viewer),
    )
}

/// `PersonService.reassignFaces`.
pub async fn reassign(
    db: &mut imora_core::db::Db,
    jobs: &Jobs,
    auth: &AuthContext,
    id: Uuid,
    dto: FaceUpdate,
) -> ApiResult<Value> {
    let me = auth.user.id;
    let mut people = vec![(id, me)];
    people.extend(dto.data.iter().map(|(person, _, user)| (*person, user.unwrap_or(me))));
    access::require_person(db, auth, Permission::PersonUpdate, &people).await?;
    let person = find_or_fail(db, me, id).await?;
    let mut result = Vec::new();
    let mut faces = Vec::new();
    let mut feature: Vec<(String, (Value, Uuid))> = Vec::new();
    let mut remember = |owner: &Value, group: Uuid| {
        let key = format!("{}/{group}", owner.as_str().unwrap_or_default());
        if !feature.iter().any(|(k, _)| *k == key) {
            feature.push((key, (owner.clone(), group)));
        }
    };

    for (person_id, asset_id, _) in dto.data {
        let mut sql = Sql::default();
        let (asset, group) = (sql.param(asset_id), sql.param(person_id));
        let filter = format!(
            r#"where "asset_face"."assetId" in ({asset}::uuid) and "asset_face"."personGroupId" in ({group}::uuid)
            and "asset_face"."deletedAt" is null"#
        );
        let select = faces_with_person(&mut sql, auth.user.id, &filter);
        sql.push(&select);
        for row in sql.json_rows(db).await? {
            let Some(face) = uuid_of(&row["face"]["id"]) else { continue };
            let granted = access::check(db, auth, Permission::PersonCreate, &HashSet::from([face])).await?;
            if granted.len() != 1 {
                continue;
            }
            if person["faceAssetId"].is_null() {
                remember(&person["ownerId"], id);
            }
            let other = &row["person"];
            if other.is_object()
                && other["faceAssetId"] == row["face"]["id"]
                && let Some(group) = uuid_of(&other["personGroupId"])
            {
                remember(&other["ownerId"], group);
            }
            faces.push(face);
        }
        result.push(map(&person));
    }
    let mut tx = db.transaction().await?;
    assign_faces(&mut tx, id, &faces, false).await?;
    tx.commit().await?;
    let people: Vec<(Value, Uuid)> = feature.into_iter().map(|(_, p)| p).collect();
    if !people.is_empty() {
        let items = new_feature_photo(db, &people).await?;
        queue(jobs, items).await?;
    }
    Ok(Value::Array(result))
}

/// `PersonService.reassignFacesById`, `PUT /faces/:id` moves one face onto the person `id`.
pub async fn reassign_by_id(
    db: &mut imora_core::db::Db,
    jobs: &Jobs,
    auth: &AuthContext,
    id: Uuid,
    dto: FaceId,
) -> ApiResult<Value> {
    access::require_person(db, auth, Permission::PersonUpdate, &[(id, auth.user.id)]).await?;
    access::require(db, auth, Permission::PersonCreate, &[dto.id]).await?;
    let mut sql = Sql::default();
    let face_id = sql.param(dto.id);
    let filter = format!(r#"where "asset_face"."id" = {face_id}::uuid and "asset_face"."deletedAt" is null"#);
    let select = faces_with_person(&mut sql, auth.user.id, &filter);
    sql.push(&select);
    let row = sql.json_row(db).await?.ok_or_else(|| ApiError::internal("no result"))?;
    let person = find_or_fail(db, auth.user.id, id).await?;

    let mut tx = db.transaction().await?;
    assign_faces(&mut tx, id, &[dto.id], false).await?;
    tx.commit().await?;
    if person["faceAssetId"].is_null() {
        let items = new_feature_photo(db, &[(person["ownerId"].clone(), id)]).await?;
        queue(jobs, items).await?;
    }
    let other = &row["person"];
    if other.is_object()
        && other["faceAssetId"] == row["face"]["id"]
        && let Some(group) = uuid_of(&other["personGroupId"])
    {
        let items = new_feature_photo(db, &[(other["ownerId"].clone(), group)]).await?;
        queue(jobs, items).await?;
    }
    Ok(map(&find_shared(db, auth.user.id, id).await?.ok_or_else(|| ApiError::bad_request("Person not found"))?))
}

/// `PersonService.getFacesById`, the faces of one asset.
pub async fn asset_faces(db: &mut imora_core::db::Db, auth: &AuthContext, asset: Uuid) -> ApiResult<Value> {
    access::require(db, auth, Permission::AssetRead, &[asset]).await?;
    let user = auth.user.id;
    let mut sql = Sql::default();
    let id = sql.param(asset);
    let filter = format!(
        r#"where "asset_face"."assetId" = {id}::uuid and "asset_face"."deletedAt" is null
        and "asset_face"."isVisible" = true order by "asset_face"."boundingBoxX1" asc"#
    );
    let select = faces_with_person(&mut sql, user, &filter);
    sql.push(&select);
    let rows = sql.json_rows(db).await?;

    // `getForFaces`, which needs the exif row and reads the edits.
    let (edits, size) =
        imora_core::transform::edits_and_size(db, asset).await?.ok_or_else(|| ApiError::internal("no result"))?;

    let mut identities: Vec<(Uuid, Uuid)> = Vec::new();
    let mut faces = Vec::new();
    for row in rows {
        let person = &row["person"];
        let owned = person["ownerId"].as_str() == Some(&user.to_string());
        if person.is_object() && person["isHidden"] == true && !owned {
            continue;
        }
        if owned
            && let (Some(group), Some(identity)) = (uuid_of(&person["personGroupId"]), uuid_of(&person["identityId"]))
        {
            identities.push((group, identity));
        }
        let mut face = map_face(&row["face"], person);
        if let Some(object) = face.as_object_mut() {
            let image = if size == (0.0, 0.0) {
                (row["face"]["imageWidth"].as_f64().unwrap_or(0.0), row["face"]["imageHeight"].as_f64().unwrap_or(0.0))
            } else {
                size
            };
            imora_core::transform::face_box(object, &imora_core::transform::Edits(&edits), image);
        }
        faces.push(face);
    }

    let mut resolved: Vec<(Uuid, Value)> = Vec::new();
    for (_, identity) in &identities {
        if resolved.iter().any(|(id, _)| id == identity) {
            continue;
        }
        if let Some(person) = list::hydrate(db, user, &[*identity], None, false).await?.into_iter().next() {
            resolved.push((*identity, person));
        }
    }
    for face in &mut faces {
        let Some(group) = uuid_of(&face["person"]["id"]) else { continue };
        let identity = identities.iter().find(|(g, _)| *g == group).map(|(_, i)| *i);
        if let Some((_, person)) = identity.and_then(|i| resolved.iter().find(|(id, _)| *id == i)) {
            overlay(&mut face["person"], person);
        }
    }
    Ok(Value::Array(faces))
}

/// gallery's identity name and birth date over a person of the viewer that has none of its own. a name the owner
/// gave stays, another person of theirs on the identity may be named otherwise.
pub fn overlay(person: &mut Value, resolved: &Value) {
    if person["name"].as_str().is_none_or(str::is_empty) {
        person["name"] = resolved["name"].clone();
    }
    if person["birthDate"].is_null() {
        person["birthDate"] = resolved["birthDate"].clone();
    }
}

/// `mapFaces` for an asset without edits.
fn map_face(face: &Value, person: &Value) -> Value {
    let mut out = Map::new();
    out.insert("id".into(), face["id"].clone());
    for key in
        ["boundingBoxX1", "boundingBoxY1", "boundingBoxX2", "boundingBoxY2", "imageWidth", "imageHeight", "sourceType"]
    {
        out.insert(key.into(), face[key].clone());
    }
    out.insert("person".into(), if person.is_object() { map(person) } else { Value::Null });
    Value::Object(out)
}

/// `PersonService.createFace`, a face drawn by hand.
pub async fn create_face(
    db: &mut imora_core::db::Db,
    jobs: &Jobs,
    auth: &AuthContext,
    dto: FaceCreate,
) -> ApiResult<()> {
    access::require(db, auth, Permission::AssetUpdate, &[dto.asset_id]).await?;
    access::require(db, auth, Permission::PersonRead, &[dto.person_id]).await?;

    let mut sql = Sql::default();
    let id = sql.param(dto.asset_id);
    sql.push(&format!(
        r#"select json_build_object('width', "asset"."width", 'height', "asset"."height", 'exifWidth', "asset_exif"."exifImageWidth", 'exifHeight', "asset_exif"."exifImageHeight", 'orientation', "asset_exif"."orientation", 'edits', (select coalesce(json_agg(agg), '[]') from (select "asset_edit"."action", "asset_edit"."parameters" from "asset_edit" where "asset_edit"."assetId" = "asset"."id") as agg))::text from "asset" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."id" = {id}::uuid"#
    ));
    let asset = sql.text(db).await?;
    let person = match super::find(db, auth.user.id, dto.person_id).await? {
        Some(person) => person,
        None => face_owner_row(db, dto.person_id).await?,
    };
    let Some(asset) = asset else {
        return Err(ApiError::not_found_message("Asset not found"));
    };
    let asset: Value = serde_json::from_str(&asset).map_err(ApiError::internal)?;
    let edits = asset["edits"].as_array().cloned().unwrap_or_default();
    let (mut top_left, mut bottom_right) =
        ((dto.x as f64, dto.y as f64), ((dto.x + dto.width) as f64, (dto.y + dto.height) as f64));
    let (mut image_width, mut image_height) = (dto.image_width, dto.image_height);
    // the box was drawn on the edited preview, gallery moves it back onto the original photo.
    if !edits.is_empty() {
        let n = |k: &str| asset[k].as_f64().filter(|v| *v != 0.0);
        let (Some(width), Some(height), Some(_), Some(_)) = (n("width"), n("height"), n("exifWidth"), n("exifHeight"))
        else {
            return Err(ApiError::bad_request("Asset does not have valid dimensions"));
        };
        let scale = width / dto.image_width as f64;
        let points = [(top_left.0 * scale, top_left.1 * scale), (bottom_right.0 * scale, bottom_right.1 * scale)];
        let (moved, _, _) = imora_core::transform::transform_points(
            &points,
            &imora_core::transform::Edits(&edits),
            (width, height),
            true,
        );
        let (a, b) = (moved[0], moved[1]);
        top_left = (a.0.min(b.0), a.1.min(b.1));
        bottom_right = (a.0.max(b.0), a.1.max(b.1));
        let (w, h) = imora_core::transform::dimensions(n("exifWidth"), n("exifHeight"), asset["orientation"].as_str());
        (image_width, image_height) = (w as i64, h as i64);
    }
    // `Math.round` rounds halves up.
    let round = |v: f64| (v + 0.5).floor() as i64;

    let mut sql = Sql::default();
    let values = [
        format!("{}::uuid", sql.param(dto.person_id)),
        format!("{}::uuid", sql.param(dto.asset_id)),
        format!("{}::int", sql.param(image_height)),
        format!("{}::int", sql.param(image_width)),
        format!("{}::int", sql.param(round(top_left.0))),
        format!("{}::int", sql.param(round(bottom_right.0))),
        format!("{}::int", sql.param(round(top_left.1))),
        format!("{}::int", sql.param(round(bottom_right.1))),
    ];
    sql.push(&format!(
        r#"insert into "asset_face" ("personGroupId", "assetId", "imageHeight", "imageWidth", "boundingBoxX1", "boundingBoxX2",
          "boundingBoxY1", "boundingBoxY2", "sourceType") values ({}, 'manual') returning "id""#,
        values.join(", ")
    ));
    let face = sql.uuids_column(db).await?.into_iter().next().ok_or_else(|| ApiError::internal("no result"))?;
    let mut tx = db.transaction().await?;
    assign_faces(&mut tx, dto.person_id, &[face], true).await?;
    tx.commit().await?;
    if person["faceAssetId"].is_null() {
        let items = new_feature_photo(db, &[(person["ownerId"].clone(), dto.person_id)]).await?;
        queue(jobs, items).await?;
    }
    Ok(())
}

/// the person of a group for a viewer without their own row, the row of an owner with faces in it.
async fn face_owner_row(db: &mut imora_core::db::Db, id: Uuid) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(
        r#"select {} from "person" where "person"."personGroupId" = {id}::uuid
        order by exists (select from "asset_face" where "asset_face"."personGroupId" = "person"."personGroupId"
          and "asset_face"."ownerId" = "person"."ownerId") desc, "person"."createdAt", "person"."ownerId" limit 1"#,
        person_json(r#""person""#)
    ));
    sql.json_row(db).await?.ok_or_else(|| ApiError::bad_request("Person not found"))
}

/// `PersonService.deleteFace`.
pub async fn delete_face(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid, dto: FaceDelete) -> ApiResult<()> {
    access::require(db, auth, Permission::FaceDelete, &[id]).await?;
    let mut sql = Sql::default();
    let face = sql.param(id);
    if dto.force {
        sql.push(&format!(r#"delete from "asset_face" where "asset_face"."id" = {face}::uuid"#));
    } else {
        let now = sql.param(js::iso(jiff::Timestamp::now()));
        sql.push(&format!(
            r#"update "asset_face" set "deletedAt" = {now}::timestamptz where "asset_face"."id" = {face}::uuid"#
        ));
    }
    sql.try_execute(db).await.map_err(ApiError::internal)?;

    let mut sql = Sql::default();
    let face = sql.param(id);
    sql.push(&format!(r#"delete from "face_identity_face" where "assetFaceId" in ({face}::uuid)"#));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

/// `PersonService.updateRepresentativeFace`.
pub async fn representative_face(
    db: &mut imora_core::db::Db,
    jobs: &Jobs,
    auth: &AuthContext,
    id: Uuid,
    dto: RepresentativeFace,
) -> ApiResult<Value> {
    access::require(db, auth, Permission::PersonRead, &[id]).await?;
    let Some(current) = super::find(db, auth.user.id, id).await? else {
        let ids = HashSet::from([id]);
        if access::person_space(db, auth.user.id, &ids, true).await?.contains(&id) {
            return Err(ApiError::unsupported("representative faces of people of shared spaces"));
        }
        return Err(ApiError::forbidden("Not authorized to change this person"));
    };

    let mut sql = Sql::default();
    let from = list::representative_faces_sql(&mut sql, id, auth.user.id, true, Some(dto.asset_face_id));
    sql.push(&format!(
        r#"select json_build_object('id', "asset_face"."id", 'assetId', "asset_face"."assetId")::text {from}"#
    ));
    let face = sql
        .json_row(db)
        .await?
        .ok_or_else(|| ApiError::bad_request("Representative face must belong to the person"))?;
    let asset = uuid_of(&face["assetId"]).unwrap_or_default();
    access::require(db, auth, Permission::AssetRead, &[asset]).await?;

    let person = update_row(db, &current["ownerId"], id, Some(dto.asset_face_id), &PersonFields::default()).await?;
    if let Some(identity) = uuid_of(&current["identityId"]) {
        let mut sql = Sql::default();
        let (face, identity_param) = (sql.param(dto.asset_face_id), sql.param(identity));
        sql.push(&format!(
            r#"update "face_identity" set "representativeFaceId" = {face}::uuid where "id" = {identity_param}::uuid"#
        ));
        sql.try_execute(db).await.map_err(ApiError::internal)?;
        replace_face_identity(db, dto.asset_face_id, identity, "manual").await?;
    }
    queue(jobs, vec![thumbnail_job(&current["ownerId"], id)]).await?;
    Ok(map(&person))
}
