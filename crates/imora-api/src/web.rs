use std::path::Path;

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::get,
};
use tower_http::services::{ServeDir, ServeFile};

use imora_core::{auth, state::AppState, system_config::SystemConfig};
use imora_sharing::shared_links;

/// serves the built web app, unknown paths get `index.html` for client routing.
pub fn router(root: &Path) -> Router<AppState> {
    let index = ServeFile::new(root.join("index.html"));
    let html = std::fs::read_to_string(root.join("index.html")).unwrap_or_default();
    let page = move |state: State<AppState>, headers: HeaderMap, uri: Uri| {
        let html = html.clone();
        async move { share_page(state, headers, uri, html).await }
    };
    Router::new()
        .route("/share/{*rest}", get(page.clone()))
        .route("/s/{*rest}", get(page))
        .fallback_service(ServeDir::new(root).fallback(index))
}

/// `MaintenanceWorkerService.ssr`: files as usual, `/maintenance` pages get the app, every other page
/// is sent to `/maintenance?continue=<path>`, and what is not a page falls through to the 404.
pub fn maintenance_router(root: &Path) -> Router<AppState> {
    let html = std::fs::read_to_string(root.join("index.html")).unwrap_or_default();
    let page = move |method: axum::http::Method, headers: HeaderMap, uri: Uri| {
        let html = html.clone();
        async move {
            let url = uri.path_and_query().map_or(uri.path(), |p| p.as_str());
            let excluded = ["/.well-known/immich", "/custom.css", "/favicon.ico"].iter().any(|p| url.starts_with(p));
            if url.starts_with("/api") || method != axum::http::Method::GET || excluded {
                return imora_core::http::middleware::not_found(method, axum::extract::OriginalUri(uri)).await;
            }
            if !url.starts_with("/maintenance") {
                let query =
                    url::form_urlencoded::Serializer::new(String::new()).append_pair("continue", uri.path()).finish();
                return crate::assets::express_redirect(
                    StatusCode::FOUND,
                    &headers,
                    &method,
                    &format!("/maintenance?{query}"),
                );
            }
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store")],
                html,
            )
                .into_response()
        }
    };
    Router::new().fallback_service(ServeDir::new(root).fallback(axum::routing::any(page)))
}

/// lodash `escape`.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// gallery's `ssr`: the page of a shared link carries open graph tags, invalid links are a 404.
async fn share_page(State(state): State<AppState>, headers: HeaderMap, uri: Uri, index: String) -> Response {
    let path = uri.path_and_query().map_or(uri.path(), |p| p.as_str());
    let (key, slug) = match (path.strip_prefix("/share/"), path.strip_prefix("/s/")) {
        (Some(key), _) => (Some(key.to_string()), None),
        (_, Some(slug)) => (None, Some(slug.to_string())),
        _ => (None, None),
    };

    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let protocol = header("x-forwarded-proto").and_then(|p| p.split(',').next()).unwrap_or("http").trim().to_string();
    let host = header("x-forwarded-host").or_else(|| header("host")).map(str::to_string);

    let mut status = StatusCode::OK;
    let mut html = index.clone();
    let tags = async {
        let auth = auth::shared_link_auth(&state, key.as_deref(), slug.as_deref()).await?;
        let mut db = state.db();
        let config = SystemConfig::load_cached(&mut db).await?;
        let domain = if config.server.external_domain.is_empty() {
            host.map_or_else(|| "https://my.immich.app".into(), |host| format!("{protocol}://{host}"))
        } else {
            config.server.external_domain.clone()
        };
        shared_links::metadata_tags(&mut db, &auth, &domain).await
    };
    match tags.await {
        Ok(Some([title, description, image])) => {
            let (title, description, image) = (escape(&title), escape(&description), escape(&image));
            let tags = format!(
                r#"
    <meta name="description" content="{description}" />

    <!-- Facebook Meta Tags -->
    <meta property="og:type" content="website" />
    <meta property="og:title" content="{title}" />
    <meta property="og:description" content="{description}" />
    <meta property="og:image" content="{image}" />"#
            );
            html = index.replacen("<!-- metadata:tags -->", &tags, 1);
        }
        Ok(None) => {}
        Err(_) => status = StatusCode::NOT_FOUND,
    }

    (status, [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], html)
        .into_response()
}
