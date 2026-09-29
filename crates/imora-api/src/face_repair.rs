//! `/admin/face-repair`, gallery's admin face cleanup.

use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::Value;
use uuid::Uuid;

use imora_core::{
    auth::{Auth, perm},
    error::{ApiError, ApiResult},
    http::{Body, Dto, Query, Validator},
    state::AppState,
};
use imora_people::face_repair::{self, RepairRequest, Resolve, ScanParams};

const MAX_RESOLVE_FACES: usize = 25_000;
const MAX_RESOLVE_TARGETS: usize = 1000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", post(run_repair))
        .route("/scan", post(trigger_scan))
        .route("/scan/latest", get(latest))
        .route("/scan/defaults", get(defaults))
        .route("/scan/person/{personId}", get(person_faces))
        .route("/scan/person/{personId}/cluster-faces", post(cluster_faces))
        .route("/person/{personId}", get(person_metadata))
        .route("/resolve", post(resolve))
        .route("/decline", post(decline).get(list_declines).delete(remove_declines))
        .route("/resolutions", get(resolutions))
        .route("/resolutions/remove", post(remove_resolutions))
        .route("/unconfirm", post(unconfirm))
        .route("/owner/{ownerId}/people", get(owner_people).post(create_owner_person))
        .route("/faces/{assetFaceId}/thumbnail", get(face_thumbnail))
        .route("/faces/{assetFaceId}/preview", get(face_preview))
}

/// nest's `ParseUUIDPipe({ version: '4' })`.
fn parse_uuid(value: &str) -> ApiResult<Uuid> {
    let v4 = value.len() == 36
        && value.as_bytes()[14] == b'4'
        && matches!(value.as_bytes()[19].to_ascii_lowercase(), b'8' | b'9' | b'a' | b'b');
    match value.parse::<Uuid>() {
        Ok(id) if v4 && value.chars().filter(|c| *c == '-').count() == 4 => Ok(id),
        _ => Err(ApiError::bad_request("Validation failed (uuid v 4 is expected)")),
    }
}

/// `FaceRepairRequestDto`.
struct RepairDto(RepairRequest);

impl Dto for RepairDto {
    fn validate(v: &mut Validator) -> Self {
        let dry_run = v.optional_bool("dryRun").unwrap_or(true);
        let owner = v.optional_uuid("ownerId");
        v.optional_uuid("personId");
        let min_faces = v.optional_int_min("minFaces", 1);
        let vote_window = v.optional_int_min("voteWindow", 1);
        let vote_margin = v.optional_int_min("voteMargin", 0);
        Self(RepairRequest { dry_run, owner, min_faces, vote_window, vote_margin })
    }
}

fn scan_params(v: &mut Validator) -> ScanParams {
    ScanParams {
        max_distance: v.optional_number_gt("maxDistance", 0.0, 2.0),
        min_faces: v.optional_int_min("minFaces", 1),
        vote_window: v.optional_int_min("voteWindow", 1),
        vote_margin: v.optional_int_min("voteMargin", 0),
        max_attribution_distance: v.optional_number_gt("maxAttributionDistance", 0.0, 2.0),
        max_flagged_fraction: v.optional_number_range("maxFlaggedFraction", 0.0, 1.0),
        large_cluster_threshold: v.optional_int_min("largeClusterThreshold", 1),
    }
}

/// `FaceRepairScanTriggerRequestDto`.
struct ScanDto(Option<ScanParams>);

impl Dto for ScanDto {
    fn validate(v: &mut Validator) -> Self {
        let params = if v.raw("params").is_some() { v.object("params", scan_params) } else { None };
        Self(params)
    }
}

/// `FaceRepairClusterFacesRequestDto`.
struct ClusterDto {
    exclude: Vec<Uuid>,
    page: i64,
    size: i64,
}

impl Dto for ClusterDto {
    fn validate(v: &mut Validator) -> Self {
        let exclude = v.uuid_list("excludeFaceIds", true).unwrap_or_default();
        v.refine_max_items("excludeFaceIds", MAX_RESOLVE_FACES);
        let page = v.int_range("page", 0, i64::MAX).unwrap_or(0);
        let size = v.int_range("size", 1, 200).unwrap_or(1);
        Self { exclude, page, size }
    }
}

fn uuids(v: &mut Validator, key: &str, max: usize) -> Vec<Uuid> {
    let ids = v.uuid_list(key, true).unwrap_or_default();
    v.refine_max_items(key, max);
    ids
}

/// `FaceRepairResolveRequestDto`.
struct ResolveDto(Resolve);

