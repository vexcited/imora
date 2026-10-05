use std::path::{Path, PathBuf};

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::get,
};
use tower_http::services::{ServeDir, ServeFile};

use imora_core::{auth, state::AppState, system_config::SystemConfig};
use imora_sharing::shared_links;

/// the web app built into the binary, `web/dist` when it was compiled. a build without it has none.
#[derive(rust_embed::Embed)]
#[folder = "../../web/dist"]
#[allow_missing = true]
struct Embedded;

/// where the web app comes from: a folder, `IMORA_WEB_ROOT`, else the one built in.
#[derive(Clone)]
pub enum Web {
    Folder(PathBuf),
    Embedded,
}

impl Web {
    /// the folder when given, else the built in app when there is one.
    pub fn new(root: Option<&Path>) -> Option<Self> {
        match root {
            Some(root) => Some(Web::Folder(root.to_path_buf())),
            None => Embedded::get("index.html").is_some().then_some(Web::Embedded),
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Web::Folder(root) => format!("from {}", root.display()),
            Web::Embedded => "built in".into(),
        }
    }

    fn index(&self) -> String {
        match self {
            Web::Folder(root) => std::fs::read_to_string(root.join("index.html")).unwrap_or_default(),
            Web::Embedded => {
                Embedded::get("index.html").map(|f| String::from_utf8_lossy(&f.data).into_owned()).unwrap_or_default()
            }
        }
    }
}

/// the built in files, unknown paths falling back to `fallback`.
fn embedded<F, T>(fallback: F) -> Router<AppState>
where
    F: axum::handler::Handler<T, AppState>,
    T: 'static,
{
    Router::new().fallback(move |state: State<AppState>, request: axum::extract::Request| {
        let fallback = fallback.clone();
        async move {
            match embedded_file(request.method(), request.headers(), request.uri().path()) {
                Some(response) => response,
                None => fallback.call(request, state.0).await,
            }
        }
    })
}

/// a built in file, with its type, an etag from its hash and a long cache for vite's hashed assets.
fn embedded_file(method: &Method, headers: &HeaderMap, path: &str) -> Option<Response> {
    if method != Method::GET && method != Method::HEAD {
        return None;
    }
    let name = path.trim_start_matches('/');
    let file = Embedded::get(if name.is_empty() { "index.html" } else { name })?;
    let hash: String = file.metadata.sha256_hash()[..16].iter().map(|b| format!("{b:02x}")).collect();
    let etag = format!("\"{hash}\"");
    let cache = if name.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "public, max-age=0" };
    let mut response = if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag.as_str()) {
        StatusCode::NOT_MODIFIED.into_response()
    } else if method == Method::HEAD {
        (StatusCode::OK, [(header::CONTENT_LENGTH, file.data.len().to_string())]).into_response()
    } else {
        (StatusCode::OK, file.data.into_owned()).into_response()
    };
    let headers = response.headers_mut();
    if let Ok(value) = file.metadata.mimetype().parse() {
        headers.insert(header::CONTENT_TYPE, value);
    }
    headers.insert(header::ETAG, etag.parse().ok()?);
    headers.insert(header::CACHE_CONTROL, header::HeaderValue::from_static(cache));
    Some(response)
}

/// serves the web app, unknown paths get `index.html` for client routing.
pub fn router(web: &Web) -> Router<AppState> {
    let html = web.index();
    let page = move |state: State<AppState>, headers: HeaderMap, uri: Uri| {
        let html = html.clone();
        async move { share_page(state, headers, uri, html).await }
    };
    let index = web.index();
    let app = move || {
        let index = index.clone();
        async move {
            ([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], index)
                .into_response()
        }
    };
    let files = match web {
        Web::Folder(root) => {
            Router::new().fallback_service(ServeDir::new(root).fallback(ServeFile::new(root.join("index.html"))))
        }
        Web::Embedded => embedded(app),
    };
    Router::new().route("/share/{*rest}", get(page.clone())).route("/s/{*rest}", get(page)).merge(files)
}

/// `MaintenanceWorkerService.ssr`: files as usual, `/maintenance` pages get the app, every other page
/// is sent to `/maintenance?continue=<path>`, and what is not a page falls through to the 404.
pub fn maintenance_router(web: &Web) -> Router<AppState> {
    let html = web.index();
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
    match web {
        Web::Folder(root) => Router::new().fallback_service(ServeDir::new(root).fallback(axum::routing::any(page))),
        Web::Embedded => embedded(page),
    }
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
