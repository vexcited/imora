// `immich_ml.main`: `/`, `/ping` and `/predict`, a model cache that unloads idle models, and the
// same error bodies fastapi sends.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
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

/// a model by its clean name, so an `immich-app/` prefix is the same model, and what of its options its
/// graphs are built for: the text detector's canvas size, or the depth estimator's cpu and canvases.
type Key = (String, Kind, Task, Option<u32>);

struct Cached {
    model: Arc<Model>,
    last_used: Instant,
}

#[derive(Clone)]
struct Ml {
    settings: Arc<Settings>,
    cache: Arc<Mutex<HashMap<Key, Cached>>>,
    /// one load at a time per model, so two requests for a model neither has loaded share it.
    loading: Arc<Mutex<HashMap<Key, Arc<tokio::sync::Mutex<()>>>>>,
    /// a model that was preloaded stays.
    preloaded: Arc<Mutex<HashSet<Key>>>,
    active: Arc<AtomicUsize>,
    /// counts requests, so a release only runs if none came in the meantime.
    requests: Arc<AtomicU64>,
}

/// `allocator.release`: hands freed memory back to the system, rust's heap through mimalloc and
/// onnx runtime's through glibc.
fn release() {
    unsafe {
        libmimalloc_sys::mi_collect(true);
        // a mimalloc preloaded for the whole process, as immich's images do, holds onnx runtime's heap.
        let preloaded = libc::dlsym(libc::RTLD_DEFAULT, c"mi_collect".as_ptr());
        let own = libmimalloc_sys::mi_collect as *const libc::c_void;
        if !preloaded.is_null() && !std::ptr::eq(preloaded, own) {
            let collect: extern "C" fn(bool) = std::mem::transmute(preloaded);
            collect(true);
        }
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        libc::malloc_trim(0);
    }
}

impl Ml {
    /// the model loads under the name the first request for it gave. the load runs on its own task,
    /// so it ends and is kept when the request that asked for it gives up waiting.
    async fn model(&self, key: &Key, name: &str) -> anyhow::Result<Arc<Model>> {
        if let Some(found) = self.lookup(key) {
            return Ok(found);
        }
        let (ml, key, name) = (self.clone(), key.clone(), name.to_string());
        tokio::spawn(async move {
            let lock = ml
                .loading
                .lock()
                .map_err(|_| anyhow::anyhow!("lock poisoned"))?
                .entry(key.clone())
                .or_default()
                .clone();
            let _guard = lock.lock().await;
            if let Some(found) = ml.lookup(&key) {
                return Ok(found);
            }
            let (_, kind, task, graph) = &key;
            let model = Arc::new(models::load(&name, *kind, *task, *graph, &ml.settings).await?);
            if let Ok(mut cache) = ml.cache.lock() {
                cache.insert(key.clone(), Cached { model: model.clone(), last_used: Instant::now() });
            }
            Ok(model)
        })
        .await?
    }

    fn lookup(&self, key: &Key) -> Option<Arc<Model>> {
        let mut cache = self.cache.lock().ok()?;
        let entry = cache.get_mut(key)?;
        entry.last_used = Instant::now();
        Some(entry.model.clone())
    }

    /// `model_ttl`: models unused for that long are dropped, freeing their memory, unless preloaded.
    fn unload_idle(&self) {
        let ttl = Duration::from_secs(self.settings.model_ttl);
        let preloaded = self.preloaded.lock().map(|p| p.clone()).unwrap_or_default();
        let mut unloaded = false;
        if let Ok(mut cache) = self.cache.lock() {
            cache.retain(|key, entry| {
                let keep = preloaded.contains(key) || entry.last_used.elapsed() < ttl;
                if !keep {
                    tracing::info!(
                        "Unloading {} model '{}' after {}s of inactivity",
                        key.1.as_str(),
                        key.0,
                        ttl.as_secs()
                    );
                    unloaded = true;
                }
                keep
            });
        }
        if unloaded {
            release();
        }
    }

