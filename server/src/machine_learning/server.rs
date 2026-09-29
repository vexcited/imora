// `immich_ml.main`: `/`, `/ping` and `/predict`, a model cache that unloads idle models, and the
// same error bodies fastapi sends.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Router,
    extract::{DefaultBodyLimit, Multipart, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Map, Value};

use super::{
    Kind, Settings, Task, decode,
    json::Raw,
    models::{self, Class, Model, Payload, Produced},
    session,
};

type Key = (String, Kind, Task);

struct Cached {
    model: Arc<Model>,
    last_used: Instant,
}

#[derive(Clone)]
struct Ml {
    settings: Arc<Settings>,
    cache: Arc<Mutex<HashMap<Key, Cached>>>,
    // one load at a time, like gallery's lock around `model.load()`.
    loading: Arc<tokio::sync::Mutex<()>>,
}

impl Ml {
    async fn model(&self, name: &str, kind: Kind, task: Task) -> anyhow::Result<Arc<Model>> {
        let key = (name.to_string(), kind, task);
        if let Some(found) = self.lookup(&key) {
            return Ok(found);
        }
        let _guard = self.loading.lock().await;
        if let Some(found) = self.lookup(&key) {
            return Ok(found);
        }
        let model = Arc::new(models::load(name, kind, task, &self.settings).await?);
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(key, Cached { model: model.clone(), last_used: Instant::now() });
        }
        Ok(model)
    }

    fn lookup(&self, key: &Key) -> Option<Arc<Model>> {
        let mut cache = self.cache.lock().ok()?;
        let entry = cache.get_mut(key)?;
        entry.last_used = Instant::now();
        Some(entry.model.clone())
    }

    /// `model_ttl`: models unused for that long are dropped, freeing their memory.
    fn unload_idle(&self) {
        let ttl = Duration::from_secs(self.settings.model_ttl);
        if let Ok(mut cache) = self.cache.lock() {
            cache.retain(|(name, kind, _), entry| {
                let keep = entry.last_used.elapsed() < ttl;
                if !keep {
                    tracing::info!("Unloading {} model '{name}' after {}s of inactivity", kind.as_str(), ttl.as_secs());
                }
                keep
            });
        }
    }
}

fn detail(status: StatusCode, message: &str) -> Response {
    json(status, Raw::object(&[("detail", Raw::string(message))]))
}

fn json(status: StatusCode, body: Raw) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], body.0).into_response()
}

fn internal_error(error: impl std::fmt::Display) -> Response {
    tracing::error!("{error}");
    (StatusCode::INTERNAL_SERVER_ERROR, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], "Internal Server Error")
        .into_response()
}

async fn root() -> Response {
    json(StatusCode::OK, Raw::object(&[("message", Raw::string("Immich ML"))]))
}

async fn ping() -> Response {
    (StatusCode::OK, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], "pong").into_response()
}

struct Entry {
    name: String,
    task: Task,
    kind: Kind,
    class: Class,
    options: Map<String, Value>,
}

enum EntriesError {
    Invalid,
    Unknown(String),
}

