use std::path::Path;

use axum::Router;
use tower_http::services::{ServeDir, ServeFile};

use crate::state::AppState;

/// serves the built web app, unknown paths get `index.html` for client routing.
pub fn router(root: &Path) -> Router<AppState> {
    let index = ServeFile::new(root.join("index.html"));
    Router::new().fallback_service(ServeDir::new(root).fallback(index))
}
