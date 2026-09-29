use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::StatusCode,
    response::Response,
    routing::{get, post, put},
};
use serde_json::Value;
use uuid::Uuid;

use imora_core::{
    access,
    auth::{Auth, perm},
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{
        Body, Id, Params, Query,
        files::{PRIVATE_WITHOUT_CACHE, SendFile, send_file},
    },
    state::AppState,
};
use imora_media as media;
use imora_people::{
    edit::{self, FaceUpdate, PeopleUpdate, PersonCreate, PersonUpdate, RepresentativeFace},
    list::{self, FacePage, PersonSearch},
    merge::{self, Detach, MergePerson, MergeScoped},
    suggestions::{self, SuggestionPage, SuggestionParams},
    thumbnail,
};
use imora_sharing::albums::BulkIds;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(get_all).post(create).put(update_all).delete(delete_all))
        .route("/same-person", post(same_person))
        .route("/detach-profile", post(detach))
        .route("/statistics", get(statistics))
        .route("/face-statistics", get(face_statistics))
        .route("/merge", post(merge_people))
        .route("/{id}", get(get_one).put(update).patch(update).delete(delete_one))
        .route("/{id}/faces", get(faces))
        .route("/{id}/faces/{faceId}/thumbnail", get(face_thumbnail))
        .route("/{id}/representative-face", put(representative_face))
        .route("/{id}/statistics", get(person_statistics))
        .route("/{id}/thumbnail", get(thumbnail))
        .route("/{id}/reassign", put(reassign))
        .route("/{id}/merge", post(merge_into))
        .route("/{id}/face-suggestions", get(face_suggestions))
        .route("/{id}/face-suggestions/{assetFaceId}/confirm", post(confirm_suggestion))
        .route("/{id}/face-suggestions/{assetFaceId}/reject", post(reject_suggestion))
        .route("/{id}/face-suggestions/{assetFaceId}/ignore", post(ignore_suggestion))
        .route("/{id}/face-suggestions/{assetFaceId}/dismiss", post(reject_suggestion))
}

async fn get_all(
    State(state): State<AppState>,
    auth: Auth<perm::PersonRead>,
    Query(dto): Query<PersonSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(list::get_all(&mut state.db(), &auth, dto).await?))
}

async fn create(
    State(state): State<AppState>,
    auth: Auth<perm::PersonCreate>,
    Body(dto): Body<PersonCreate>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(edit::create(&mut state.db(), &auth, dto).await?)))
}

async fn update_all(
    State(state): State<AppState>,
    auth: Auth<perm::PersonUpdate>,
    Body(dto): Body<PeopleUpdate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(edit::update_all(&mut state.db(), &state.jobs, &auth, dto).await?))
}

