use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    auth::{Auth, crypto, is_granted, perm, permissions},
    db::ApiKey,
    dto::iso,
    error::{ApiError, ApiResult, ok},
    http::{Body, Dto, Id, Validator},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/me", get(me))
        .route("/{id}", get(get_one).put(update).patch(update).delete(delete))
        .route("/{id}/rotate", post(rotate))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiKeyResponse {
    id: Uuid,
    name: String,
    created_at: String,
    updated_at: String,
    permissions: Vec<String>,
}

impl From<&ApiKey> for ApiKeyResponse {
    fn from(key: &ApiKey) -> Self {
        Self {
            id: key.id,
            name: key.name.clone(),
            created_at: iso(key.created_at),
            updated_at: iso(key.updated_at),
            permissions: key.permissions.clone(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiKeyCreated {
    #[serde(flatten)]
    key: ApiKeyResponse,
    secret: String,
    api_key: ApiKeyResponse,
}

impl ApiKeyCreated {
    fn new(key: &ApiKey, secret: String) -> Self {
        Self { key: key.into(), secret, api_key: key.into() }
    }
}

/// an api key may only hand out permissions it holds itself.
fn check_grant(auth: &Auth<impl crate::auth::Requirement>, requested: &[String], message: &str) -> ApiResult<()> {
    match &auth.api_key {
        Some(current) if !is_granted(requested, &current.permissions) => Err(ApiError::bad_request(message)),
        _ => Ok(()),
    }
}

async fn owned(db: &mut toasty::Db, user_id: Uuid, id: Uuid) -> ApiResult<ApiKey> {
    ApiKey::filter_by_id(id)
        .first()
        .exec(db)
        .await?
        .filter(|key| key.user_id == user_id)
        .ok_or_else(|| ApiError::bad_request("API Key not found"))
}

async fn list(State(state): State<AppState>, auth: Auth<perm::ApiKeyRead>) -> ApiResult<Json<Vec<ApiKeyResponse>>> {
    let mut db = state.db();
    let mut keys = ApiKey::filter_by_user_id(auth.user.id).exec(&mut db).await?;
    keys.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    ok(keys.iter().map(ApiKeyResponse::from).collect())
}

struct CreateApiKey {
    name: Option<String>,
    permissions: Vec<String>,
}

impl Dto for CreateApiKey {
    fn validate(v: &mut Validator) -> Self {
        Self {
            name: v.optional_string("name"),
            permissions: v.enum_array("permissions", permissions::ALL, false).unwrap_or_default(),
        }
    }
}

async fn create(
    State(state): State<AppState>,
    auth: Auth<perm::ApiKeyCreate>,
    Body(body): Body<CreateApiKey>,
) -> ApiResult<(StatusCode, Json<ApiKeyCreated>)> {
    check_grant(&auth, &body.permissions, "Cannot grant permissions you do not have")?;

    let mut db = state.db();
    let secret = crypto::random_token();
    let key = toasty::create!(ApiKey {
        name: body.name.filter(|n| !n.is_empty()).unwrap_or_else(|| "API Key".into()),
        key: crypto::sha256(&secret),
        user_id: auth.user.id,
        permissions: body.permissions,
    })
    .exec(&mut db)
    .await?;

    Ok((StatusCode::CREATED, Json(ApiKeyCreated::new(&key, secret))))
}

async fn me(State(state): State<AppState>, auth: Auth<perm::Any>) -> ApiResult<Json<ApiKeyResponse>> {
    let current = auth.api_key.as_ref().ok_or_else(|| ApiError::forbidden("Not authenticated with an API Key"))?;
    let mut db = state.db();
    let key = owned(&mut db, auth.user.id, current.id).await?;
    ok(ApiKeyResponse::from(&key))
}

async fn get_one(
    State(state): State<AppState>,
    auth: Auth<perm::ApiKeyRead>,
    Id(id): Id,
) -> ApiResult<Json<ApiKeyResponse>> {
    let mut db = state.db();
    let key = owned(&mut db, auth.user.id, id).await?;
    ok(ApiKeyResponse::from(&key))
}

struct UpdateApiKey {
    name: Option<String>,
    permissions: Option<Vec<String>>,
}

impl Dto for UpdateApiKey {
    fn validate(v: &mut Validator) -> Self {
        Self { name: v.optional_string("name"), permissions: v.enum_array("permissions", permissions::ALL, true) }
    }
}

async fn update(
    State(state): State<AppState>,
    auth: Auth<perm::ApiKeyUpdate>,
    Id(id): Id,
    Body(body): Body<UpdateApiKey>,
) -> ApiResult<Json<ApiKeyResponse>> {
    let mut db = state.db();
    let mut key = owned(&mut db, auth.user.id, id).await?;

    if let Some(permissions) = &body.permissions {
        check_grant(&auth, permissions, "Cannot grant permissions you do not have")?;
    }

    // gallery builds an update without columns, which the database rejects.
    if body.name.is_none() && body.permissions.is_none() {
        return Err(ApiError::internal("api key update without fields"));
    }

    let name = body.name.unwrap_or_else(|| key.name.clone());
    let permissions = body.permissions.unwrap_or_else(|| key.permissions.clone());
    toasty::update!(key { name, permissions }).exec(&mut db).await?;

    ok(ApiKeyResponse::from(&key))
}

async fn rotate(
    State(state): State<AppState>,
    auth: Auth<perm::ApiKeyRotate>,
    Id(id): Id,
) -> ApiResult<(StatusCode, Json<ApiKeyCreated>)> {
    let mut db = state.db();
    let mut key = owned(&mut db, auth.user.id, id).await?;
    check_grant(&auth, &key.permissions, "Cannot rotate an API Key with permissions you do not have")?;

    let secret = crypto::random_token();
    toasty::update!(key { key: crypto::sha256(&secret) }).exec(&mut db).await?;

    Ok((StatusCode::CREATED, Json(ApiKeyCreated::new(&key, secret))))
}

async fn delete(State(state): State<AppState>, auth: Auth<perm::ApiKeyDelete>, Id(id): Id) -> ApiResult<StatusCode> {
    let mut db = state.db();
    let key = owned(&mut db, auth.user.id, id).await?;
    key.delete().exec(&mut db).await?;
    Ok(StatusCode::NO_CONTENT)
}