    /// frees every other model for one that ran out of memory, the preloaded ones staying.
    fn unload_others(&self, kept: &Key) -> bool {
        let preloaded = self.preloaded.lock().map(|p| p.clone()).unwrap_or_default();
        let mut unloaded = false;
        if let Ok(mut cache) = self.cache.lock() {
            cache.retain(|key, _| {
                let keep = key == kept || preloaded.contains(key);
                if !keep {
                    tracing::info!("Unloading {} model '{}' to free memory", key.1.as_str(), key.0);
                    unloaded = true;
                }
                keep
            });
        }
        if unloaded {
            release();
        }
        unloaded
    }

    /// `update_state`: counts the request in, and once none are left, releases memory five seconds on.
    fn begin(&self) -> Active {
        self.active.fetch_add(1, Ordering::SeqCst);
        self.requests.fetch_add(1, Ordering::SeqCst);
        Active(self.clone())
    }
}

struct Active(Ml);

impl Drop for Active {
    fn drop(&mut self) {
        let ml = &self.0;
        if ml.active.fetch_sub(1, Ordering::SeqCst) != 1 {
            return;
        }
        let (active, requests) = (ml.active.clone(), ml.requests.clone());
        let seen = requests.load(Ordering::SeqCst);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            if active.load(Ordering::SeqCst) == 0 && requests.load(Ordering::SeqCst) == seen {
                tokio::task::spawn_blocking(release);
            }
        });
    }
}

/// onnx runtime's words for a device or arena allocation that failed.
fn out_of_memory(error: &anyhow::Error) -> bool {
    let text = format!("{error:#}");
    ["bfc_arena", "Failed to allocate memory", "out of memory", "OUT_OF_MEMORY", "cudaErrorMemoryAllocation"]
        .iter()
        .any(|needle| text.contains(needle))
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
    json(StatusCode::OK, Raw::object(&[("message", Raw::string("Imora ML"))]))
}

async fn ping() -> Response {
    (StatusCode::OK, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], "pong").into_response()
}

#[derive(Clone)]
struct Entry {
    name: String,
    task: Task,
    kind: Kind,
    class: Class,
    options: Map<String, Value>,
}

impl Entry {
    fn key(&self) -> Key {
        // `TextDetector.graph`: one detector per canvas size.
        let graph = match self.class {
            Class::TextDetector => Some(models::ocr::canvas_size(
                self.options.get("maxResolution").and_then(Value::as_u64).unwrap_or(736) as u32,
            )),
            Class::DepthEstimator => {
                let cpu = self.options.get("cpu").and_then(Value::as_bool) == Some(true);
                let compact = self.options.get("canvases").and_then(Value::as_str) == Some("compact");
                let bits = if cpu { models::depth::ON_CPU } else { 0 }
                    | if compact { models::depth::COMPACT_CANVASES } else { 0 };
                (bits != 0).then_some(bits)
            }
            _ => None,
        };
        (super::clean_name(&self.name), self.kind, self.task, graph)
    }
}

/// the slots of `PipelineRequest`, in the order its entries come out, the fork's pets and depth last.
const SLOTS: [(&str, &[&str]); 5] = [
    ("clip", &["visual", "textual"]),
    ("facial-recognition", &["detection", "recognition"]),
    ("ocr", &["detection", "recognition"]),
    ("pet-detection", &["detection", "recognition"]),
    ("depth-estimation", &["depth"]),
];

/// `Options`: the fields a slot's options may carry and their types, the rest ignored.
fn valid_options(class: Class, options: &Map<String, Value>) -> bool {
    let float = |key: &str| options.get(key).is_none_or(|v| v.is_number());
    let int = |key: &str| {
        options.get(key).is_none_or(|v| v.as_i64().is_some() || v.as_f64().is_some_and(|f| f.fract() == 0.0))
    };
    match class {
        Class::OpenClipTextual | Class::MClipTextual => {
            options.get("language").is_none_or(|v| v.is_string() || v.is_null())
        }
        Class::FaceDetector | Class::TextRecognizer => float("minScore"),
        Class::TextDetector => float("minScore") && int("maxResolution"),
        Class::DepthEstimator => {
            options.get("cpu").is_none_or(Value::is_boolean)
                && options.get("canvases").is_none_or(|v| v == "all" || v == "compact")
        }
        _ => true,
    }
}

