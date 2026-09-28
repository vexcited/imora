mod access;
mod activities;
mod admin_users;
mod albums;
mod asset_files;
mod asset_metadata;
mod asset_response;
mod assets;
mod auth;
mod config;
mod db;
mod download;
mod dto;
mod duplicates;
mod edits;
mod emails;
mod error;
mod exif;
mod face_repair;
mod hls;
mod http;
mod jobs;
mod lodash;
mod map;
mod media;
mod memories;
mod notifications;
mod people;
mod preferences;
mod profile_image;
mod routes;
mod search;
mod server_stats;
mod shared_links;
mod smtp;
mod socket;
mod stacks;
mod state;
mod storage_migration;
mod sync;
mod system_config;
mod timeline;
mod transform;
mod upload;
mod users;
mod web;

use std::io::IsTerminal;

use axum::Router;
use tokio::net::TcpListener;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

use crate::{config::Config, state::AppState};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("imora=info,tower_http=info")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("exif") {
        exif::print(&args[1..]).await;
        return Ok(());
    }

    let config = Config::from_env()?;
    let db = db::connect(&config.database_url).await?;
    let state = AppState::new(db, config.clone());
    jobs::worker::start(state.clone(), &jobs::handlers::HANDLERS);
    jobs::nightly::start(state.clone());
    jobs::config_events::init(state.clone());
    jobs::version::start(state.clone());
    search::ml::start_checks(state.clone());
    hls::start(state.clone());

    let mut app = Router::new().nest("/api", routes::api()).merge(routes::root());
    if let Some(root) = &config.web_root {
        tracing::info!("serving web app from {}", root.display());
        app = app.merge(web::router(root));
    }
    let app = app
        .layer(axum::middleware::from_fn_with_state(state.clone(), http::middleware::conventions))
        .layer(axum::middleware::from_fn(http::compression::compress))
        .layer(axum::middleware::from_fn_with_state(state.clone(), socket::intercept))
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let listener = TcpListener::bind(config.listen).await?;
    tracing::info!("imora listening on http://{}", config.listen);
    axum::serve(listener, app).with_graceful_shutdown(shutdown()).await?;

    Ok(())
}

async fn shutdown() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    let terminate = async {
        let mut signal =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal handler");
        signal.recv().await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
      _ = ctrl_c => {},
      _ = terminate => {},
    }
}