impl Dto for ResolveDto {
    fn validate(v: &mut Validator) -> Self {
        let person = v.uuid("personId");
        let move_to = v
            .object_list("moveToPerson", true, 0, |item| {
                let destination = item.uuid("destinationPersonId");
                let faces = item.uuid_list_min("faceIds", 1).unwrap_or_default();
                item.refine_max_items("faceIds", MAX_RESOLVE_FACES);
                let lock = item.optional_bool("lock").unwrap_or(false);
                (destination, faces, lock)
            })
            .unwrap_or_default();
        v.refine_max_items("moveToPerson", MAX_RESOLVE_TARGETS);
        let stay = uuids(v, "stay", MAX_RESOLVE_FACES);
        let lock = uuids(v, "lock", MAX_RESOLVE_FACES);
        let detach = uuids(v, "detach", MAX_RESOLVE_FACES);
        let unknown = uuids(v, "unknown", MAX_RESOLVE_FACES);
        let entire_cluster = if v.raw("entireCluster").is_some() {
            v.object("entireCluster", |o| o.uuid("destinationPersonId"))
        } else {
            None
        };
        Self(Resolve { person, move_to, stay, lock, detach, unknown, entire_cluster })
    }
}

/// `FaceRepairDeclineRequestDto`, the face declines are validated and then ignored like gallery.
struct DeclineDto(Vec<(Uuid, Vec<Uuid>)>);

fn face_decline(item: &mut Validator) {
    item.uuid("assetFaceId");
    item.uuid("suspectedOwnerId");
}

impl Dto for DeclineDto {
    fn validate(v: &mut Validator) -> Self {
        v.object_list("faces", true, 0, face_decline);
        v.refine_max_items("faces", MAX_RESOLVE_TARGETS);
        let persons = v
            .object_list("persons", true, 0, |item| {
                let person = item.uuid("personId");
                let owners = item.uuid_list("suspectedOwnerIds", false).unwrap_or_default();
                item.refine_max_items("suspectedOwnerIds", MAX_RESOLVE_TARGETS);
                (person, owners)
            })
            .unwrap_or_default();
        v.refine_max_items("persons", MAX_RESOLVE_TARGETS);
        Self(persons)
    }
}

/// `FaceRepairDeclineRemoveRequestDto`.
struct DeclineRemoveDto(Vec<Uuid>);

impl Dto for DeclineRemoveDto {
    fn validate(v: &mut Validator) -> Self {
        let ids = v.any_uuid_list("ids", true, 1, usize::MAX).unwrap_or_default();
        v.object_list("faces", true, 0, face_decline);
        v.refine_min_items("faces", 1);
        Self(ids)
    }
}

/// `FaceRepairResolutionsQueryDto`.
struct ResolutionsQuery {
    page: i64,
    size: i64,
}

impl Dto for ResolutionsQuery {
    fn validate(v: &mut Validator) -> Self {
        let page = v.optional_coerced_int("page", 1, i64::MAX).unwrap_or(1);
        let size = v.optional_coerced_int("size", 1, 200).unwrap_or(50);
        Self { page, size }
    }
}

/// `FaceRepairResolutionsRemoveRequestDto`, strict.
struct ResolutionsRemoveDto(Vec<Uuid>, Vec<Uuid>);

impl Dto for ResolutionsRemoveDto {
    fn validate(v: &mut Validator) -> Self {
        let verdicts = v.any_uuid_list("verdictIds", true, 1, MAX_RESOLVE_FACES).unwrap_or_default();
        let mutes = v.any_uuid_list("clusterMuteIds", true, 1, MAX_RESOLVE_FACES).unwrap_or_default();
        v.refine_strict(&["verdictIds", "clusterMuteIds"]);
        Self(verdicts, mutes)
    }
}

/// `FaceRepairUnconfirmRequestDto`.
struct UnconfirmDto(Vec<Uuid>);

impl Dto for UnconfirmDto {
    fn validate(v: &mut Validator) -> Self {
        Self(v.any_uuid_list("assetFaceIds", false, 1, MAX_RESOLVE_FACES).unwrap_or_default())
    }
}

/// `FaceRepairOwnerPeopleQueryDto`.
struct OwnerPeopleQuery {
    query: Option<String>,
    page: i64,
}

impl Dto for OwnerPeopleQuery {
    fn validate(v: &mut Validator) -> Self {
        let query = v.optional_string("query");
        let page = v.optional_coerced_int("page", 0, i64::MAX).unwrap_or(0);
        Self { query, page }
    }
}

/// `FaceRepairOwnerPersonCreateRequestDto`.
struct OwnerPersonDto(String);

impl Dto for OwnerPersonDto {
    fn validate(v: &mut Validator) -> Self {
        Self(v.string_min("name", 1))
    }
}

async fn run_repair(
    State(state): State<AppState>,
    _: Auth<perm::AdminAll>,
    Body(RepairDto(dto)): Body<RepairDto>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(face_repair::run_repair(&state, dto).await?)))
}