/// `get_entries`: the pipeline request, validated strictly like immich's `PipelineRequest`.
fn entries(text: &str) -> Result<Vec<Entry>, &'static str> {
    const INVALID: &str = "Invalid request format.";
    let request: Value = serde_json::from_str(text).map_err(|_| INVALID)?;
    let tasks = request.as_object().ok_or(INVALID)?;
    if tasks.keys().any(|task| !SLOTS.iter().any(|(name, _)| name == task)) {
        return Err(INVALID);
    }
    let mut found = Vec::new();
    for (task_name, kinds) in SLOTS {
        let Some(types) = tasks.get(task_name) else { continue };
        let types = types.as_object().ok_or(INVALID)?;
        if types.keys().any(|kind| !kinds.contains(&kind.as_str())) {
            return Err(INVALID);
        }
        for kind_name in kinds {
            let Some(slot) = types.get(*kind_name) else { continue };
            if slot.is_null() {
                continue;
            }
            let slot = slot.as_object().ok_or(INVALID)?;
            if slot.keys().any(|key| key != "modelName" && key != "options") {
                return Err(INVALID);
            }
            let name = slot.get("modelName").and_then(Value::as_str).ok_or(INVALID)?.to_string();
            let options = match slot.get("options") {
                Some(Value::Object(map)) => map.clone(),
                None => Map::new(),
                Some(_) => return Err(INVALID),
            };
            let (Some(task), Some(kind)) = (Task::parse(task_name), Kind::parse(kind_name)) else {
                return Err(INVALID);
            };
            // `InferenceEntry.__post_init__`: a name the model does not run is a bad request.
            let class = Class::of(&name, kind, task).map_err(|_| INVALID)?;
            if !valid_options(class, &options) {
                return Err(INVALID);
            }
            found.push(Entry { name, task, kind, class, options });
        }
    }
    if found.is_empty() {
        return Err("No model task requested.");
    }
    Ok(found)
}

/// python's repr of a model identity tuple, `(<ModelType.DETECTION: 'detection'>, ...)`.
fn identity_repr((kind, task): (Kind, Task)) -> String {
    let kind_name = match kind {
        Kind::Detection => "DETECTION",
        Kind::Recognition => "RECOGNITION",
        Kind::Textual => "TEXTUAL",
        Kind::Visual => "VISUAL",
        Kind::Depth => "DEPTH",
    };
    let task_name = match task {
        Task::FacialRecognition => "FACIAL_RECOGNITION",
        Task::PetDetection => "PET_DETECTION",
        Task::Clip => "SEARCH",
        Task::Ocr => "OCR",
        Task::DepthEstimation => "DEPTH_ESTIMATION",
    };
    format!("(<ModelType.{kind_name}: '{}'>, <ModelTask.{task_name}: '{}'>)", kind.as_str(), task.as_str())
}

/// the python class name, in the dependency error.
fn class_name(class: Class) -> &'static str {
    match class {
        Class::OpenClipVisual => "OpenClipVisualEncoder",
        Class::OpenClipTextual => "OpenClipTextualEncoder",
        Class::MClipTextual => "MClipTextualEncoder",
        Class::FaceDetector => "FaceDetector",
        Class::FaceRecognizer => "FaceRecognizer",
        Class::TextDetector => "TextDetector",
        Class::TextRecognizer => "TextRecognizer",
        Class::PetDetector => "PetDetector",
        Class::PetRecognizer => "PetRecognizer",
        Class::DepthEstimator => "DepthEstimator",
    }
}

/// `flush_denormals`: subnormal floats read as zero on this thread, as onnx runtime does on its own.
pub fn flush_denormals() {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        let mut csr: u32 = 0;
        std::arch::asm!("stmxcsr [{}]", in(reg) &mut csr, options(nostack));
        csr |= 0x8040;
        std::arch::asm!("ldmxcsr [{}]", in(reg) &csr, options(nostack));
    }
}

