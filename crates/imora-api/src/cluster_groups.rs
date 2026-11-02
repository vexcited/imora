use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{delete, get, post},
};
use serde_json::{Value, json};

use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::{Body, Id},
    socket::events,
    state::AppState,
};
use imora_people::cluster_groups::{self, RequestCreate};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/requests", get(requests))
        .route("/requests/{id}/accept", post(accept))
        .route("/requests/{id}", delete(decline))
        .route("/{id}/requests", get(group_requests).put(create_request))
        .route("/{id}/users", get(users))
        .route("/{id}/regenerate-people", post(regenerate))
        .route("/{id}/leave", post(leave))
}

async fn requests(State(state): State<AppState>, auth: Auth<perm::ClusterGroupRequestRead>) -> ApiResult<Json<Value>> {
    Ok(Json(cluster_groups::requests(&mut state.db(), &auth).await?))
}

async fn accept(
    State(state): State<AppState>,
    auth: Auth<perm::ClusterGroupRequestCreate>,
    Id(id): Id,
) -> ApiResult<StatusCode> {
    cluster_groups::accept(&mut state.db(), &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn decline(
    State(state): State<AppState>,
    auth: Auth<perm::ClusterGroupRequestDelete>,
    Id(id): Id,
) -> ApiResult<StatusCode> {
    cluster_groups::delete_request(&mut state.db(), &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn group_requests(
    State(state): State<AppState>,
    auth: Auth<perm::ClusterGroupRequestRead>,
    Id(id): Id,
) -> ApiResult<Json<Value>> {
    Ok(Json(cluster_groups::group_requests(&mut state.db(), &auth, id).await?))
}

async fn users(
    State(state): State<AppState>,
    auth: Auth<perm::ClusterGroupRead>,
    Id(id): Id,
) -> ApiResult<Json<Value>> {
    Ok(Json(cluster_groups::users(&mut state.db(), &auth, id).await?))
}

/// `createClusterGroupRequest`: 201 for a new invite, 200 for one that existed. a new one notifies the invited user,
/// upstream's `onClusterGroupRequest`.
async fn create_request(
    State(state): State<AppState>,
    auth: Auth<perm::ClusterGroupRequestCreate>,
    Id(id): Id,
    Body(dto): Body<RequestCreate>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let mut db = state.db();
    let (inserted, request) = cluster_groups::create_request(&mut db, &auth, id, dto).await?;
    if inserted && let Some(user) = request["userId"].as_str().and_then(|id| id.parse().ok()) {
        let description = format!("{} asked you to join their cluster group", auth.user.name);
        let data = json!({ "clusterGroupId": id });
        let notification = imora_sharing::notifications::insert(
            &mut db,
            user,
            "ClusterGroupRequest",
            "info",
            "Cluster Group Request",
            Some(&description),
            Some(&data),
        )
        .await?;
        events::notification(&state, user, notification);
    }
    Ok((if inserted { StatusCode::CREATED } else { StatusCode::OK }, Json(request)))
}

async fn regenerate(
    State(state): State<AppState>,
    auth: Auth<perm::ClusterGroupAdmin>,
    Id(id): Id,
) -> ApiResult<StatusCode> {
    cluster_groups::regenerate(&mut state.db(), &state.jobs, &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn leave(
    State(state): State<AppState>,
    auth: Auth<perm::ClusterGroupLeave>,
    Id(id): Id,
) -> ApiResult<StatusCode> {
    cluster_groups::leave(&mut state.db(), &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
