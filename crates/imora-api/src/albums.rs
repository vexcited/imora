use axum::{
    Json, Router,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, put},
};
use serde_json::Value;
use uuid::Uuid;

use imora_core::{
    auth::{Auth, Shared, perm},
    error::ApiResult,
    http::{Body, Dto, Id, Params, Query, Validator, validate},
    state::AppState,
};
use imora_sharing::albums::{
    self, AddUsers, AlbumsAddAssets, BulkIds, CreateAlbum, GetAlbums, UpdateAlbum, UpdateAlbumUser,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(get_all).post(create))
        .route("/statistics", get(statistics))
        .route("/names", get(names))
        .route("/assets", put(add_assets_to_albums))
        .route("/{id}", get(get_one).patch(update).delete(delete))
        .route("/{id}/map-markers", get(map_markers))
        .route("/{id}/assets", put(add_assets).delete(remove_assets))
        .route("/{id}/users", put(add_users))
        .route("/{id}/user/{userId}", put(update_user).delete(remove_user))
}

/// `AlbumUserParamDto`, `userId` may be `me`.
struct AlbumUserParams {
    id: Uuid,
    user_id: String,
}

impl Dto for AlbumUserParams {
    fn validate(v: &mut Validator) -> Self {
        let id = v.uuid("id");
        let user_id = v.string("userId");
        v.refine("userId", user_id == "me" || validate::uuid_param(&user_id).is_ok(), "Must be a UUID v4 or \"me\"");
        Self { id, user_id }
    }
}

async fn get_all(
    State(state): State<AppState>,
    auth: Auth<perm::AlbumRead>,
    Query(query): Query<GetAlbums>,
) -> ApiResult<Json<Value>> {
    Ok(Json(albums::get_all(&mut state.db(), &auth, query).await?))
}

async fn create(
    State(state): State<AppState>,
    auth: Auth<perm::AlbumCreate>,
    Body(dto): Body<CreateAlbum>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(albums::create(&state, &auth, dto).await?)))
}

async fn statistics(State(state): State<AppState>, auth: Auth<perm::AlbumStatistics>) -> ApiResult<Json<Value>> {
    Ok(Json(albums::statistics(&mut state.db(), &auth).await?))
}

async fn names(State(state): State<AppState>, auth: Auth) -> ApiResult<Json<Value>> {
    Ok(Json(albums::names(&mut state.db(), &auth).await?))
}

async fn get_one(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AlbumRead>>,
    Id(id): Id,
) -> ApiResult<Json<Value>> {
    Ok(Json(albums::get(&mut state.db(), &auth, id).await?))
}

async fn update(
    State(state): State<AppState>,
    auth: Auth<perm::AlbumUpdate>,
    Id(id): Id,
    Body(dto): Body<UpdateAlbum>,
) -> ApiResult<Json<Value>> {
    Ok(Json(albums::update(&mut state.db(), &auth, id, dto).await?))
}

async fn delete(State(state): State<AppState>, auth: Auth<perm::AlbumDelete>, Id(id): Id) -> ApiResult<StatusCode> {
    albums::delete(&mut state.db(), &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn map_markers(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AlbumRead>>,
    Id(id): Id,
) -> ApiResult<Response> {
    let body = albums::map_markers(&mut state.db(), &auth, id).await?;
    Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response())
}

async fn add_assets(
    State(state): State<AppState>,
    auth: Auth<perm::AlbumAssetCreate>,
    Id(id): Id,
    Body(dto): Body<BulkIds>,
) -> ApiResult<Json<Value>> {
    Ok(Json(albums::add_assets(&state, &auth, id, dto).await?))
}

async fn add_assets_to_albums(
    State(state): State<AppState>,
    auth: Auth<perm::AlbumAssetCreate>,
    Body(dto): Body<AlbumsAddAssets>,
) -> ApiResult<Json<Value>> {
    Ok(Json(albums::add_assets_to_albums(&state, &auth, dto).await?))
}

async fn remove_assets(
    State(state): State<AppState>,
    auth: Auth<perm::AlbumAssetDelete>,
    Id(id): Id,
    Body(dto): Body<BulkIds>,
) -> ApiResult<Json<Value>> {
    Ok(Json(albums::remove_assets(&state, &auth, id, dto).await?))
}

async fn add_users(
    State(state): State<AppState>,
    auth: Auth<perm::AlbumUserCreate>,
    Id(id): Id,
    Body(dto): Body<AddUsers>,
) -> ApiResult<Json<Value>> {
    Ok(Json(albums::add_users(&state, &auth, id, dto).await?))
}

async fn update_user(
    State(state): State<AppState>,
    auth: Auth<perm::AlbumUserUpdate>,
    Params(params): Params<AlbumUserParams>,
    Body(dto): Body<UpdateAlbumUser>,
) -> ApiResult<StatusCode> {
    albums::update_user(&mut state.db(), &auth, params.id, &params.user_id, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_user(
    State(state): State<AppState>,
    auth: Auth<perm::AlbumUserDelete>,
    Params(params): Params<AlbumUserParams>,
) -> ApiResult<StatusCode> {
    albums::remove_user(&mut state.db(), &auth, params.id, &params.user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