async fn trigger_scan(
    State(state): State<AppState>,
    auth: Auth<perm::AdminAll>,
    Body(ScanDto(params)): Body<ScanDto>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(face_repair::trigger_scan(&state, auth.user.id, params).await?)))
}

async fn latest(State(state): State<AppState>, _: Auth<perm::AdminAll>) -> ApiResult<Response> {
    Ok(match face_repair::latest(&state).await? {
        Some(scan) => Json(scan).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

async fn defaults(State(state): State<AppState>, _: Auth<perm::AdminAll>) -> ApiResult<Json<Value>> {
    Ok(Json(face_repair::defaults(&state).await?))
}

async fn person_faces(
    State(state): State<AppState>,
    _: Auth<perm::AdminAll>,
    Path(person): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(face_repair::person_faces(&state, parse_uuid(&person)?).await?))
}

async fn cluster_faces(
    State(state): State<AppState>,
    _: Auth<perm::AdminAll>,
    Path(person): Path<String>,
    body: Result<Body<ClusterDto>, ApiError>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    // nest resolves arguments together, the zod body pipe rejects before the uuid pipe.
    let Body(dto) = body?;
    let person = parse_uuid(&person)?;
    Ok((StatusCode::CREATED, Json(face_repair::cluster_faces(&state, person, &dto.exclude, dto.page, dto.size).await?)))
}

async fn person_metadata(
    State(state): State<AppState>,
    _: Auth<perm::AdminAll>,
    Path(person): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(face_repair::person_metadata(&state, parse_uuid(&person)?).await?))
}

async fn resolve(
    State(state): State<AppState>,
    auth: Auth<perm::AdminAll>,
    Body(ResolveDto(dto)): Body<ResolveDto>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(face_repair::resolve(&state, dto, auth.user.id).await?)))
}

async fn decline(
    State(state): State<AppState>,
    auth: Auth<perm::AdminAll>,
    Body(DeclineDto(persons)): Body<DeclineDto>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(face_repair::create_declines(&state, auth.user.id, persons).await?)))
}

async fn list_declines(State(state): State<AppState>, _: Auth<perm::AdminAll>) -> ApiResult<Json<Value>> {
    Ok(Json(face_repair::list_declines(&state).await?))
}

async fn remove_declines(
    State(state): State<AppState>,
    _: Auth<perm::AdminAll>,
    Body(DeclineRemoveDto(ids)): Body<DeclineRemoveDto>,
) -> ApiResult<Json<Value>> {
    Ok(Json(face_repair::remove_declines(&state, &ids).await?))
}

async fn resolutions(
    State(state): State<AppState>,
    _: Auth<perm::AdminAll>,
    Query(query): Query<ResolutionsQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(face_repair::list_resolutions(&state, query.page, query.size).await?))
}

async fn remove_resolutions(
    State(state): State<AppState>,
    _: Auth<perm::AdminAll>,
    Body(ResolutionsRemoveDto(verdicts, mutes)): Body<ResolutionsRemoveDto>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(face_repair::remove_resolutions(&state, &verdicts, &mutes).await?)))
}

async fn unconfirm(
    State(state): State<AppState>,
    _: Auth<perm::AdminAll>,
    Body(UnconfirmDto(faces)): Body<UnconfirmDto>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(face_repair::unconfirm(&state, &faces).await?)))
}

async fn owner_people(
    State(state): State<AppState>,
    _: Auth<perm::AdminAll>,
    Path(owner): Path<String>,
    query: Result<Query<OwnerPeopleQuery>, ApiError>,
) -> ApiResult<Json<Value>> {
    let Query(query) = query?;
    let owner = parse_uuid(&owner)?;
    Ok(Json(face_repair::owner_people(&state, owner, query.query, query.page).await?))
}

async fn create_owner_person(
    State(state): State<AppState>,
    _: Auth<perm::AdminAll>,
    Path(owner): Path<String>,
    body: Result<Body<OwnerPersonDto>, ApiError>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let Body(OwnerPersonDto(name)) = body?;
    let owner = parse_uuid(&owner)?;
    Ok((StatusCode::CREATED, Json(face_repair::create_owner_person(&state, owner, name).await?)))
}

async fn face_thumbnail(
    State(state): State<AppState>,
    _: Auth<perm::AdminAll>,
    Path(face): Path<String>,
) -> ApiResult<Response> {
    let face = parse_uuid(&face)?;
    face_repair::face_thumbnail(&state, face).await.map_err(ApiError::in_send_file)
}

async fn face_preview(
    State(state): State<AppState>,
    _: Auth<perm::AdminAll>,
    Path(face): Path<String>,
    request: Request,
) -> ApiResult<Response> {
    let face = parse_uuid(&face)?;
    face_repair::face_preview(&state, face, request).await.map_err(ApiError::in_send_file)
}
