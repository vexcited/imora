//! gallery's real time hls: `hls.service.ts` answers the playlist and segment routes, and
//! `transcoding.service.ts` runs ffmpeg for each session. gallery keeps them in separate processes
//! that talk through server events, imora is both and takes the same events from the cluster too.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant, SystemTime},
};

use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::{io::AsyncReadExt, sync::oneshot};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    error::{ApiError, ApiResult},
    jobs::{db, worker::JobStatus},
    state::AppState,
};
use imora_js as js;
use imora_media::ffmpeg::{self, FfmpegConfig, HlsOptions, Target, Tune, VideoInterfaces, VideoStream};

const BACKPRESSURE_PAUSE_SEGMENTS: i64 = 30;
const BACKPRESSURE_RESUME_SEGMENTS: i64 = 15;
const CLEANUP_INTERVAL: Duration = Duration::from_secs(60);
const INACTIVITY_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const LEASE_DURATION_MS: i64 = 30 * 60 * 1000;
pub const PLAYLIST_CONTENT_TYPE: &str = "application/vnd.apple.mpegurl";
const SEGMENT_DURATION: f64 = 2.0;
const VERSION: i64 = 7;
/// `DatabaseLock.HlsSessionCleanup`.
const CLEANUP_LOCK: i64 = 850;

/// `HLS_VARIANTS`: resolution, codec and bitrate.
const VARIANTS: [(i64, &str, i64); 15] = [
    (480, "av1", 1_000_000),
    (480, "hevc", 1_200_000),
    (480, "h264", 2_500_000),
    (720, "av1", 2_000_000),
    (720, "hevc", 2_500_000),
    (720, "h264", 5_000_000),
    (1080, "av1", 4_000_000),
    (1080, "hevc", 4_500_000),
    (1080, "h264", 8_000_000),
    (1440, "av1", 7_000_000),
    (1440, "hevc", 8_000_000),
    (1440, "h264", 14_000_000),
    (2160, "av1", 12_000_000),
    (2160, "hevc", 14_000_000),
    (2160, "h264", 25_000_000),
];

/// `HLS_CRF`.
fn crf(codec: &str) -> i64 {
    match codec {
        "h264" => 23,
        "hevc" => 28,
        "vp9" => 31,
        _ => 35,
    }
}

/// `HLS_SEGMENT_FILENAME_REGEX`.
pub fn segment_number(filename: &str) -> Option<i64> {
    let digits = filename.strip_prefix("seg_")?.strip_suffix(".m4s")?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.parse().unwrap_or(i64::MAX))
}

/// `Number#toFixed`: the nearest decimal, ties away from zero on the exact binary value.
fn to_fixed(value: f64, digits: usize) -> String {
    let exact = format!("{:.*}", digits + 40, value.abs());
    let (whole, fraction) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut kept: Vec<u8> = format!("{whole}{}", &fraction[..digits]).into_bytes();
    if fraction.as_bytes().get(digits).is_some_and(|d| *d >= b'5') {
        let mut i = kept.len();
        loop {
            if i == 0 {
                kept.insert(0, b'1');
                break;
            }
            i -= 1;
            if kept[i] == b'9' {
                kept[i] = b'0';
            } else {
                kept[i] += 1;
                break;
            }
        }
    }
    let text = String::from_utf8(kept).unwrap_or_default();
    let split = text.len() - digits;
    let sign = if value < 0.0 { "-" } else { "" };
    if digits == 0 { format!("{sign}{text}") } else { format!("{sign}{}.{}", &text[..split], &text[split..]) }
}

/// the stream and packet data a playlist needs.
struct StreamInfo {
    video: Value,
    packets: Value,
}

impl StreamInfo {
    fn time_base(&self) -> f64 {
        self.video["timeBase"].as_f64().unwrap_or(0.0)
    }

    fn fps(&self) -> f64 {
        let packets = &self.packets;
        num(&packets["packetCount"]) * self.time_base() / num(&packets["totalDuration"])
    }

    fn stream(&self) -> VideoStream {
        video_stream(&self.video)
    }
}

fn num(value: &Value) -> f64 {
    value.as_f64().unwrap_or(0.0)
}

/// `VideoStreamInfo` from a query, dropping nulls so the defaults apply.
fn video_stream(value: &Value) -> VideoStream {
    let mut object = value.as_object().cloned().unwrap_or_default();
    object.retain(|_, v| !v.is_null());
    serde_json::from_value(Value::Object(object)).unwrap_or_else(|_| VideoStream {
        index: 0,
        height: 0,
        width: 0,
        codec_name: None,
        rotation: 0,
        bitrate: 0,
        pixel_format: "yuv420p".into(),
        color_primaries: 2,
        color_matrix: 2,
        color_transfer: 2,
    })
}