async fn delete_all(
    State(state): State<AppState>,
    auth: Auth<perm::PersonDelete>,
    Body(dto): Body<BulkIds>,
) -> ApiResult<StatusCode> {
    edit::delete_all(&mut state.db(), &state.jobs, &auth, dto.ids).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn same_person(
    State(state): State<AppState>,
    auth: Auth<perm::PersonMerge>,
    Body(dto): Body<MergeScoped>,
) -> ApiResult<StatusCode> {
    merge::merge_scoped(&mut state.db(), &state.jobs, &auth, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn detach(
    State(state): State<AppState>,
    auth: Auth<perm::PersonMerge>,
    Body(dto): Body<Detach>,
) -> ApiResult<StatusCode> {
    merge::detach(&mut state.db(), &state.jobs, &auth, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn statistics(
    State(state): State<AppState>,
    auth: Auth<perm::PersonRead>,
    Query(dto): Query<PersonSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(list::statistics(&mut state.db(), &auth, dto).await?))
}

async fn face_statistics(
    State(state): State<AppState>,
    auth: Auth<perm::PersonRead>,
    Query(dto): Query<PersonSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(list::face_statistics(&mut state.db(), &auth, dto).await?))
}

async fn merge_people(
    State(state): State<AppState>,
    auth: Auth<perm::PersonMerge>,
    Body(dto): Body<MergePerson>,
) -> ApiResult<Json<Value>> {
    Ok(Json(merge::merge(&mut state.db(), &state.jobs, &auth, dto).await?))
}

async fn get_one(State(state): State<AppState>, auth: Auth<perm::PersonRead>, Id(id): Id) -> ApiResult<Json<Value>> {
    Ok(Json(list::get(&mut state.db(), &auth, id).await?))
}

async fn update(
    State(state): State<AppState>,
    auth: Auth<perm::PersonUpdate>,
    Id(id): Id,
    Body(dto): Body<PersonUpdate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(edit::update(&mut state.db(), &state.jobs, &auth, id, dto).await?))
}

async fn delete_one(
    State(state): State<AppState>,
    auth: Auth<perm::PersonDelete>,
    Id(id): Id,
) -> ApiResult<StatusCode> {
    edit::delete_all(&mut state.db(), &state.jobs, &auth, vec![id]).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn faces(
    State(state): State<AppState>,
    auth: Auth<perm::PersonRead>,
    Id(id): Id,
    Query(dto): Query<FacePage>,
) -> ApiResult<Json<Value>> {
    Ok(Json(list::faces(&mut state.db(), &auth, id, dto).await?))
}

/// the ids are plain strings in gallery, and an id that is not a uuid is simply not found.
async fn face_thumbnail(
    State(state): State<AppState>,
    auth: Auth<perm::PersonRead>,
    Path((id, face)): Path<(String, String)>,
) -> ApiResult<Response> {
    let (Ok(id), Ok(face)) = (id.parse::<Uuid>(), face.parse::<Uuid>()) else {
        return Err(ApiError::not_found());
    };
    thumbnail::face(&mut state.db(), &auth, id, face).await.map_err(ApiError::in_send_file)
}

async fn representative_face(
    State(state): State<AppState>,
    auth: Auth<perm::PersonUpdate>,
    Id(id): Id,
    Body(dto): Body<RepresentativeFace>,
) -> ApiResult<Json<Value>> {
    Ok(Json(edit::representative_face(&mut state.db(), &state.jobs, &auth, id, dto).await?))
}

async fn person_statistics(
    State(state): State<AppState>,
    auth: Auth<perm::PersonStatistics>,
    Id(id): Id,
) -> ApiResult<Json<Value>> {
    Ok(Json(list::person_statistics(&mut state.db(), &auth, id).await?))
}

async fn reassign(
    State(state): State<AppState>,
    auth: Auth<perm::PersonReassign>,
    Id(id): Id,
    Body(dto): Body<FaceUpdate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(edit::reassign(&mut state.db(), &state.jobs, &auth, id, dto).await?))
}

async fn merge_into(
    State(state): State<AppState>,
    auth: Auth<perm::PersonMerge>,
    Id(id): Id,
    Body(dto): Body<MergePerson>,
) -> ApiResult<Json<Value>> {
    Ok(Json(merge::merge_into(&mut state.db(), &state.jobs, &auth, id, dto).await?))
}

async fn face_suggestions(
    State(state): State<AppState>,
    auth: Auth<perm::PersonUpdate>,
    Id(id): Id,
    Query(dto): Query<SuggestionPage>,
) -> ApiResult<Json<Value>> {
    Ok(Json(suggestions::list(&mut state.db(), &auth, id, dto).await?))
}

async fn confirm_suggestion(
    State(state): State<AppState>,
    auth: Auth<perm::PersonUpdate>,
    Params(params): Params<SuggestionParams>,
) -> ApiResult<Json<Value>> {
    Ok(Json(suggestions::confirm(&mut state.db(), &state.jobs, &auth, params).await?))
}

async fn reject_suggestion(
    State(state): State<AppState>,
    auth: Auth<perm::PersonUpdate>,
    Params(params): Params<SuggestionParams>,
) -> ApiResult<Json<Value>> {
    Ok(Json(suggestions::mark(&mut state.db(), &auth, params, "rejected").await?))
}

async fn ignore_suggestion(
    State(state): State<AppState>,
    auth: Auth<perm::PersonUpdate>,
    Params(params): Params<SuggestionParams>,
) -> ApiResult<Json<Value>> {
    Ok(Json(suggestions::mark(&mut state.db(), &auth, params, "ignored").await?))
}

const DENIED: &str = "Not found or no person.read access";

/// `getThumbnail`: owners and viewers through a space, never a crop of a locked photo
/// unless the owner unlocked their session.
async fn thumbnail(
    State(state): State<AppState>,
    auth: Auth<perm::PersonRead>,
    Id(id): Id,
    request: Request,
) -> ApiResult<Response> {
    let mut db = state.db();
    let ids = std::collections::HashSet::from([id]);
    let is_owner = access::person_owner(&mut db, auth.user.id, &ids).await?.contains(&id);
    if !is_owner && !access::person_space(&mut db, auth.user.id, &ids, false).await?.contains(&id) {
        return Err(ApiError::bad_request(DENIED));
    }
    let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
    if !(is_owner && elevated) && !access::person_unlocked_thumbnail(&mut db, &ids).await?.contains(&id) {
        return Err(ApiError::bad_request(DENIED));
    }

    let mut sql = Sql::default();
    let group = sql.param(id);
    sql.push(&format!(
        r#"select "thumbnailPath" from "person" where "person"."personGroupId" = {group}::uuid limit 1"#
    ));
    let path = sql.text(&mut db).await?.filter(|p| !p.is_empty()).ok_or_else(ApiError::not_found)?;
    let options = SendFile {
        content_type: Some(media::lookup(&path)),
        cache_control: PRIVATE_WITHOUT_CACHE,
        file_name: None,
        disposition: "inline",
    };
    send_file(std::path::Path::new(&path), request, options).await
}
