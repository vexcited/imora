use axum::{
    Json, Router,
    extract::{Request, State},
    http::StatusCode,
    response::Response,
    routing::get,
};
use serde_json::Value;

use imora_assets::asset_files::{self, AssetFileSearch};
use imora_core::{
    auth::{Auth, perm},
    error::ApiResult,
    http::{
        Id, Query,
        files::{PRIVATE_WITH_CACHE, SendFile, send_file},
    },
    state::AppState,
};
use imora_media as media;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(search))
        .route("/{id}", get(get_one).delete(delete))
        .route("/{id}/download", get(download))
}

async fn search(
    State(state): State<AppState>,
    auth: Auth<perm::AssetFileRead>,
    Query(query): Query<AssetFileSearch>,
) -> ApiResult<Json<Value>> {
    Ok(Json(asset_files::search(&mut state.db(), &auth, query).await?))
}

async fn get_one(State(state): State<AppState>, auth: Auth<perm::AssetFileRead>, Id(id): Id) -> ApiResult<Json<Value>> {
    Ok(Json(asset_files::get(&mut state.db(), &auth, id).await?))
}

async fn delete(State(state): State<AppState>, auth: Auth<perm::AssetFileDelete>, Id(id): Id) -> ApiResult<StatusCode> {
    asset_files::delete(&state, &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn download(
    State(state): State<AppState>,
    auth: Auth<perm::AssetFileDownload>,
    Id(id): Id,
    request: Request,
) -> ApiResult<Response> {
    let path = asset_files::download(&mut state.db(), &auth, id).await?;
    let name = format!("{}{}", media::file_stem(&path), media::extension(&path));
    let options = SendFile {
        content_type: Some(media::lookup(&path)),
        cache_control: PRIVATE_WITH_CACHE,
        file_name: Some(&name),
        disposition: "inline",
    };
    send_file(std::path::Path::new(&path), request, options).await
}
