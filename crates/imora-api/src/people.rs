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
    auth::{Auth, perm},
    error::{ApiError, ApiResult},
    http::{
        Body, Id, Params, Payload, Query,
        files::{PRIVATE_WITHOUT_CACHE, SendFile, send_file},
    },
    state::AppState,
};
use imora_media as media;
use imora_people::{
    edit::{
        self, FaceUpdate, PeopleDelete, PeopleUpdate, PersonCreate, PersonDelete, PersonUpdate, RepresentativeFace,
    },
    list::{self, FacePage, PersonSearch},
    merge::{self, Detach, MergePerson, MergeScoped},
    sharing::{self, PeopleUsersUpsert, PersonUsersSearch},
    suggestions::{self, SuggestionPage, SuggestionParams},
    thumbnail,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(get_all).post(create).put(update_all).delete(delete_all))
        .route("/same-person", post(same_person))
        .route("/detach-profile", post(detach))
        .route("/statistics", get(statistics))
        .route("/face-statistics", get(face_statistics))
        .route("/merge", post(merge_people))
        .route("/users", get(users).put(upsert_users).delete(remove_users))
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
    Body(dto): Body<PeopleDelete>,
) -> ApiResult<StatusCode> {
    edit::delete_all(&mut state.db(), &state.jobs, &auth, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn users(
    State(state): State<AppState>,
    auth: Auth<perm::PersonRead>,
    Query(dto): Query<PersonUsersSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(sharing::users(&mut state.db(), &auth, dto).await?))
}

async fn upsert_users(
    State(state): State<AppState>,
    auth: Auth<perm::PersonUpdate>,
    Body(dto): Body<PeopleUsersUpsert>,
) -> ApiResult<StatusCode> {
    sharing::upsert(&mut state.db(), &auth, dto).await?;
    Ok(StatusCode::OK)
}

async fn remove_users(
    State(state): State<AppState>,
    auth: Auth<perm::PersonUpdate>,
    payload: Payload,
) -> ApiResult<StatusCode> {
    let items = sharing::parse_deletes(payload.0.as_ref())?;
    sharing::remove(&mut state.db(), &auth, items).await?;
    Ok(StatusCode::OK)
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

/// `PersonDeleteDto` defaults to `{}`, so the body may be left out.
async fn delete_one(
    State(state): State<AppState>,
    auth: Auth<perm::PersonDelete>,
    Id(id): Id,
    payload: Payload,
) -> ApiResult<StatusCode> {
    let user_id = match payload.0 {
        None => None,
        Some(_) => payload.parse::<PersonDelete>()?.user_id,
    };
    edit::delete_all(&mut state.db(), &state.jobs, &auth, PeopleDelete { ids: vec![id], user_id }).await?;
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

/// `getThumbnail`: the viewer's own portrait of the person, else one an owner who shared it with them has, upstream's
/// `getForThumbnail`, or for a viewer through a space the face owner's. never a crop of a locked photo unless the
/// viewer unlocked their session for their own.
async fn thumbnail(
    State(state): State<AppState>,
    auth: Auth<perm::PersonRead>,
    Id(id): Id,
    request: Request,
) -> ApiResult<Response> {
    let mut db = state.db();
    let path = list::thumbnail_path(&mut db, &auth, id).await?.ok_or_else(ApiError::not_found)?;
    let options = SendFile {
        content_type: Some(media::lookup(&path)),
        cache_control: PRIVATE_WITHOUT_CACHE,
        file_name: None,
        disposition: "inline",
    };
    send_file(std::path::Path::new(&path), request, options).await
}
