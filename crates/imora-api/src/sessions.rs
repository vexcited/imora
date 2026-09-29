use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post, put},
};
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;
use uuid::Uuid;

use imora_core::{
    auth::{Auth, crypto, perm},
    db::{NewSession, Session},
    dto::SessionResponse,
    error::{ApiError, ApiResult, ok},
    http::{Body, Dto, Id, Validator},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create).delete(delete_all))
        .route("/{id}", put(update).patch(update).delete(delete))
        .route("/{id}/lock", post(lock))
}

/// loads a session of the current user, the error mirrors immich access checks.
async fn owned(db: &mut imora_core::db::Db, user_id: Uuid, id: Uuid, permission: &str) -> ApiResult<Session> {
    Session::find(db, id)
        .await?
        .filter(|session| session.user_id == user_id)
        .ok_or_else(|| ApiError::bad_request(format!("Not found or no {permission} access")))
}

async fn list(State(state): State<AppState>, auth: Auth<perm::SessionRead>) -> ApiResult<Json<Vec<SessionResponse>>> {
    let mut db = state.db();
    let now = Timestamp::now();
    let current = auth.session.as_ref().map(|s| s.id);

    let mut sessions: Vec<_> = Session::by_user(&mut db, auth.user.id)
        .await?
        .into_iter()
        .filter(|s| s.expires_at.is_none_or(|expires_at| expires_at > now))
        .collect();
    sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_at));

    ok(sessions.iter().map(|s| SessionResponse::new(s, current)).collect())
}

struct CreateSession {
    duration: Option<i64>,
    device_type: Option<String>,
    device_os: Option<String>,
}

impl Dto for CreateSession {
    fn validate(v: &mut Validator) -> Self {
        Self {
            duration: v.optional_int_min("duration", 1),
            device_type: v.optional_string("deviceType"),
            device_os: v.optional_string("deviceOS"),
        }
    }
}

#[derive(Serialize)]
struct SessionCreated {
    #[serde(flatten)]
    session: SessionResponse,
    token: String,
}

async fn create(
    State(state): State<AppState>,
    auth: Auth<perm::SessionCreate>,
    Body(body): Body<CreateSession>,
) -> ApiResult<(StatusCode, Json<SessionCreated>)> {
    let parent = auth
        .session
        .as_ref()
        .ok_or_else(|| ApiError::bad_request("This endpoint can only be used with a session token"))?;

    let mut db = state.db();
    let token = crypto::random_token();
    let expires_at = body.duration.map(|d| Timestamp::now() + SignedDuration::from_secs(d));

    let session = Session::create(
        &mut db,
        &NewSession {
            token: &crypto::sha256(&token),
            user_id: auth.user.id,
            parent_id: Some(parent.id),
            device_type: body.device_type.as_deref().unwrap_or_default(),
            device_os: body.device_os.as_deref().unwrap_or_default(),
            app_version: None,
            expires_at,
            oauth_sid: None,
            oauth_bearer_token: None,
        },
    )
    .await?;

    Ok((StatusCode::CREATED, Json(SessionCreated { session: SessionResponse::new(&session, None), token })))
}

async fn delete_all(State(state): State<AppState>, auth: Auth<perm::SessionDelete>) -> ApiResult<StatusCode> {
    let mut db = state.db();
    let current = auth.session.as_ref().map(|s| s.id);

    for session in Session::by_user(&mut db, auth.user.id).await? {
        if Some(session.id) != current {
            Session::delete(&mut db, session.id).await?;
        }
    }

    Ok(StatusCode::NO_CONTENT)
}

struct UpdateSession {
    is_pending_sync_reset: Option<bool>,
}

impl Dto for UpdateSession {
    fn validate(v: &mut Validator) -> Self {
        Self { is_pending_sync_reset: v.optional_bool("isPendingSyncReset") }
    }
}

async fn update(
    State(state): State<AppState>,
    auth: Auth<perm::SessionUpdate>,
    Id(id): Id,
    Body(body): Body<UpdateSession>,
) -> ApiResult<Json<SessionResponse>> {
    let Some(is_pending_sync_reset) = body.is_pending_sync_reset else {
        return Err(ApiError::bad_request("No fields to update"));
    };

    let mut db = state.db();
    let session = owned(&mut db, auth.user.id, id, "session.update").await?;
    let session = Session::set_pending_sync_reset(&mut db, session.id, is_pending_sync_reset).await?;

    ok(SessionResponse::new(&session, None))
}

async fn delete(State(state): State<AppState>, auth: Auth<perm::SessionDelete>, Id(id): Id) -> ApiResult<StatusCode> {
    let mut db = state.db();
    let session = owned(&mut db, auth.user.id, id, "authDevice.delete").await?;
    Session::delete(&mut db, session.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn lock(State(state): State<AppState>, auth: Auth<perm::SessionLock>, Id(id): Id) -> ApiResult<StatusCode> {
    let mut db = state.db();
    let session = owned(&mut db, auth.user.id, id, "session.lock").await?;
    Session::set_pin_expires_at(&mut db, session.id, None).await?;
    Ok(StatusCode::NO_CONTENT)
}
