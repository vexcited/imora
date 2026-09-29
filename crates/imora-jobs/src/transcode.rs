//! gallery's video conversion: `AssetEncodeVideoQueueAll` and `AssetEncodeVideo`, which write an
//! h264 or other target `encoded_video` file when the original isn't playable as is.

use std::sync::OnceLock;

use serde_json::{Value, json};

use super::{JobItem, db, worker::JobStatus};
use imora_core::{state::AppState, storage as storage_core};
use imora_media::ffmpeg::{self, FfmpegConfig, Target, VideoFormat, VideoInterfaces, VideoStream};

/// `MediaService.onBootstrap`, read once like gallery does at startup.
fn interfaces() -> &'static VideoInterfaces {
    static INTERFACES: OnceLock<VideoInterfaces> = OnceLock::new();
    INTERFACES.get_or_init(VideoInterfaces::detect)
}

/// `AssetEncodeVideoQueueAll`.
pub async fn queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    let sql = if force {
        r#"select "asset"."id" from "asset" where "asset"."type" = 'VIDEO' and "asset"."deletedAt" is null"#
    } else {
        r#"select "asset"."id" from "asset" where "asset"."type" = 'VIDEO' and not exists (select "asset_file"."id" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'encoded_video') and "asset"."deletedAt" is null"#
    };
    let rows = db::rows(&state, sql, vec![]).await?;
    for batch in rows.chunks(1000) {
        let jobs = batch.iter().map(|row| JobItem::new("AssetEncodeVideo", json!({ "id": row["id"] }))).collect();
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

const ASSET_SQL: &str = r#"select "asset"."id", "asset"."ownerId", "asset"."originalPath", (select coalesce(json_agg(agg), '[]') from (select "asset_file"."id", "asset_file"."path", "asset_file"."type", "asset_file"."isEdited" from "asset_file" where "asset_file"."assetId" = "asset"."id") as agg) as "files", (select to_json(obj) from (select "asset_audio"."index", "asset_audio"."codecName", "asset_audio"."profile", "asset_audio"."bitrate" from (select 1) as "dummy" where "asset_audio"."assetId" is not null) as obj) as "audioStream", (select to_json(obj) from (select "asset_video"."index", "asset_video"."codecName", "asset_video"."profile", "asset_video"."level", "asset_video"."bitrate", "asset_exif"."exifImageWidth" as "width", "asset_exif"."exifImageHeight" as "height", "asset_video"."pixelFormat", "asset_video"."frameCount", "asset_exif"."fps" as "frameRate", "asset_video"."timeBase", case when "asset_exif"."orientation" = '6' then -90 when "asset_exif"."orientation" = '8' then 90 when "asset_exif"."orientation" = '3' then 180 else 0 end as "rotation", "asset_video"."colorPrimaries", "asset_video"."colorMatrix", "asset_video"."colorTransfer", "asset_video"."dvProfile", "asset_video"."dvLevel", "asset_video"."dvBlSignalCompatibilityId" from (select 1) as "dummy" where "asset_video"."assetId" is not null) as obj) as "videoStream", (select to_json(obj) from (select "asset_video"."formatName", "asset_video"."formatLongName", "asset"."duration", "asset_video"."bitrate" from (select 1) as "dummy" where "asset_video"."assetId" is not null) as obj) as "format" from "asset" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId" inner join "asset_video" on "asset_video"."assetId" = "asset"."id" left join "asset_audio" on "asset_audio"."assetId" = "asset"."id" where "asset"."id" = $1::uuid and "asset"."type" = 'VIDEO'"#;

/// `AssetEncodeVideo`.
pub async fn encode(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let id = data["id"].as_str().unwrap_or_default();
    let rows = db::rows(&state, ASSET_SQL, vec![id.to_owned()]).await?;
    let Some(asset) = rows.into_iter().next() else { return Ok(JobStatus::Failed) };
    let owner = asset["ownerId"].as_str().unwrap_or_default();
    let input = std::path::PathBuf::from(asset["originalPath"].as_str().unwrap_or_default());
    let output = storage_core::nested_path(&state, "encoded-video", owner, &format!("{id}.mp4"));
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let dimensions = &asset["videoStream"];
    if dimensions.is_object()
        && (dimensions["height"].as_i64().unwrap_or(0) == 0 || dimensions["width"].as_i64().unwrap_or(0) == 0)
    {
        tracing::warn!("Skipped transcoding for asset {id}: no video dimensions");
        return Ok(JobStatus::Failed);
    }
    let (Ok(video), Ok(format)) = (
        serde_json::from_value::<VideoStream>(asset["videoStream"].clone()),
        serde_json::from_value::<VideoFormat>(asset["format"].clone()),
    ) else {
        tracing::warn!("Skipped transcoding for asset {id}: missing metadata; re-run extraction first");
        return Ok(JobStatus::Failed);
    };
    let audio = asset["audioStream"].as_object().cloned();
    let audio_codec = audio.as_ref().and_then(|a| a.get("codecName")).and_then(Value::as_str).map(str::to_string);
    let audio_index = audio.as_ref().and_then(|a| a.get("index")).and_then(Value::as_i64);

    let mut config = FfmpegConfig::from_config(&db::config(&state).await?)?;
    let target = transcode_target(&config, &video, audio.is_some(), audio_codec.as_deref());
    if target == Target::None && !is_remux_required(&config, &format) {
        let encoded = asset["files"]
            .as_array()
            .and_then(|files| files.iter().find(|f| f["type"] == "encoded_video" && f["isEdited"] == false))
            .cloned();
        if let Some(file) = encoded {
            tracing::info!("Transcoded video exists for asset {id}, but is no longer required. Deleting...");
            state.jobs.queue(JobItem::new("FileDelete", json!({ "files": [file["path"]] }))).await?;
            db::execute(
                &state,
                r#"delete from "asset_file" where "id" = any($1::uuid[])"#,
                vec![format!("{{{}}}", file["id"].as_str().unwrap_or_default())],
            )
            .await?;
        } else {
            tracing::debug!("Asset {id} does not require transcoding based on current policy, skipping");
        }
        return Ok(JobStatus::Skipped);
    }

    let command = ffmpeg::Config::create(config.clone(), interfaces())?.command(target, &video, audio_index, None);
    if config.accel == "disabled" {
        tracing::info!("Transcoding video {id} without hardware acceleration");
    } else {
        let decoding = if config.accel_decode { "" } else { " software" };
        tracing::info!(
            "Transcoding video {id} with {}-accelerated encoding and{decoding} decoding",
            config.accel.to_uppercase()
        );
    }

    if let Err(error) = ffmpeg::transcode(&input, &output, &command).await {
        tracing::error!("Error occurred during transcoding: {error}");
        if config.accel == "disabled" {
            return Ok(JobStatus::Failed);
        }
        let mut partial = false;
        if config.accel_decode {
            tracing::error!("Retrying with {}-accelerated encoding and software decoding", config.accel.to_uppercase());
            config.accel_decode = false;
            let command =
                ffmpeg::Config::create(config.clone(), interfaces())?.command(target, &video, audio_index, None);
            match ffmpeg::transcode(&input, &output, &command).await {
                Ok(()) => partial = true,
                Err(error) => tracing::error!("Error occurred during transcoding: {error}"),
            }
        }
        if !partial {
            tracing::error!("Retrying with {} acceleration disabled", config.accel.to_uppercase());
            config.accel = "disabled".into();
            let command =
                ffmpeg::Config::create(config.clone(), interfaces())?.command(target, &video, audio_index, None);
            ffmpeg::transcode(&input, &output, &command).await?;
        }
    }
    tracing::info!("Successfully encoded {id}");

    db::execute(
        &state,
        r#"insert into "asset_file" ("assetId", "type", "path", "isEdited") values ($1::uuid, $2, $3, $4::boolean) on conflict ("assetId", "type", "isEdited") do update set "path" = "excluded"."path""#,
        vec![id.to_owned(), "encoded_video".into(), output.to_string_lossy().to_string(), "false".into()],
    )
    .await?;
    Ok(JobStatus::Success)
}

/// `getTranscodeTarget`.
fn transcode_target(config: &FfmpegConfig, video: &VideoStream, has_audio: bool, audio_codec: Option<&str>) -> Target {
    let audio = has_audio
        && match config.transcode.as_str() {
            "disabled" => false,
            "all" => true,
            _ => !config.accepted_audio_codecs.iter().any(|c| Some(c.as_str()) == audio_codec),
        };
    let video = is_video_transcode_required(config, video);
    match (audio, video) {
        (true, true) => Target::All,
        (true, false) => Target::Audio,
        (false, true) => Target::Video,
        (false, false) => Target::None,
    }
}

/// `isVideoTranscodeRequired`.
fn is_video_transcode_required(config: &FfmpegConfig, video: &VideoStream) -> bool {
    let scaling = config.target_resolution != "original";
    // `Number.parseInt` of a non number is NaN, and any comparison with NaN is false.
    let larger_than_target = scaling
        && ffmpeg::parse_int(&config.target_resolution).is_some_and(|target| video.height.min(video.width) > target);
    let max_bitrate = parse_bitrate(&config.max_bitrate);
    let larger_than_bitrate = max_bitrate > 0 && video.bitrate > max_bitrate;
    let accepted = config.accepted_video_codecs.iter().any(|c| Some(c.as_str()) == video.codec_name.as_deref());
    let required = !accepted || !video.pixel_format.ends_with("420p");
    match config.transcode.as_str() {
        "disabled" => false,
        "all" => true,
        "required" => required,
        "optimal" => required || larger_than_target,
        "bitrate" => required || larger_than_bitrate,
        _ => false,
    }
}

/// `parseBitrateToBps`.
fn parse_bitrate(text: &str) -> i64 {
    let Some(value) = ffmpeg::parse_int(text) else {
        tracing::info!("Maximum bitrate '{text} is not a number and will be ignored.");
        return 0;
    };
    let lower = text.to_lowercase();
    if lower.ends_with('k') {
        value * 1000
    } else if lower.ends_with('m') {
        value * 1_000_000
    } else {
        value
    }
}

/// `isRemuxRequired`.
fn is_remux_required(config: &FfmpegConfig, format: &VideoFormat) -> bool {
    if config.transcode == "disabled" {
        return false;
    }
    let mapped = match format.format_long_name.as_deref() {
        Some("QuickTime / MOV") => Some("mov"),
        Some("Matroska / WebM") => Some("webm"),
        _ => None,
    };
    let name = mapped.or(format.format_name.as_deref()).unwrap_or_default();
    name != "mp4" && !config.accepted_containers.iter().any(|c| c == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bitrates_like_gallery() {
        assert_eq!(parse_bitrate("4500k"), 4_500_000);
        assert_eq!(parse_bitrate("6M"), 6_000_000);
        assert_eq!(parse_bitrate("300"), 300);
        assert_eq!(parse_bitrate("abc"), 0);
    }
}