const VIDEO_STREAM: &str = r#"(select to_json(obj) from (select "asset_video"."index", "asset_video"."codecName", "asset_video"."profile", "asset_video"."level", "asset_video"."bitrate", "asset_exif"."exifImageWidth" as "width", "asset_exif"."exifImageHeight" as "height", "asset_video"."pixelFormat", "asset_video"."frameCount", "asset_exif"."fps" as "frameRate", "asset_video"."timeBase", case when "asset_exif"."orientation" = '6' then -90 when "asset_exif"."orientation" = '8' then 90 when "asset_exif"."orientation" = '3' then 180 else 0 end as "rotation", "asset_video"."colorPrimaries", "asset_video"."colorMatrix", "asset_video"."colorTransfer", "asset_video"."dvProfile", "asset_video"."dvLevel", "asset_video"."dvBlSignalCompatibilityId" from (select 1) as "dummy" where "asset_video"."assetId" is not null) as obj) as "videoStream""#;
const PACKETS: &str = r#"(select to_json(obj) from (select "asset_keyframe"."pts" as "keyframePts", "asset_keyframe"."accDuration" as "keyframeAccDuration", "asset_keyframe"."ownDuration" as "keyframeOwnDuration", "asset_keyframe"."totalDuration", "asset_keyframe"."packetCount", "asset_keyframe"."outputFrames" from (select 1) as "dummy" where "asset_keyframe"."assetId" is not null) as obj) as "packets""#;

/// `getForMainPlaylist`, or `getForMediaPlaylist` with a live session.
async fn stream_info(state: &AppState, asset: Uuid, session: Option<Uuid>) -> ApiResult<Option<StreamInfo>> {
    let (join, filter, mut params) = match session {
        None => (String::new(), String::new(), vec![asset.to_string()]),
        Some(session) => (
            r#" inner join "video_stream_session" on "asset"."id" = "video_stream_session"."assetId""#.to_string(),
            r#" and "video_stream_session"."id" = $2::uuid and "video_stream_session"."expiresAt" > $3::timestamptz"#
                .to_string(),
            vec![asset.to_string(), session.to_string(), js::iso(Timestamp::now())],
        ),
    };
    let query = format!(
        r#"select {VIDEO_STREAM}, {PACKETS} from "asset" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId"{join} inner join "asset_video" on "asset"."id" = "asset_video"."assetId" inner join "asset_keyframe" on "asset"."id" = "asset_keyframe"."assetId" where "asset"."id" = $1::uuid{filter}"#
    );
    let rows = db::rows(state, &query, std::mem::take(&mut params)).await.map_err(ApiError::internal)?;
    Ok(rows.into_iter().next().and_then(|row| {
        let (video, packets) = (row["videoStream"].clone(), row["packets"].clone());
        (!video.is_null() && !packets.is_null()).then_some(StreamInfo { video, packets })
    }))
}

/// `StorageCore.getHlsSessionFolder`.
fn session_folder(state: &AppState, owner: &str, session: &str) -> PathBuf {
    imora_core::storage::nested_path(state, "encoded-video", owner, session)
}

/// `StorageCore.getHlsVariantFolder`.
fn variant_folder(state: &AppState, owner: &str, session: &str, variant: i64) -> PathBuf {
    session_folder(state, owner, session).join(variant.to_string())
}

/// the callers waiting on a key, with the generation of its timeout.
type Waiters = HashMap<String, (u64, Vec<oneshot::Sender<Result<Value, String>>>)>;

/// `PendingEvents`: callers waiting for a server event with a key, failed after a timeout.
struct Pending {
    timeout: Duration,
    waiting: Mutex<Waiters>,
    next: Mutex<u64>,
}

impl Pending {
    fn new(timeout: Duration) -> Self {
        Self { timeout, waiting: Mutex::new(HashMap::new()), next: Mutex::new(0) }
    }

    fn wait(&'static self, key: String) -> impl Future<Output = Result<Value, String>> + use<> {
        let (sender, receiver) = oneshot::channel();
        let mut waiting = self.waiting.lock().unwrap();
        match waiting.get_mut(&key) {
            Some((_, senders)) => senders.push(sender),
            None => {
                let generation = {
                    let mut next = self.next.lock().unwrap();
                    *next += 1;
                    *next
                };
                waiting.insert(key.clone(), (generation, vec![sender]));
                tokio::spawn(async move {
                    tokio::time::sleep(self.timeout).await;
                    self.finish(&key, Some(generation), Err("Request timed out".into()));
                });
            }
        }
        async move { receiver.await.unwrap_or_else(|_| Err("Request timed out".into())) }
    }

    fn complete(&self, key: &str, value: &Value) {
        let result = match value["error"].as_str() {
            Some(error) => Err(error.to_string()),
            None => Ok(value.clone()),
        };
        self.finish(key, None, result);
    }

    fn finish(&self, key: &str, generation: Option<u64>, result: Result<Value, String>) {
        let mut waiting = self.waiting.lock().unwrap();
        if generation.is_some_and(|g| waiting.get(key).is_some_and(|(current, _)| *current != g)) {
            return;
        }
        if let Some((_, senders)) = waiting.remove(key) {
            for sender in senders {
                let _ = sender.send(result.clone());
            }
        }
    }

    fn reject_prefix(&self, prefix: &str, error: &str) {
        let keys: Vec<String> =
            self.waiting.lock().unwrap().keys().filter(|key| key.starts_with(prefix)).cloned().collect();
        for key in keys {
            self.finish(&key, None, Err(error.to_string()));
        }
    }
}