async fn predict(State(ml): State<Ml>, mut multipart: Multipart) -> Response {
    let _active = ml.begin();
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
        Err(message) => {
            tracing::error!("Invalid request format");
            return detail(StatusCode::UNPROCESSABLE_ENTITY, message);
        }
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

    // `run_inference`: every entry at once, each waiting only for the output it reads. the response
    // holds, per task, the output no other model of the request reads.
    let identities: Vec<(Kind, Task)> = entries.iter().map(|e| (e.kind, e.task)).collect();
    let read: HashSet<(Kind, Task)> = entries.iter().filter_map(|e| e.class.depends()).collect();
    for entry in &entries {
        if let Some(dependency) = entry.class.depends()
            && !identities.contains(&dependency)
        {
            return detail(
                StatusCode::BAD_REQUEST,
                &format!("{} depends on output of {}", class_name(entry.class), identity_repr(dependency)),
            );
        }
    }
    let mut outputs: HashMap<(Kind, Task), Produced> = HashMap::new();
    // the entries without a dependency first, all at once, then the ones that read them.
    for phase in [false, true] {
        let mut running = tokio::task::JoinSet::new();
        for (index, entry) in entries.iter().enumerate() {
            if entry.class.depends().is_some() != phase {
                continue;
            }
            let dependency = entry.class.depends().and_then(|identity| outputs.get(&identity).cloned());
            let (ml, entry, payload) = (ml.clone(), entry.clone(), payload.clone());
            running.spawn(async move {
                let key = entry.key();
                let mut loaded = ml.model(&key, &entry.name).await;
                if let Err(error) = &loaded
                    && out_of_memory(error)
                    && ml.unload_others(&key)
                {
                    tracing::warn!(
                        "Ran out of memory loading {} model '{}', retrying",
                        entry.kind.as_str(),
                        entry.name
                    );
                    loaded = ml.model(&key, &entry.name).await;
                }
                let model = match loaded {
                    Ok(model) => model,
                    Err(error) => {
                        tracing::warn!("Failed to load {} model '{}': {error:#}", entry.kind.as_str(), entry.name);
                        return (
                            index,
                            Err(detail(
                                StatusCode::INTERNAL_SERVER_ERROR,
                                &format!("Failed to load model '{}'", super::clean_name(&entry.name)),
                            )),
                        );
                    }
                };
                let run = |model: Arc<Model>| {
                    let (payload, dependency, options) = (payload.clone(), dependency.clone(), entry.options.clone());
                    tokio::task::spawn_blocking(move || {
                        flush_denormals();
                        model.predict(&payload, dependency.as_ref(), &options)
                    })
                };
                let mut produced = run(model.clone()).await;
                if let Ok(Err(error)) = &produced
                    && out_of_memory(error)
                    && ml.unload_others(&key)
                {
                    tracing::warn!(
                        "Ran out of memory running {} model '{}', retrying",
                        entry.kind.as_str(),
                        entry.name
                    );
                    produced = run(model).await;
                }
                (
                    index,
                    match produced {
                        Ok(Ok(produced)) => Ok(produced),
                        Ok(Err(error)) => Err(internal_error(format!("{error:#}"))),
                        Err(error) => Err(internal_error(error)),
                    },
                )
            });
        }
        let mut finished = Vec::new();
        while let Some(result) = running.join_next().await {
            match result {
                Ok((index, Ok(produced))) => finished.push((index, produced)),
                Ok((_, Err(response))) => return response,
                Err(error) => return internal_error(error),
            }
        }
        for (index, produced) in finished {
            outputs.insert(identities[index], produced);
        }
    }
    let mut fields: Vec<(&str, Raw)> = Vec::new();
    for (entry, identity) in entries.iter().zip(&identities) {
        if read.contains(identity) {
            continue;
        }
        if let Some(produced) = outputs.get(identity) {
            fields.push((entry.task.as_str(), produced.json()));
        }
    }
    if let Payload::Image(image) = payload.as_ref() {
        fields.push(("imageHeight", Raw(image.height.to_string())));
        fields.push(("imageWidth", Raw(image.width.to_string())));
    }
    json(StatusCode::OK, Raw::object(&fields))
}

