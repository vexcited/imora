use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use axum_extra::extract::CookieJar;
use serde_json::Value;

use imora_core::{
    auth::{
        Auth, LoginDetails, Shared,
        cookies::{self, SetCookies},
        perm,
    },
    error::ApiResult,
    http::{Body, Id, Query},
    state::AppState,
};
use imora_sharing::shared_links::{
    self, AssetIds, SharedLinkCreate, SharedLinkEdit, SharedLinkLogin, SharedLinkSearch,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(get_all).post(create))
        .route("/login", post(login))
        .route("/me", get(me))
        .route("/{id}", get(get_one).patch(update).delete(remove))
        .route("/{id}/assets", axum::routing::put(add_assets).delete(remove_assets))
}

/// the tokens of the links a visitor unlocked, `immich_shared_link_token` split on commas.
fn tokens(headers: &HeaderMap) -> Vec<String> {
    let jar = CookieJar::from_headers(headers);
    let Some(cookie) = jar.get(cookies::SHARED_LINK_TOKEN) else {
        return Vec::new();
    };
    let value: String = url::form_urlencoded::parse(format!("v={}", cookie.value().replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    value.split(',').map(str::to_string).collect()
}

async fn get_all(
    State(state): State<AppState>,
    auth: Auth<perm::SharedLinkRead>,
    Query(query): Query<SharedLinkSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(shared_links::get_all(&mut state.db(), &auth, query).await?))
}

async fn login(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::All>>,
    details: LoginDetails,
    headers: HeaderMap,
    Body(dto): Body<SharedLinkLogin>,
) -> ApiResult<(StatusCode, SetCookies, Json<Value>)> {
    let (link, token) = shared_links::login(&mut state.db(), &auth, dto).await?;
    let mut all = tokens(&headers);
    if !all.contains(&token) {
        all.push(token);
    }
    let cookies = SetCookies::default().set(cookies::SHARED_LINK_TOKEN, Some(&all.join(",")), details.is_secure);
    Ok((StatusCode::CREATED, cookies, Json(link)))
}

async fn me(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::All>>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    Ok(Json(shared_links::get_mine(&mut state.db(), &auth, &tokens(&headers)).await?))
}

async fn get_one(
    State(state): State<AppState>,
    auth: Auth<perm::SharedLinkRead>,
    Id(id): Id,
) -> ApiResult<Json<Value>> {
    Ok(Json(shared_links::get(&mut state.db(), &auth, id).await?))
}

async fn create(
    State(state): State<AppState>,
    auth: Auth<perm::SharedLinkCreate>,
    Body(dto): Body<SharedLinkCreate>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(shared_links::create(&mut state.db(), &auth, dto).await?)))
}

async fn update(
    State(state): State<AppState>,
    auth: Auth<perm::SharedLinkUpdate>,
    Id(id): Id,
    Body(dto): Body<SharedLinkEdit>,
) -> ApiResult<Json<Value>> {
    Ok(Json(shared_links::update(&mut state.db(), &auth, id, dto).await?))
}

async fn remove(
    State(state): State<AppState>,
    auth: Auth<perm::SharedLinkDelete>,
    Id(id): Id,
) -> ApiResult<StatusCode> {
    shared_links::remove(&mut state.db(), &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn add_assets(
    State(state): State<AppState>,
    auth: Auth<perm::SharedLinkUpdate>,
    Id(id): Id,
    Body(dto): Body<AssetIds>,
) -> ApiResult<Json<Value>> {
    Ok(Json(shared_links::add_assets(&mut state.db(), &auth, id, dto).await?))
}

async fn remove_assets(
    State(state): State<AppState>,
    auth: Auth<perm::SharedLinkUpdate>,
    Id(id): Id,
    Body(dto): Body<AssetIds>,
) -> ApiResult<Json<Value>> {
    Ok(Json(shared_links::remove_assets(&mut state.db(), &auth, id, dto).await?))
}
