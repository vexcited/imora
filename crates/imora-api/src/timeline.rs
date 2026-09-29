use axum::{
    Router,
    extract::State,
    http::header,
    response::{IntoResponse, Response},
    routing::get,
};

use imora_core::{
    auth::{Auth, Shared, perm},
    error::ApiResult,
    http::Query,
    state::AppState,
};
use imora_library::timeline::{self, TimeBucketAssetQuery, TimeBucketCoverQuery, TimeBucketQuery};

pub fn router() -> Router<AppState> {
    Router::new().route("/buckets", get(buckets)).route("/bucket", get(bucket)).route("/bucket-covers", get(covers))
}

/// the json is built by postgres, gallery sends it as is.
fn json(body: String) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], body).into_response()
}

async fn buckets(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetRead>>,
    Query(query): Query<TimeBucketQuery>,
) -> ApiResult<Response> {
    Ok(json(timeline::buckets(&mut state.db(), &auth, query).await?))
}

async fn bucket(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetRead>>,
    Query(query): Query<TimeBucketAssetQuery>,
) -> ApiResult<Response> {
    Ok(json(timeline::bucket(&mut state.db(), &auth, query).await?))
}

async fn covers(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetRead>>,
    Query(query): Query<TimeBucketCoverQuery>,
) -> ApiResult<Response> {
    Ok(json(timeline::covers(&mut state.db(), &auth, query).await?))
}