/// the preloaded models, each loaded and run once per shape before requests come.
async fn preload(ml: &Ml) {
    for (name, kind, task) in &ml.settings.preload {
        let Ok(class) = Class::of(name, *kind, *task) else {
            tracing::warn!("Failed to preload {} model '{name}': unknown model", kind.as_str());
            continue;
        };
        let graph =
            (class == Class::TextDetector).then(|| models::ocr::canvas_size(ml.settings.preload_ocr_max_resolution));
        let key = (super::clean_name(name), *kind, *task, graph);
        tracing::info!("Preloading: {} model '{name}'", kind.as_str());
        let result = match ml.model(&key, name).await {
            Ok(model) => {
                tokio::task::spawn_blocking(move || model.warm()).await.map_err(anyhow::Error::from).and_then(|r| r)
            }
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => {
                if let Ok(mut preloaded) = ml.preloaded.lock() {
                    preloaded.insert(key);
                }
            }
            Err(error) => tracing::warn!("Failed to preload {} model '{name}': {error:#}", kind.as_str()),
        }
    }
    release();
}

/// `imora-ml`: gallery's machine learning server.
pub async fn serve() -> anyhow::Result<()> {
    let settings = Arc::new(Settings::from_env());
    session::init(&settings)?;
    tracing::info!("Execution providers: {:?}", session::providers(&settings));
    let ml = Ml {
        settings: settings.clone(),
        cache: Arc::default(),
        loading: Arc::default(),
        preloaded: Arc::default(),
        active: Arc::default(),
        requests: Arc::default(),
    };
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
    preload(&ml).await;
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

#[cfg(test)]
mod tests {
    use super::{entries, out_of_memory};

    #[test]
    fn tells_running_out_of_memory_from_other_failures() {
        let cuda = anyhow::anyhow!(
            "Non-zero status code returned while running Conv node. Name:'node_Conv_0' Status Message: /onnxruntime_src/onnxruntime/core/framework/bfc_arena.cc:358 void* onnxruntime::BFCArena::AllocateRawInternal(size_t, bool, onnxruntime::Stream*) Failed to allocate memory for requested buffer of size 6594560"
        );
        assert!(out_of_memory(&cuda));
        assert!(out_of_memory(&anyhow::anyhow!("loading model.onnx").context("CUDA failure 2: out of memory")));
        assert!(!out_of_memory(&anyhow::anyhow!("reading preprocess_cfg.json: No such file or directory")));
    }

    #[test]
    fn shares_a_key_across_names_of_the_same_model() {
        let bare = entries(r#"{"clip":{"textual":{"modelName":"ViT-B-32__openai"}}}"#).unwrap();
        let prefixed = entries(
            r#"{"clip":{"textual":{"modelName":"immich-app/ViT-B-32__openai","options":{"language":"en-US"}}}}"#,
        )
        .unwrap();
        assert_eq!(bare[0].key(), prefixed[0].key());
    }

    #[test]
    fn separate_keys_per_ocr_canvas_size() {
        let key = |resolution: u32| {
            let text = format!(
                r#"{{"ocr":{{"detection":{{"modelName":"PP-OCRv5_mobile","options":{{"maxResolution":{resolution}}}}}}}}}"#
            );
            entries(&text).unwrap()[0].key()
        };
        assert_eq!(key(1080), key(1088));
        assert_ne!(key(1088), key(1089));
    }

    #[test]
    fn separate_keys_per_depth_option() {
        let key = |options: &str| {
            let text =
                format!(r#"{{"depth-estimation":{{"depth":{{"modelName":"depth-anything-v2-small"{options}}}}}}}"#);
            entries(&text).map(|found| found[0].key().3)
        };
        assert_eq!(key(""), Ok(None));
        assert_eq!(key(r#","options":{"cpu":false}"#), Ok(None));
        assert_eq!(key(r#","options":{"cpu":true}"#), Ok(Some(crate::models::depth::ON_CPU)));
        assert!(key(r#","options":{"cpu":"yes"}"#).is_err());
        assert_eq!(key(r#","options":{"canvases":"all"}"#), Ok(None));
        assert_eq!(key(r#","options":{"canvases":"compact"}"#), Ok(Some(crate::models::depth::COMPACT_CANVASES)));
        assert_eq!(key(r#","options":{"cpu":true,"canvases":"compact"}"#), Ok(Some(3)));
        assert!(key(r#","options":{"canvases":"tiny"}"#).is_err());
    }
}