/// `get_entries`: the pipeline request, entries without dependencies first.
fn entries(text: &str) -> Result<Vec<Entry>, EntriesError> {
    let request: Value = serde_json::from_str(text).map_err(|_| EntriesError::Invalid)?;
    let tasks = request.as_object().ok_or(EntriesError::Invalid)?;
    let (mut without, mut with) = (Vec::new(), Vec::new());
    for (task, types) in tasks {
        let types = types.as_object().ok_or(EntriesError::Invalid)?;
        for (kind, entry) in types {
            let name = entry.get("modelName").ok_or(EntriesError::Invalid)?;
            let name = match name {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let options = match entry.get("options") {
                Some(Value::Object(map)) => map.clone(),
                None => Map::new(),
                Some(_) => return Err(EntriesError::Invalid),
            };
            let (Some(task), Some(kind)) = (Task::parse(task), Kind::parse(kind)) else {
                return Err(EntriesError::Unknown(format!("Unknown model combination: {task}, {kind}")));
            };
            let class = Class::of(&name, kind, task).map_err(|e| EntriesError::Unknown(e.to_string()))?;
            let parsed = Entry { name, task, kind, class, options };
            if class.depends().is_some() { with.push(parsed) } else { without.push(parsed) }
        }
    }
    without.extend(with);
    Ok(without)
}

async fn predict(State(ml): State<Ml>, mut multipart: Multipart) -> Response {
    let (mut entries_text, mut image, mut text) = (None, None, None);
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(error) => {
                return detail(StatusCode::BAD_REQUEST, &format!("There was an error parsing the body: {error}"));
            }
        };
        match field.name().unwrap_or_default().to_string().as_str() {
            "entries" => entries_text = field.text().await.ok(),
            "image" => image = field.bytes().await.ok().map(|b| b.to_vec()).filter(|b| !b.is_empty()),
            // fastapi takes an empty form value as missing.
            "text" => text = field.text().await.ok().filter(|t| !t.is_empty()),
            _ => {}
        }
    }
    let Some(entries_text) = entries_text else {
        return json(
            StatusCode::UNPROCESSABLE_ENTITY,
            Raw(r#"{"detail":[{"type":"missing","loc":["body","entries"],"msg":"Field required","input":null}]}"#
                .into()),
        );
    };
    let entries = match entries(&entries_text) {
        Ok(entries) => entries,
        Err(EntriesError::Invalid) => {
            tracing::error!("Invalid request format");
            return detail(StatusCode::UNPROCESSABLE_ENTITY, "Invalid request format.");
        }
        Err(EntriesError::Unknown(message)) => return internal_error(message),
    };

    let payload = if let Some(bytes) = image {
        match tokio::task::spawn_blocking(move || decode(&bytes)).await {
            Ok(Ok(rgb)) if rgb.width == 0 || rgb.height == 0 => {
                return detail(StatusCode::BAD_REQUEST, "Image has zero width or height");
            }
            Ok(Ok(rgb)) => Payload::Image(Arc::new(rgb)),
            Ok(Err(error)) => return internal_error(error),
            Err(error) => return internal_error(error),
        }
    } else if let Some(text) = text {
        Payload::Text(text)
    } else {
        return detail(StatusCode::BAD_REQUEST, "Either image or text must be provided");
    };
    let payload = Arc::new(payload);

    // `run_inference`: outputs keyed by identity, the response by task.
    let mut outputs: HashMap<(Kind, Task), Produced> = HashMap::new();
    let mut response: Vec<(Task, Produced)> = Vec::new();
    for entry in entries {
        let dependency = match entry.class.depends() {
            Some(identity) => match outputs.get(&identity) {
                Some(found) => Some(found.clone()),
                None => {
                    return detail(
                        StatusCode::BAD_REQUEST,
                        &format!(
                            "Task {} of type {} depends on output of ({}, {})",
                            entry.task.as_str(),
                            entry.kind.as_str(),
                            identity.0.as_str(),
                            identity.1.as_str()
                        ),
                    );
                }
            },
            None => None,
        };
        let model = match ml.model(&entry.name, entry.kind, entry.task).await {
            Ok(model) => model,
            Err(error) => {
                tracing::warn!("Failed to load {} model '{}': {error:#}", entry.kind.as_str(), entry.name);
                return detail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("Failed to load model '{}'", super::clean_name(&entry.name)),
                );
            }
        };
        let (payload, options) = (payload.clone(), entry.options.clone());
        let produced =
            match tokio::task::spawn_blocking(move || model.predict(&payload, dependency.as_ref(), &options)).await {
                Ok(Ok(produced)) => produced,
                Ok(Err(error)) => return internal_error(format!("{error:#}")),
                Err(error) => return internal_error(error),
            };
        outputs.insert((entry.kind, entry.task), produced.clone());
        match response.iter_mut().find(|(task, _)| *task == entry.task) {
            Some(slot) => slot.1 = produced,
            None => response.push((entry.task, produced)),
        }
    }
    let mut fields: Vec<(&str, Raw)> =
        response.iter().map(|(task, produced)| (task.as_str(), produced.json())).collect();
    if let Payload::Image(image) = payload.as_ref() {
        fields.push(("imageHeight", Raw(image.height.to_string())));
        fields.push(("imageWidth", Raw(image.width.to_string())));
    }
    json(StatusCode::OK, Raw::object(&fields))
}

/// `imora machine-learning`: gallery's machine learning server.
pub async fn serve() -> anyhow::Result<()> {
    let settings = Arc::new(Settings::from_env());
    session::init(&settings)?;
    tracing::info!("Execution providers: {:?}", session::providers());
    let ml = Ml { settings: settings.clone(), cache: Arc::default(), loading: Arc::default() };
    tracing::info!(
        "Created in-memory cache with unloading {}.",
        if settings.model_ttl > 0 { format!("after {}s of inactivity", settings.model_ttl) } else { "disabled".into() }
    );
    if settings.model_ttl > 0 && settings.model_ttl_poll_s > 0 {
        let ml = ml.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(ml.settings.model_ttl_poll_s));
            loop {
                tick.tick().await;
                ml.unload_idle();
            }
        });
    }
    for (name, kind, task) in &settings.preload {
        if let Err(error) = ml.model(name, *kind, *task).await {
            tracing::warn!("Failed to preload {} model '{name}': {error:#}", kind.as_str());
        }
    }
    let app = Router::new()
        .route("/", get(root))
        .route("/ping", get(ping))
        .route("/predict", post(predict))
        .layer(DefaultBodyLimit::disable())
        .with_state(ml);
    let host = settings.host.trim_start_matches('[').trim_end_matches(']');
    let listener = tokio::net::TcpListener::bind((host, settings.port)).await?;
    tracing::info!("Listening on {}:{}", settings.host, settings.port);
    axum::serve(listener, app).with_graceful_shutdown(shutdown()).await?;
    tracing::info!("Shutting down");
    // onnx runtime's providers tear down badly at exit (openvino's gpu plugin aborts), and nothing is
    // left to flush, so leave without running their destructors.
    std::process::exit(0)
}

/// sigterm or sigint, like uvicorn stops on.
async fn shutdown() {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut term), Ok(mut int)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
}