// the api side.

#[derive(Default, Clone, Copy)]
struct ApiSession {
    last_requested_segment: Option<i64>,
    last_variant_index: Option<i64>,
}

static PENDING_SEGMENTS: LazyLock<Pending> = LazyLock::new(|| Pending::new(Duration::from_secs(15)));
static PENDING_SESSIONS: LazyLock<Pending> = LazyLock::new(|| Pending::new(Duration::from_secs(5)));
static API_SESSIONS: LazyLock<Mutex<HashMap<String, ApiSession>>> = LazyLock::new(Mutex::default);

fn segment_key(session: &str, variant: i64, segment: i64) -> String {
    format!("{session}:{variant}:{segment}")
}

/// `trackSession`: a variant change fails the segments still pending for the old one.
fn track_session(id: &str, variant: Option<i64>) -> ApiSession {
    let mut sessions = API_SESSIONS.lock().unwrap();
    let Some(session) = sessions.get_mut(id) else {
        let created = ApiSession { last_requested_segment: None, last_variant_index: variant };
        sessions.insert(id.to_string(), created);
        return created;
    };
    let previous = session.last_variant_index;
    session.last_variant_index = variant;
    let copy = *session;
    drop(sessions);
    if let Some(previous) = previous
        && Some(previous) != variant
    {
        PENDING_SEGMENTS.reject_prefix(&format!("{id}:{previous}:"), VARIANT_CHANGED);
    }
    copy
}

/// `getMainPlaylist`.
pub async fn main_playlist(state: &AppState, auth: &AuthContext, id: Uuid) -> ApiResult<String> {
    access::require(&mut state.db(), auth, Permission::AssetView, &[id]).await?;
    let config = db::config(state).await.map_err(ApiError::internal)?;
    let realtime = &config["ffmpeg"]["realtime"];
    if realtime["enabled"] != true {
        return Err(ApiError::bad_request("Real-time transcoding is not enabled"));
    }
    let Some(asset) = stream_info(state, id, None).await? else {
        return Err(ApiError::not_found_message("Asset metadata is not yet ready for streaming"));
    };

    let session = Uuid::new_v4().to_string();
    let result = PENDING_SESSIONS.wait(session.clone());
    state.socket.server_send(
        "HlsSessionRequest",
        vec![json!({ "sessionId": session, "assetId": id, "ownerId": auth.user.id })],
    );
    result.await.map_err(ApiError::internal)?;
    track_session(&session, None);

    main_playlist_text(&session, realtime, &asset)
}

