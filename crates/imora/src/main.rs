use std::io::IsTerminal;

use axum::Router;
use tokio::net::TcpListener;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

use imora_core::{config::Config, db, http, maintenance, ml, socket, state::AppState};

/// mimalloc: faster than glibc's for many small
/// allocations, and it fragments less over the weeks a process stays up.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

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

    imora_core::config::warn_immich_variables();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("exif") {
        imora_media::exif::print(&args[1..]).await;
        return Ok(());
    }

    if let Some(command @ ("enable-maintenance-mode" | "disable-maintenance-mode")) = args.first().map(String::as_str) {
        return maintenance_command(command == "enable-maintenance-mode").await;
    }

    if args.first().map(String::as_str) == Some("rename-geonames-countries") {
        let config = Config::from_env()?;
        let db = db::connect(&config.database_url).await?;
        let revert = args.get(1).map(String::as_str) == Some("--revert");
        let rows = imora_assets::rename_countries(&mut db.clone(), revert)
            .await
            .map_err(|e| anyhow::anyhow!("{}", e.message))?;
        println!("Renamed the country of {rows} rows");
        return Ok(());
    }

    // queues every asset for smart search, or the asset ids given, the embeddings kept until
    // replaced, after a change of model revision.
    if args.first().map(String::as_str) == Some("refresh-smart-search") {
        let config = Config::from_env()?;
        let db = db::connect(&config.database_url).await?;
        let status = imora_jobs::refresh_smart_search(AppState::new(db, config, None)?, &args[1..]).await?;
        println!("Smart search refresh: {status:?}");
        return Ok(());
    }

    let config = Config::from_env()?;
    db::bootstrap::bootstrap(&config.database_url).await?;
    let db = db::connect(&config.database_url).await?;

    // `Workers.bootstrap`: the maintenance server alone, or the normal one once no maintenance
    // operation holds its lock.
    let mode = maintenance::read_mode(&mut db.clone()).await?;
    let in_maintenance = mode["isMaintenanceMode"].as_bool() == Some(true);
    let worker = in_maintenance.then(|| maintenance::Worker::new(&mode));
    let state = AppState::new(db, config.clone(), worker.clone())?;

    let mut app = if let Some(worker) = &worker {
        tracing::info!("Starting maintenance worker");
        let db_config = imora_core::jobs::db::config(&state).await.unwrap_or_default();
        let url = maintenance::login_url(&db_config, mode["secret"].as_str().unwrap_or_default(), "immich-admin");
        tracing::info!("\n\n🚧 Immich is in maintenance mode, you can log in using the following URL:\n{url}\n");
        maintenance::listen(state.clone());
        if !mode["action"].is_null() {
            let (worker, state, action) = (worker.clone(), state.clone(), mode["action"].clone());
            tokio::spawn(async move { worker.run_action(&state, &action).await });
        }
        Router::new().nest("/api", imora_api::maintenance::maintenance_api())
    } else {
        maintenance::wait_for_free_lock(&state).await?;
        imora_core::storage::sync_media_location(&state).await?;
        maintenance::listen(state.clone());
        if config.workers.microservices {
            imora_assets::geodata::init(&state).await?;
        }
        imora_core::jobs::worker::start(state.clone(), &imora_jobs::handlers::HANDLERS);
        imora_jobs::nightly::start(state.clone());
        imora_admin::integrity::start(state.clone());
        imora_jobs::config_events::init(state.clone());
        imora_jobs::version::start(state.clone());
        ml::start_checks(state.clone());
        imora_assets::hls::start(state.clone());
        Router::new().nest("/api", imora_api::api()).merge(imora_api::root())
    };
    if let Some(web) = imora_api::web::Web::new(config.web_root.as_deref()) {
        tracing::info!("serving the web app {}", web.describe());
        app = app.merge(if in_maintenance {
            imora_api::web::maintenance_router(&web)
        } else {
            imora_api::web::router(&web)
        });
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
    () = maintenance::restart_requested() => {}}
}
