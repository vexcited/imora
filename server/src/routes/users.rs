use axum::{
    Json, Router,
    extract::{Request, State},
    response::Response,
    routing::get,
};

use crate::{
    admin_users::{self, UpdateMe},
    auth::{Auth, perm},
    db::User,
    dto::{UserAdminResponse, UserResponse},
    error::{ApiError, ApiResult, ok},
    http::Body,
    http::Id,
    media::{SendFile, send_file},
    preferences::{self, PreferencesUpdate},
    profile_image,
    state::AppState,
    system_config::SystemConfig,
    users,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(search))
        .route("/me", get(me).put(update_me).patch(update_me))
        .route("/me/calendar-heatmap", get(my_calendar_heatmap))
        .route("/me/preferences", get(my_preferences).put(update_my_preferences).patch(update_my_preferences))
        .route("/{id}/profile-image", get(profile_image))
}

async fn update_me(
    State(state): State<AppState>,
    auth: Auth<perm::UserUpdate>,
    Body(dto): Body<UpdateMe>,
) -> ApiResult<Json<serde_json::Value>> {
    ok(admin_users::update_me(&mut state.db(), &auth, dto).await?)
}

async fn my_preferences(
    State(state): State<AppState>,
    auth: Auth<perm::UserPreferenceRead>,
) -> ApiResult<Json<serde_json::Value>> {
    ok(preferences::get(&mut state.db(), auth.user.id).await?)
}

async fn update_my_preferences(
    State(state): State<AppState>,
    auth: Auth<perm::UserPreferenceUpdate>,
    Body(dto): Body<PreferencesUpdate>,
) -> ApiResult<Json<serde_json::Value>> {
    ok(preferences::update(&mut state.db(), auth.user.id, dto).await?)
}

/// `searchUsers`: everyone when users are public or the caller is an admin, else only the caller.
async fn search(State(state): State<AppState>, auth: Auth<perm::UserRead>) -> ApiResult<Json<Vec<UserResponse>>> {
    let mut db = state.db();
    let config = SystemConfig::load(&mut db).await?;
    let mut list: Vec<User> = if auth.user.is_admin || config.server.public_users {
        User::all().exec(&mut db).await?.into_iter().filter(|user| user.deleted_at.is_none()).collect()
    } else {
        vec![auth.user.clone()]
    };
    list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    ok(list.iter().map(UserResponse::from).collect())
}

async fn me(State(state): State<AppState>, auth: Auth<perm::UserRead>) -> ApiResult<Json<UserAdminResponse>> {
    let mut db = state.db();
    let license = users::license(&mut db, auth.user.id).await?;
    ok(UserAdminResponse::new(&auth.user, license))
}

async fn profile_image(
    State(state): State<AppState>,
    _: Auth<perm::UserProfileImageRead>,
    Id(id): Id,
    request: Request,
) -> ApiResult<Response> {
    let mut db = state.db();
    let user = User::filter_by_id(id)
        .first()
        .exec(&mut db)
        .await?
        .filter(|user| user.deleted_at.is_none() && !user.profile_image_path.is_empty())
        .ok_or_else(ApiError::not_found)?;

    let path = profile_image::resolve(&state.config.media_location, &user.profile_image_path);
    let options =
        SendFile { content_type: None, cache_control: "public, max-age=0", file_name: None, disposition: "inline" };
    send_file(&path, request, options).await
}

async fn my_calendar_heatmap(
    State(state): State<AppState>,
    auth: Auth<perm::UserRead>,
    crate::http::Query(query): crate::http::Query<crate::server_stats::CalendarHeatmap>,
) -> ApiResult<Json<serde_json::Value>> {
    Ok(Json(crate::server_stats::calendar_heatmap(&mut state.db(), auth.user.id, query).await?))
}