fn main_playlist_text(session: &str, realtime: &Value, asset: &StreamInfo) -> ApiResult<String> {
    let fps = asset.fps();
    let stream = asset.stream();
    let source = stream.height.min(stream.width);
    let target = source.max(VARIANTS[0].0);
    let codecs: Vec<&str> =
        realtime["videoCodecs"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let resolutions: Vec<i64> =
        realtime["resolutions"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
    let mut lines =
        vec!["#EXTM3U".to_string(), format!("#EXT-X-VERSION:{VERSION}"), "#EXT-X-INDEPENDENT-SEGMENTS".into()];
    for (i, (resolution, codec, bitrate)) in VARIANTS.iter().enumerate() {
        if *resolution > target || !codecs.contains(codec) || !resolutions.contains(resolution) {
            continue;
        }
        let (width, height) = ffmpeg::output_size(&stream, *resolution);
        let codec_string = ffmpeg::codec_string(codec, width, height, fps).map_err(ApiError::internal)?;
        lines.push(format!(
            "#EXT-X-STREAM-INF:BANDWIDTH={},RESOLUTION={width}x{height},CODECS=\"{codec_string},mp4a.40.2\",VIDEO-RANGE=SDR,FRAME-RATE={}",
            (*bitrate as f64 * 1.35).round() as i64,
            to_fixed(fps, 3)
        ));
        lines.push(format!("{session}/{i}/playlist.m3u8"));
    }
    lines.push(String::new());
    if lines.len() == 4 {
        return Err(ApiError::not_found_message("No supported variants for this video"));
    }
    Ok(lines.join("\n"))
}

struct Segmentation {
    fps: f64,
    frames_per_segment: f64,
    segment_count: f64,
    segment_duration: f64,
}

fn segmentation(asset: &StreamInfo) -> Segmentation {
    let fps = asset.fps();
    let frames_per_segment = (SEGMENT_DURATION * fps).ceil();
    let segment_count = (num(&asset.packets["outputFrames"]) / frames_per_segment).ceil();
    Segmentation { fps, frames_per_segment, segment_count, segment_duration: frames_per_segment / fps }
}

/// `getMediaPlaylist`.
pub async fn media_playlist(
    state: &AppState,
    auth: &AuthContext,
    id: Uuid,
    session: Uuid,
    variant: i64,
    position: Option<f64>,
) -> ApiResult<String> {
    access::require(&mut state.db(), auth, Permission::AssetView, &[id]).await?;
    let Some(asset) = stream_info(state, id, Some(session)).await? else {
        return Err(ApiError::not_found_message("Asset not found or metadata not yet ready for streaming"));
    };
    let segments = segmentation(&asset);
    let hinted =
        position.map(|p| ((p / segments.segment_duration).floor().max(0.0).min(segments.segment_count - 1.0)) as i64);
    prewarm(state, id, &session.to_string(), variant, hinted);

    let last_frames =
        num(&asset.packets["outputFrames"]) - segments.frames_per_segment * (segments.segment_count - 1.0);
    let last_duration = last_frames / segments.fps;
    let mut lines = vec![
        "#EXTM3U".to_string(),
        format!("#EXT-X-VERSION:{VERSION}"),
        "#EXT-X-INDEPENDENT-SEGMENTS".into(),
        format!("#EXT-X-TARGETDURATION:{SEGMENT_DURATION}"),
        "#EXT-X-MEDIA-SEQUENCE:0".into(),
        "#EXT-X-PLAYLIST-TYPE:VOD".into(),
        "#EXT-X-MAP:URI=\"init.mp4\"".into(),
    ];
    let count = segments.segment_count as i64;
    for i in 0..count - 1 {
        lines.push(format!("#EXTINF:{},", to_fixed(segments.segment_duration, 6)));
        lines.push(format!("seg_{i}.m4s"));
    }
    lines.push(format!("#EXTINF:{},", to_fixed(last_duration, 6)));
    lines.push(format!("seg_{}.m4s", count - 1));
    lines.push("#EXT-X-ENDLIST".into());
    lines.push(String::new());
    Ok(lines.join("\n"))
}

/// `prewarmVariant`: a new variant starts transcoding before its first segment is asked for.
fn prewarm(state: &AppState, asset: Uuid, session: &str, variant: i64, hinted: Option<i64>) {
    let current = API_SESSIONS.lock().unwrap().get(session).copied();
    if current.is_some_and(|s| s.last_variant_index == Some(variant)) {
        return;
    }
    let next = current.and_then(|s| s.last_requested_segment).map(|s| s + 1);
    if let Some(segment) = hinted.or(next) {
        state.socket.server_send(
            "HlsSegmentRequest",
            vec![json!({ "sessionId": session, "assetId": asset, "variantIndex": variant, "segmentIndex": segment })],
        );
    }
}

/// `getSegment`: the file once a worker wrote it.
pub async fn segment(
    state: &AppState,
    auth: &AuthContext,
    id: Uuid,
    session: Uuid,
    variant: i64,
    filename: &str,
    init_segment: Option<i64>,
) -> ApiResult<PathBuf> {
    access::require(&mut state.db(), auth, Permission::AssetView, &[id]).await?;
    let found = db::rows(
        state,
        r#"select * from "video_stream_session" where "id" = $1::uuid and "expiresAt" > $2::timestamptz"#,
        vec![session.to_string(), js::iso(Timestamp::now())],
    )
    .await
    .map_err(ApiError::internal)?;
    if found.is_empty() {
        return Err(ApiError::not_found_message("Session not found"));
    }

    let session = session.to_string();
    let path = variant_folder(state, &auth.user.id.to_string(), &session, variant).join(filename);
    track_session(&session, Some(variant));
    let segment = segment_index(&session, filename, init_segment);
    state.socket.server_send(
        "HlsHeartbeat",
        vec![json!({ "sessionId": session, "variantIndex": variant, "segmentIndex": segment })],
    );
    if is_readable(&path) {
        return Ok(path);
    }

    let result = PENDING_SEGMENTS.wait(segment_key(&session, variant, segment));
    state.socket.server_send(
        "HlsSegmentRequest",
        vec![json!({ "sessionId": session, "assetId": id, "variantIndex": variant, "segmentIndex": segment })],
    );
    match result.await {
        Ok(_) => Ok(path),
        // the player moved to another quality and no longer waits for this segment.
        Err(error) if error == VARIANT_CHANGED => Err(ApiError::new(axum::http::StatusCode::CONFLICT, error)),
        Err(error) => Err(ApiError::internal(error)),
    }
}

const VARIANT_CHANGED: &str = "Variant changed";

fn is_readable(path: &Path) -> bool {
    std::fs::File::open(path).is_ok()
}

/// `getSegmentIndex`: `init.mp4` has no number, the client's hint or the segment after the last one.
fn segment_index(session: &str, filename: &str, init_segment: Option<i64>) -> i64 {
    let mut sessions = API_SESSIONS.lock().unwrap();
    let entry = sessions.entry(session.to_string()).or_default();
    if filename.ends_with(".mp4") {
        return init_segment.unwrap_or(entry.last_requested_segment.unwrap_or(-1) + 1);
    }
    let segment = segment_number(filename).unwrap_or(0);
    entry.last_requested_segment = Some(segment);
    segment
}

/// `endSession`.
pub async fn end_session(state: &AppState, auth: &AuthContext, id: Uuid, session: Uuid) -> ApiResult<()> {
    access::require(&mut state.db(), auth, Permission::AssetView, &[id]).await?;
    state.socket.server_send("HlsSessionEnd", vec![json!({ "sessionId": session })]);
    Ok(())
}

fn on_api_event(name: &str, event: &Value) {
    let session = event["sessionId"].as_str().unwrap_or_default();
    match name {
        "HlsSessionResult" => {
            PENDING_SESSIONS.complete(session, event);
            if let Some(error) = event["error"].as_str() {
                API_SESSIONS.lock().unwrap().remove(session);
                PENDING_SEGMENTS.reject_prefix(&format!("{session}:"), error);
            }
        }
        "HlsSessionEnd" => {
            API_SESSIONS.lock().unwrap().remove(session);
            PENDING_SEGMENTS.reject_prefix(&format!("{session}:"), "Session ended");
        }
        "HlsSegmentResult" => {
            let key = segment_key(
                session,
                event["variantIndex"].as_i64().unwrap_or(-1),
                event["segmentIndex"].as_i64().unwrap_or(-1),
            );
            PENDING_SEGMENTS.complete(&key, event);
        }
        _ => {}
    }
}

// the worker side.

struct Process {
    generation: u64,
    pid: u32,
}

struct Session {
    asset_id: String,
    owner_id: String,
    expires_at: Timestamp,
    last_activity: Instant,
    last_client_requested_segment: Option<i64>,
    last_completed_segment: Option<i64>,
    paused: bool,
    process: Option<Process>,
    starting: bool,
    start_segment: Option<i64>,
    variant_index: Option<i64>,
}

static WORKER_SESSIONS: LazyLock<Mutex<HashMap<String, Session>>> = LazyLock::new(Mutex::default);
static INTERFACES: LazyLock<VideoInterfaces> = LazyLock::new(VideoInterfaces::detect);
static GENERATION: Mutex<u64> = Mutex::new(0);
static CLEANUP_RUNNING: Mutex<bool> = Mutex::new(false);

fn signal(pid: u32, signal: libc::c_int) {
    // SAFETY: kill only sends a signal to the ffmpeg child this session started.
    unsafe { libc::kill(pid as libc::pid_t, signal) };
}

/// `stopTranscode`.
fn stop(session: &mut Session) {
    if let Some(process) = session.process.take() {
        // SIGTERM makes ffmpeg rename unfinished `.tmp` segments.
        signal(process.pid, libc::SIGKILL);
        session.last_completed_segment = None;
        session.paused = false;
    }
}

/// `applyBackpressure`: ffmpeg pauses when far ahead of the client and resumes as it catches up.
fn backpressure(session: &mut Session) {
    let (Some(completed), Some(requested)) = (session.last_completed_segment, session.last_client_requested_segment)
    else {
        return;
    };
    let lead = completed - requested;
    let Some(process) = &session.process else { return };
    if !session.paused && lead > BACKPRESSURE_PAUSE_SEGMENTS {
        signal(process.pid, libc::SIGSTOP);
        session.paused = true;
    } else if session.paused && lead < BACKPRESSURE_RESUME_SEGMENTS {
        signal(process.pid, libc::SIGCONT);
        session.paused = false;
    }
}

fn resume(session: &mut Session) {
    if session.paused
        && let Some(process) = &session.process
    {
        signal(process.pid, libc::SIGCONT);
        session.paused = false;
    }
}

fn is_session_pk_violation(error: &str) -> bool {
    error.contains("video_stream_session_pkey")
}

async fn on_session_request(state: AppState, event: Value) {
    let session = event["sessionId"].as_str().unwrap_or_default().to_string();
    let asset = event["assetId"].as_str().unwrap_or_default().to_string();
    let owner = event["ownerId"].as_str().unwrap_or_default().to_string();
    let expires_at = Timestamp::now() + jiff::SignedDuration::from_millis(LEASE_DURATION_MS);
    let inserted = db::execute(
        &state,
        r#"insert into "video_stream_session" ("id", "assetId", "expiresAt") values ($1::uuid, $2::uuid, $3::timestamptz) returning "id""#,
        vec![session.clone(), asset.clone(), js::iso(expires_at)],
    )
    .await;
    match inserted {
        Ok(_) => {
            WORKER_SESSIONS.lock().unwrap().insert(
                session.clone(),
                Session {
                    asset_id: asset,
                    owner_id: owner,
                    expires_at,
                    last_activity: Instant::now(),
                    last_client_requested_segment: None,
                    last_completed_segment: None,
                    paused: false,
                    process: None,
                    starting: false,
                    start_segment: None,
                    variant_index: None,
                },
            );
            start_inactivity_sweep(state.clone());
            state.socket.server_send("HlsSessionResult", vec![json!({ "sessionId": session })]);
        }
        // another worker already owns this session.
        Err(error) if is_session_pk_violation(&error.to_string()) => {}
        Err(error) => {
            tracing::error!("Failed to create HLS session {session}: {error}");
            state.socket.server_send(
                "HlsSessionResult",
                vec![json!({ "sessionId": session, "error": "Failed to create HLS session" })],
            );
        }
    }
}

/// `onSessionEnd`: stops ffmpeg, removes the segments and the session row.
async fn on_session_end(state: &AppState, session: &str) {
    let Some(mut ended) = WORKER_SESSIONS.lock().unwrap().remove(session) else {
        return;
    };
    stop(&mut ended);
    remove_session_dir(state, &ended.owner_id, session).await;
    let _ =
        db::execute(state, r#"delete from "video_stream_session" where "id" = $1::uuid"#, vec![session.into()]).await;
}

async fn remove_session_dir(state: &AppState, owner: &str, session: &str) {
    let dir = session_folder(state, owner, session);
    if let Err(error) = tokio::fs::remove_dir_all(&dir).await {
        if error.kind() == std::io::ErrorKind::NotFound {
            tracing::warn!("Session dir {} does not exist.", dir.display());
        } else {
            tracing::error!("Failed to remove {}: {error}", dir.display());
        }
    }
}

async fn on_heartbeat(state: AppState, event: Value) {
    let session = event["sessionId"].as_str().unwrap_or_default().to_string();
    let extended = {
        let mut sessions = WORKER_SESSIONS.lock().unwrap();
        let Some(current) = sessions.get_mut(&session) else { return };
        current.last_activity = Instant::now();
        if let Some(segment) = event["segmentIndex"].as_i64() {
            current.last_client_requested_segment = Some(segment);
            backpressure(current);
        }
        let remaining = current.expires_at.as_millisecond() - Timestamp::now().as_millisecond();
        if remaining < LEASE_DURATION_MS / 2 {
            current.expires_at = Timestamp::now() + jiff::SignedDuration::from_millis(LEASE_DURATION_MS);
            Some(current.expires_at)
        } else {
            None
        }
    };
    if let Some(expires_at) = extended {
        let _ = db::execute(
            &state,
            r#"update "video_stream_session" set "expiresAt" = $1::timestamptz where "id" = $2::uuid"#,
            vec![js::iso(expires_at), session],
        )
        .await;
    }
}

async fn on_segment_request(state: AppState, event: Value) {
    let session = event["sessionId"].as_str().unwrap_or_default().to_string();
    let variant = event["variantIndex"].as_i64().unwrap_or(0);
    let segment = event["segmentIndex"].as_i64().unwrap_or(0);
    {
        let mut sessions = WORKER_SESSIONS.lock().unwrap();
        let Some(current) = sessions.get_mut(&session) else { return };
        let session_variant = *current.variant_index.get_or_insert(variant);
        let start = *current.start_segment.get_or_insert(segment);
        let next = current.last_completed_segment.map_or(start, |c| c + 1);
        if session_variant != variant || segment < start || segment > next + 1 {
            stop(current);
            current.variant_index = Some(variant);
            current.start_segment = Some(segment);
        } else if current.process.is_some() {
            resume(current);
            return;
        } else if current.starting {
            tracing::debug!("Session {session} is already starting a transcode, skipping duplicate start request");
            return;
        }
        current.starting = true;
    }
    start_transcode(&state, &session, variant, segment).await;
    if let Some(current) = WORKER_SESSIONS.lock().unwrap().get_mut(&session) {
        current.starting = false;
    }
}

/// `startTranscode`: ffmpeg writing `seg_N.m4s` from `start` on, at the asset's constant frame rate.
async fn start_transcode(state: &AppState, session: &str, variant_index: i64, start: i64) {
    let Some((asset_id, owner_id)) =
        WORKER_SESSIONS.lock().unwrap().get(session).map(|s| (s.asset_id.clone(), s.owner_id.clone()))
    else {
        return;
    };
    let Ok(config) = db::config(state).await else { return };
    let query = format!(
        r#"select "asset"."originalPath", (select to_json(obj) from (select "asset_audio"."index", "asset_audio"."codecName", "asset_audio"."profile", "asset_audio"."bitrate" from (select 1) as "dummy" where "asset_audio"."assetId" is not null) as obj) as "audioStream", {VIDEO_STREAM}, {PACKETS} from "asset" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId" left join "asset_audio" on "asset"."id" = "asset_audio"."assetId" inner join "asset_video" on "asset"."id" = "asset_video"."assetId" inner join "asset_keyframe" on "asset"."id" = "asset_keyframe"."assetId" where "asset"."id" = $1::uuid"#
    );
    let asset = db::rows(state, &query, vec![asset_id.clone()]).await.ok().and_then(|rows| rows.into_iter().next());
    let Some(asset) = asset else {
        tracing::error!("Asset {asset_id} not found for HLS transcoding");
        return;
    };
    {
        let sessions = WORKER_SESSIONS.lock().unwrap();
        let Some(current) = sessions.get(session) else { return };
        if current.variant_index != Some(variant_index) || current.start_segment != Some(start) {
            return;
        }
    }

    let Some(&(resolution, codec, bitrate)) = usize::try_from(variant_index).ok().and_then(|i| VARIANTS.get(i)) else {
        tracing::error!("Variant {variant_index} out of range for asset {asset_id}");
        fail_session(state, session, &format!("Invalid variant index {variant_index}")).await;
        return;
    };
    let dir = variant_folder(state, &owner_id, session, variant_index);
    let _ = std::fs::create_dir_all(&dir);

    let info = StreamInfo { video: asset["videoStream"].clone(), packets: asset["packets"].clone() };
    let fps = info.fps();
    let gop = (SEGMENT_DURATION * fps).ceil();
    let seek = if start > 0 { (start as f64 * gop - 0.5) / fps } else { 0.0 };

    let mut ffmpeg_config = config["ffmpeg"].clone();
    ffmpeg_config["targetVideoCodec"] = json!(codec);
    ffmpeg_config["targetResolution"] = json!(resolution.to_string());
    ffmpeg_config["maxBitrate"] = json!(format!("{}k", (bitrate as f64 / 1000.0).round() as i64));
    ffmpeg_config["gopSize"] = json!(gop as i64);
    ffmpeg_config["crf"] = json!(crf(codec));
    let built = serde_json::from_value::<FfmpegConfig>(ffmpeg_config)
        .map_err(anyhow::Error::from)
        .and_then(|c| ffmpeg::Config::create_tuned(c, &INTERFACES, Tune { strict_gop: true, low_latency: true }));
    let built = match built {
        Ok(built) => built,
        Err(error) => {
            tracing::error!("Failed to create transcode config for variant {variant_index} asset {asset_id}: {error}");
            fail_session(state, session, &format!("Failed to start transcode: {error}")).await;
            return;
        }
    };
    let options = HlsOptions {
        init_filename: "init.mp4".into(),
        input_path: asset["originalPath"].as_str().unwrap_or_default().into(),
        packet_count: info.packets["packetCount"].as_i64().unwrap_or(0),
        playlist_filename: dir.join("playlist.m3u8").to_string_lossy().into(),
        seek_seconds: seek,
        segment_duration: SEGMENT_DURATION,
        segment_filename: dir.join("seg_%d.m4s").to_string_lossy().into(),
        start_segment: start,
        target: Target::All,
        time_base: info.time_base(),
        total_duration: num(&info.packets["totalDuration"]),
    };
    let args = built.hls_command(&options, &info.stream(), asset["audioStream"]["index"].as_i64());
    tracing::info!(
        "Starting HLS transcode for asset {asset_id} variant {variant_index} with command: ffmpeg {}",
        args.join(" ")
    );

    let child = tokio::process::Command::new(ffmpeg::ffmpeg_path())
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(false)
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            tracing::error!("Failed to spawn ffmpeg for asset {asset_id}: {error}");
            fail_session(state, session, "Transcoding process exited unexpectedly with code 1").await;
            return;
        }
    };
    let pid = child.id().unwrap_or(0);
    let generation = {
        let mut next = GENERATION.lock().unwrap();
        *next += 1;
        *next
    };
    {
        let mut sessions = WORKER_SESSIONS.lock().unwrap();
        match sessions.get_mut(session) {
            Some(current) => current.process = Some(Process { generation, pid }),
            None => {
                signal(pid, libc::SIGKILL);
                return;
            }
        }
    }

    let stderr = child.stderr.take();
    let collected = tokio::spawn(async move {
        let mut text = String::new();
        if let Some(mut stderr) = stderr {
            let _ = stderr.read_to_string(&mut text).await;
        }
        text
    });
    let state = state.clone();
    let session = session.to_string();
    let started = SystemTime::now();
    tokio::spawn(async move {
        let code = loop {
            tokio::select! {
            status = child.wait() => break status.ok().and_then(|s| s.code()),
            _ = tokio::time::sleep(Duration::from_millis(100)) => watch(&state, &session, &dir, generation, variant_index, started)}
        };
        watch(&state, &session, &dir, generation, variant_index, started);
        let stderr = collected.await.unwrap_or_default();
        let failed = {
            let mut sessions = WORKER_SESSIONS.lock().unwrap();
            let Some(current) = sessions.get_mut(&session) else { return };
            if current.process.as_ref().map(|p| p.generation) != Some(generation)
                || current.variant_index != Some(variant_index)
            {
                return;
            }
            current.paused = false;
            current.process = None;
            current.last_completed_segment = None;
            code.filter(|c| *c != 0)
        };
        if let Some(code) = failed {
            tracing::error!("FFmpeg exited with code {code} for variant {variant_index} asset {asset_id}\n{stderr}");
            fail_session(&state, &session, &format!("Transcoding process exited unexpectedly with code {code}")).await;
        }
    });
}

/// hlsenc renames `seg_N.m4s.tmp` to `seg_N.m4s` once a segment is whole, the api hears of each new one.
fn watch(state: &AppState, session: &str, dir: &Path, generation: u64, variant: i64, started: SystemTime) {
    let mut sessions = WORKER_SESSIONS.lock().unwrap();
    let Some(current) = sessions.get_mut(session) else { return };
    if current.process.as_ref().map(|p| p.generation) != Some(generation) {
        return;
    }
    loop {
        let Some(expected) = current.last_completed_segment.map(|c| c + 1).or(current.start_segment) else {
            return;
        };
        let modified = std::fs::metadata(dir.join(format!("seg_{expected}.m4s"))).and_then(|m| m.modified());
        let written = modified.as_ref().is_ok_and(|modified| *modified >= started);
        if !written {
            if let Ok(modified) = modified {
                tracing::debug!("hls {session}: seg_{expected} predates the transcode, {modified:?} < {started:?}");
            }
            return;
        }
        current.last_completed_segment = Some(expected);
        state.socket.server_send(
            "HlsSegmentResult",
            vec![json!({ "sessionId": session, "variantIndex": variant, "segmentIndex": expected })],
        );
        backpressure(current);
    }
}

async fn fail_session(state: &AppState, session: &str, error: &str) {
    state.socket.server_send("HlsSessionResult", vec![json!({ "sessionId": session, "error": error })]);
    on_session_end(state, session).await;
}

/// `removeInactiveSessions`, every minute while sessions are open.
fn start_inactivity_sweep(state: AppState) {
    let mut running = CLEANUP_RUNNING.lock().unwrap();
    if *running {
        return;
    }
    *running = true;
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(CLEANUP_INTERVAL).await;
            let inactive: Vec<String> = {
                let sessions = WORKER_SESSIONS.lock().unwrap();
                if sessions.is_empty() {
                    *CLEANUP_RUNNING.lock().unwrap() = false;
                    return;
                }
                sessions
                    .iter()
                    .filter(|(_, s)| s.last_activity.elapsed() > INACTIVITY_TIMEOUT)
                    .map(|(id, _)| id.clone())
                    .collect()
            };
            for session in inactive {
                state.socket.server_send("HlsSessionEnd", vec![json!({ "sessionId": session })]);
                on_session_end(&state, &session).await;
            }
        }
    });
}

