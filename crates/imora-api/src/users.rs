use axum::{
    Json, Router,
    extract::{Request, State},
    response::Response,
    routing::get,
};

use imora_admin::admin_users::{self, UpdateMe};
use imora_assets::profile_image;
use imora_core::{
    auth::{Auth, perm},
    db::User,
    dto::{UserAdminResponse, UserResponse},
    error::{ApiError, ApiResult, ok},
    http::{
        Body, Id,
        files::{SendFile, send_file},
    },
    preferences::{self, PreferencesUpdate},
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
        .route("/me/onboarding", get(my_onboarding).put(set_my_onboarding).delete(delete_my_onboarding))
        .route("/profile-image", axum::routing::post(create_profile_image).delete(delete_profile_image))
        .route("/{id}", get(get_user))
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
    let config = SystemConfig::load_cached(&mut db).await?;
    let mut list: Vec<User> = if auth.user.is_admin || config.server.public_users {
        User::all(&mut db).await?.into_iter().filter(|user| user.deleted_at.is_none()).collect()
    } else {
        vec![auth.user.clone()]
    };
    list.sort_by_key(|user| std::cmp::Reverse(user.created_at));
    ok(list.iter().map(UserResponse::from).collect())
}

async fn me(State(state): State<AppState>, auth: Auth<perm::UserRead>) -> ApiResult<Json<UserAdminResponse>> {
    let mut db = state.db();
    let license = users::license(&mut db, auth.user.id).await?;
    ok(UserAdminResponse::new(&auth.user, license))
}

/// `getUser`: gallery's `findOrFail` without deleted users.
async fn get_user(State(state): State<AppState>, _: Auth<perm::UserRead>, Id(id): Id) -> ApiResult<Json<UserResponse>> {
    let user = User::find(&mut state.db(), id)
        .await?
        .filter(|user| user.deleted_at.is_none())
        .ok_or_else(|| ApiError::bad_request("User not found"))?;
    ok(UserResponse::from(&user))
}

async fn profile_image(
    State(state): State<AppState>,
    _: Auth<perm::UserProfileImageRead>,
    Id(id): Id,
    request: Request,
) -> ApiResult<Response> {
    let mut db = state.db();
    let user = User::find(&mut db, id)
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
    imora_core::http::Query(query): imora_core::http::Query<imora_admin::server_stats::CalendarHeatmap>,
) -> ApiResult<Json<serde_json::Value>> {
    Ok(Json(imora_admin::server_stats::calendar_heatmap(&mut state.db(), auth.user.id, query).await?))
}

/// `createProfileImage`: multer's single `file` field, without a file pipe.
async fn create_profile_image(State(state): State<AppState>, request: Request) -> ApiResult<Response> {
    use axum::{extract::FromRequestParts, http::StatusCode, response::IntoResponse};

    use imora_upload::{PROFILE_DATA, ProfileStorage, multer};

    let (mut parts, body) = request.into_parts();
    let multipart = multer::is_multipart(&parts.headers);
    let body = if multipart {
        Some(body)
    } else {
        imora_core::http::body::read(&parts.headers, body).await?;
        None
    };
    let auth = Auth::<perm::UserProfileImageUpdate>::from_request_parts(&mut parts, &state).await?;

    let form = match body {
        Some(body) => {
            let mut storage = ProfileStorage { state: &state, auth: &auth };
            multer::parse(&parts.headers, body, &[(PROFILE_DATA, 1)], &mut storage).await?
        }
        None => None,
    };
    let Some(file) = form.as_ref().and_then(|form| form.files.get(PROFILE_DATA)).and_then(|list| list.first()) else {
        return Err(ApiError::internal("Cannot read properties of undefined (reading 'path')"));
    };

    let response = profile_image::create(&state, auth.user.id, &file.path).await?;
    Ok((StatusCode::CREATED, Json(response)).into_response())
}

/// `deleteProfileImage`.
async fn delete_profile_image(
    State(state): State<AppState>,
    auth: Auth<perm::UserProfileImageDelete>,
) -> ApiResult<axum::http::StatusCode> {
    profile_image::delete(&state, auth.user.id).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `getOnboarding`: the flag of the `onboarding` metadata, false without one.
async fn my_onboarding(
    State(state): State<AppState>,
    auth: Auth<perm::UserOnboardingRead>,
) -> ApiResult<Json<serde_json::Value>> {
    let mut sql = imora_core::db::raw::Sql::default();
    let user = sql.param(auth.user.id);
    sql.push(&format!(
        r#"select (value -> 'isOnboarded')::text from user_metadata where "userId" = {user}::uuid and key = 'onboarding'"#
    ));
    let flag = sql.text(&mut state.db()).await?;
    Ok(Json(serde_json::json!({ "isOnboarded": flag.as_deref() == Some("true") })))
}

async fn set_my_onboarding(
    State(state): State<AppState>,
    auth: Auth<perm::UserOnboardingUpdate>,
    Body(dto): Body<crate::system_metadata::Onboarding>,
) -> ApiResult<Json<serde_json::Value>> {
    let value = serde_json::json!({ "isOnboarded": dto.is_onboarded });
    let mut sql = imora_core::db::raw::Sql::default();
    let (user, stored) = (sql.param(auth.user.id), sql.param(&value));
    sql.push(&format!(
        r#"insert into user_metadata ("userId", key, value) values ({user}::uuid, 'onboarding', {stored}::jsonb)
          on conflict ("userId", key) do update set key = 'onboarding', value = {stored}::jsonb returning key"#
    ));
    sql.text(&mut state.db()).await?;
    Ok(Json(value))
}

async fn delete_my_onboarding(
    State(state): State<AppState>,
    auth: Auth<perm::UserOnboardingDelete>,
) -> ApiResult<axum::http::StatusCode> {
    let mut sql = imora_core::db::raw::Sql::default();
    let user = sql.param(auth.user.id);
    sql.push(&format!(r#"delete from user_metadata where "userId" = {user}::uuid and key = 'onboarding'"#));
    sql.execute(&mut state.db()).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
