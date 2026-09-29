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
mod html_to_text;
mod http;
mod integrity;
mod jobs;
mod lodash;
mod machine_learning;
mod maintenance;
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
    if args.first().map(String::as_str) == Some("ml-debug") {
        return machine_learning::debug(&args[1..]);
    }
    // gallery's machine learning service on its own, `immich_ml`.
    if args.first().map(String::as_str) == Some("machine-learning") {
        return machine_learning::serve().await;
    }
    if args.first().map(String::as_str) == Some("exif") {
        exif::print(&args[1..]).await;
        return Ok(());
    }

    if let Some(command @ ("enable-maintenance-mode" | "disable-maintenance-mode")) = args.first().map(String::as_str) {
        return maintenance_command(command == "enable-maintenance-mode").await;
    }

    let config = Config::from_env()?;
    let db = db::connect(&config.database_url).await?;

    // `Workers.bootstrap`: the maintenance server alone, or the normal one once no maintenance
    // operation holds its lock.
    let mode = maintenance::read_mode(&mut db.clone()).await?;
    let in_maintenance = mode["isMaintenanceMode"].as_bool() == Some(true);
    let worker = in_maintenance.then(|| maintenance::Worker::new(&mode));
    let state = AppState::new(db, config.clone(), worker.clone())?;

    let mut app = if let Some(worker) = &worker {
        tracing::info!("Starting maintenance worker");
        let db_config = jobs::db::config(&state).await.unwrap_or_default();
        let url = maintenance::login_url(&db_config, mode["secret"].as_str().unwrap_or_default(), "immich-admin");
        tracing::info!("\n\n🚧 Immich is in maintenance mode, you can log in using the following URL:\n{url}\n");
        maintenance::listen(state.clone());
        if !mode["action"].is_null() {
            let (worker, state, action) = (worker.clone(), state.clone(), mode["action"].clone());
            tokio::spawn(async move { worker.run_action(&state, &action).await });
        }
        Router::new().nest("/api", routes::maintenance::maintenance_api())
    } else {
        maintenance::wait_for_free_lock(&state).await?;
        maintenance::listen(state.clone());
        jobs::worker::start(state.clone(), &jobs::handlers::HANDLERS);
        jobs::nightly::start(state.clone());
        integrity::start(state.clone());
        jobs::config_events::init(state.clone());
        jobs::version::start(state.clone());
        search::ml::start_checks(state.clone());
        hls::start(state.clone());
        Router::new().nest("/api", routes::api()).merge(routes::root())
    };
    if let Some(root) = &config.web_root {
        tracing::info!("serving web app from {}", root.display());
        app = app.merge(if in_maintenance { web::maintenance_router(root) } else { web::router(root) });
    }
    let app = app
        .layer(axum::middleware::from_fn_with_state(state.clone(), http::middleware::conventions))
        .layer(axum::middleware::from_fn(http::compression::compress))
        .layer(axum::middleware::from_fn_with_state(state.clone(), socket::intercept))
        .layer(TraceLayer::new_for_http())
        .with_state(state.clone());

    if config.workers.api || in_maintenance {
        let listener = TcpListener::bind(config.listen).await?;
        tracing::info!("imora listening on http://{}", config.listen);
        axum::serve(listener, app).with_graceful_shutdown(shutdown()).await?;
    } else {
        // gallery's microservices worker alone: the queues, no http.
        tracing::info!("imora running the microservices worker only");
        shutdown().await;
    }

    if maintenance::restarting() {
        // gives the sockets time to write `AppRestartV1` before they close.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        state.socket.drop_all();
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        maintenance::restart_now();
    }
    Ok(())
}

/// `immich-admin enable-maintenance-mode` and `disable-maintenance-mode`, the restart sent through the
/// socket cluster to the running servers.
async fn maintenance_command(enable: bool) -> anyhow::Result<()> {
    let config = Config::from_env()?;
    let db = db::connect(&config.database_url).await?;
    let state = AppState::new(db, config, None)?;
    let message = maintenance::command(&state, enable).await?;
    println!("{message}");
    // the cluster publishes from a background task.
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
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
      () = maintenance::restart_requested() => {},
    }
}