/// `removeExpiredSessions`, on startup and as the nightly `HlsSessionCleanup` job.
async fn remove_expired(state: &AppState) -> anyhow::Result<()> {
    let mut connection = state.db();
    let mut tx = connection.transaction().await?;
    let mut lock = imora_core::db::raw::Sql::default();
    lock.push(&format!("select pg_advisory_lock({CLEANUP_LOCK})"));
    lock.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    let result = async {
        let expired = db::rows(
            state,
            r#"select "video_stream_session"."id", "asset"."ownerId" from "video_stream_session" inner join "asset" on "asset"."id" = "video_stream_session"."assetId" where "video_stream_session"."expiresAt" <= $1::timestamptz"#,
            vec![js::iso(Timestamp::now())],
        )
        .await?;
        for row in expired {
            let id = row["id"].as_str().unwrap_or_default();
            remove_session_dir(state, row["ownerId"].as_str().unwrap_or_default(), id).await;
            db::execute(state, r#"delete from "video_stream_session" where "id" = $1::uuid"#, vec![id.into()]).await?;
        }
        anyhow::Ok(())
    }
    .await;
    let mut unlock = imora_core::db::raw::Sql::default();
    unlock.push(&format!("select pg_advisory_unlock({CLEANUP_LOCK})"));
    unlock.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    tx.commit().await?;
    result
}

pub async fn cleanup_job(state: AppState, _: Value) -> anyhow::Result<JobStatus> {
    remove_expired(&state).await?;
    Ok(JobStatus::Success)
}

/// listens to the hls server events: always as gallery's api, and as its worker when jobs run here.
pub fn start(state: AppState) {
    let worker = state.jobs.microservices();
    let mut events = state.socket.server_events();
    if worker {
        let state = state.clone();
        tokio::spawn(async move {
            if let Err(error) = remove_expired(&state).await {
                tracing::warn!("unable to remove expired hls sessions: {error}");
            }
        });
    }
    tokio::spawn(async move {
        loop {
            let (name, event) = match events.recv().await {
                Ok(received) => received,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            };
            on_api_event(&name, &event);
            if !worker {
                continue;
            }
            let state = state.clone();
            match name.as_str() {
                "HlsSessionRequest" => {
                    tokio::spawn(on_session_request(state, event));
                }
                "HlsSessionEnd" => {
                    tokio::spawn(async move {
                        on_session_end(&state, event["sessionId"].as_str().unwrap_or_default()).await;
                    });
                }
                "HlsHeartbeat" => {
                    tokio::spawn(on_heartbeat(state, event));
                }
                "HlsSegmentRequest" => {
                    tokio::spawn(on_segment_request(state, event));
                }
                _ => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_like_javascript() {
        assert_eq!(to_fixed(29.97002997002997, 3), "29.970");
        assert_eq!(to_fixed(0.125, 2), "0.13");
        assert_eq!(to_fixed(1.0, 6), "1.000000");
        assert_eq!(to_fixed(1.9999995, 6), "1.999999");
        assert_eq!(to_fixed(2.675, 2), "2.67");
        assert_eq!(to_fixed(-0.0001, 2), "-0.00");
        assert_eq!(to_fixed(59.94005994005994, 3), "59.940");
    }

    #[test]
    fn segment_names() {
        assert_eq!(segment_number("seg_12.m4s"), Some(12));
        assert_eq!(segment_number("init.mp4"), None);
        assert_eq!(segment_number("seg_.m4s"), None);
    }
}
