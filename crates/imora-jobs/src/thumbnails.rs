//! gallery's `MediaService` thumbnail jobs: queue all, per asset thumbnails and person portraits.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{JobItem, db, worker::JobStatus};
use imora_core::{config::process_invalid_images, state::AppState, storage::nested_path};
use imora_media::{
    exiftool,
    ffmpeg::{self, FfmpegConfig, Target, VideoFormat, VideoStream},
    sharp::{self, Colorspace, Crop, Format, Input, Options, Raw},
};

const FACE_THUMBNAIL_SIZE: i32 = 250;

const RAW: &[&str] = &[
    ".3fr", ".ari", ".arw", ".cap", ".cin", ".cr2", ".cr3", ".crw", ".dcr", ".dng", ".erf", ".fff", ".iiq", ".k25",
    ".kdc", ".mrw", ".nef", ".nrw", ".orf", ".ori", ".pef", ".psd", ".raf", ".raw", ".rw2", ".rwl", ".sr2", ".srf",
    ".srw", ".x3f",
];
const WEB_SUPPORTED: &[&str] = &[".avif", ".bmp", ".gif", ".jfif", ".jpeg", ".jpg", ".png", ".webp"];
const TRANSPARENT_CAPABLE: &[&str] =
    &[".avif", ".bmp", ".gif", ".heic", ".heif", ".hif", ".jxl", ".png", ".svg", ".tif", ".tiff", ".webp"];
/// `mimeTypes.webUnsupportedImage`, for the fullsize backfill of queue all.
const WEB_UNSUPPORTED: &[&str] = &[
    ".3fr", ".ari", ".arw", ".cap", ".cin", ".cr2", ".cr3", ".crw", ".dcr", ".dng", ".erf", ".fff", ".iiq", ".k25",
    ".kdc", ".mrw", ".nef", ".nrw", ".orf", ".ori", ".pef", ".psd", ".raf", ".raw", ".rw2", ".rwl", ".sr2", ".srf",
    ".srw", ".x3f", ".heic", ".heif", ".hif", ".insp", ".jp2", ".jpe", ".jxl", ".mpo", ".svg", ".tif", ".tiff",
];

/// `path.extname(name).toLowerCase()`.
fn extension(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    match base.rfind('.') {
        Some(0) | None => String::new(),
        Some(index) => base[index..].to_lowercase(),
    }
}

fn is_raw(name: &str) -> bool {
    RAW.contains(&extension(name).as_str())
}

fn is_web_supported(name: &str) -> bool {
    WEB_SUPPORTED.contains(&extension(name).as_str())
}

fn can_be_transparent(name: &str) -> bool {
    TRANSPARENT_CAPABLE.contains(&extension(name).as_str())
}

/// `StorageCore.getImagePath`.
fn image_path(state: &AppState, asset: &Value, kind: &str, format: &str, edited: bool) -> PathBuf {
    let id = asset["id"].as_str().unwrap_or_default();
    let owner = asset["ownerId"].as_str().unwrap_or_default();
    let suffix = if edited { "_edited" } else { "" };
    nested_path(state, "thumbs", owner, &format!("{id}_{kind}{suffix}.{format}"))
}

fn ensure_folder(path: &Path) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(())
}

/// `UpsertFileOptions`.
#[derive(Clone, Debug)]
struct NewFile {
    kind: &'static str,
    path: PathBuf,
    is_edited: bool,
    is_progressive: bool,
    is_transparent: bool,
}

/// `AssetGenerateThumbnailsQueueAll`.
pub async fn queue_all(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let force = data.get("force").and_then(Value::as_bool) == Some(true);
    let config = db::config(&state).await?;
    let fullsize = config.pointer("/image/fullsize/enabled").and_then(Value::as_bool) == Some(true);

    let mut sql = String::from(r#"select "asset"."id", "asset"."isEdited" from "asset""#);
    if !force {
        sql.push_str(r#" inner join "asset_job_status" on "asset_job_status"."assetId" = "asset"."id""#);
    }
    sql.push_str(r#" where "asset"."deletedAt" is null and "asset"."visibility" != 'hidden'"#);
    if !force {
        let file =
            |kind: &str| format!(r#"select from "asset_file" where "assetId" = "asset"."id" and "type" = '{kind}'"#);
        let mut conditions = vec![
            format!("not exists ({})", file("thumbnail")),
            format!("not exists ({})", file("preview")),
            format!(
                r#"("asset"."isEdited" = true and not exists ({} and "asset_file"."isEdited" = true))"#,
                file("fullsize")
            ),
            r#""asset"."thumbhash" is null"#.to_owned(),
        ];
        if fullsize {
            let patterns = WEB_UNSUPPORTED.iter().map(|ext| format!("'%{ext}'")).collect::<Vec<_>>().join(", ");
            conditions.push(format!(
                r#"(not exists ({}) and f_unaccent(asset."originalFileName") like any(array[{patterns}]::text[]))"#,
                file("fullsize")
            ));
        }
        sql.push_str(&format!(" and ({})", conditions.join(" or ")));
    }

    let rows = db::rows(&state, &sql, vec![]).await?;
    for batch in rows.chunks(1000) {
        let mut jobs = Vec::new();
        for row in batch {
            let id = row["id"].clone();
            let edited = row["isEdited"].as_bool() == Some(true);
            if force || !edited {
                jobs.push(JobItem::new("AssetGenerateThumbnails", json!({ "id": id })));
            }
            if edited {
                jobs.push(JobItem::new("AssetEditThumbnailGeneration", json!({ "id": id })));
            }
        }
        state.jobs.queue_all(jobs).await?;
    }

    let people_sql = if force {
        r#"select "person".* from "person""#
    } else {
        r#"select "person".* from "person" where "person"."thumbnailPath" = ''"#
    };
    let people = db::rows(&state, people_sql, vec![]).await?;
    for batch in people.chunks(1000) {
        let mut jobs = Vec::new();
        for person in batch {
            let owner = person["ownerId"].as_str().unwrap_or_default().to_owned();
            let group = person["personGroupId"].as_str().unwrap_or_default().to_owned();
            if person["faceAssetId"].is_null() {
                let face = db::rows(
                    &state,
                    r#"select "asset_face".* from "asset_face" where "asset_face"."personGroupId" = $1::uuid and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true"#,
                    vec![group.clone()],
                )
                .await?;
                let Some(face) = face.first() else {
                    continue;
                };
                db::execute(
                    &state,
                    r#"update "person" set "ownerId" = $1::uuid, "personGroupId" = $2::uuid, "faceAssetId" = $3::uuid where "person"."ownerId" = $4::uuid and "person"."personGroupId" = $5::uuid"#,
                    vec![owner.clone(), group.clone(), face["id"].as_str().unwrap_or_default().to_owned(), owner.clone(), group.clone()],
                )
                .await?;
            }
            jobs.push(JobItem::new("PersonGenerateThumbnail", json!({ "ownerId": owner, "personGroupId": group })));
        }
        state.jobs.queue_all(jobs).await?;
    }
    Ok(JobStatus::Success)
}

/// `getForGenerateThumbnailJob`.
async fn thumbnail_asset(state: &AppState, id: &str) -> anyhow::Result<Option<Value>> {
    let sql = r#"select "asset"."id", "asset"."visibility", "asset"."originalFileName", "asset"."originalPath", "asset"."ownerId", encode("asset"."thumbhash", 'hex') as "thumbhash", "asset"."type", (select coalesce(json_agg(agg), '[]') from (select "asset_file"."id", "asset_file"."path", "asset_file"."type", "asset_file"."isEdited", "asset_file"."isProgressive", "asset_file"."isTransparent" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" in ('thumbnail', 'preview', 'fullsize')) as agg) as "files", (select coalesce(json_agg(agg), '[]') from (select "asset_edit"."action", "asset_edit"."parameters" from "asset_edit" where "asset_edit"."assetId" = "asset"."id") as agg) as "edits", to_json("asset_exif") as "exifInfo", (select to_json(obj) from (select "asset_video"."index", "asset_video"."codecName", "asset_video"."profile", "asset_video"."level", "asset_video"."bitrate", "asset_exif"."exifImageWidth" as "width", "asset_exif"."exifImageHeight" as "height", "asset_video"."pixelFormat", "asset_video"."frameCount", "asset_exif"."fps" as "frameRate", "asset_video"."timeBase", case when "asset_exif"."orientation" = '6' then -90 when "asset_exif"."orientation" = '8' then 90 when "asset_exif"."orientation" = '3' then 180 else 0 end as "rotation", "asset_video"."colorPrimaries", "asset_video"."colorMatrix", "asset_video"."colorTransfer", "asset_video"."dvProfile", "asset_video"."dvLevel", "asset_video"."dvBlSignalCompatibilityId" from (select 1) as "dummy" where "asset_video"."assetId" is not null) as obj) as "videoStream", (select to_json(obj) from (select "asset_video"."formatName", "asset_video"."formatLongName", "asset"."duration", "asset_video"."bitrate" from (select 1) as "dummy" where "asset_video"."assetId" is not null) as obj) as "format" from "asset" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId" left join "asset_video" on "asset_video"."assetId" = "asset"."id" where "asset"."id" = $1::uuid"#;
    Ok(db::rows(state, sql, vec![id.to_owned()]).await?.into_iter().next())
}

/// `AssetGenerateThumbnails`.
pub async fn generate(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let id = data["id"].as_str().unwrap_or_default().to_owned();
    let config = db::config(&state).await?;
    let Some(asset) = thumbnail_asset(&state, &id).await? else {
        tracing::warn!("Thumbnail generation failed for asset {id}: not found in database or missing metadata");
        return Ok(JobStatus::Failed);
    };
    if asset["visibility"] == "hidden" {
        tracing::trace!("Thumbnail generation skipped for asset {id}: not visible");
        return Ok(JobStatus::Skipped);
    }

    let original = PathBuf::from(asset["originalPath"].as_str().unwrap_or_default());
    let kind = asset["type"].as_str().unwrap_or_default();
    let is_gif = asset["originalFileName"].as_str().unwrap_or_default().to_lowercase().ends_with(".gif");
    let mut generated = if kind == "VIDEO" || is_gif {
        video_thumbnails(&state, &asset, &config, &original).await?
    } else if kind == "IMAGE" {
        image_thumbnails(&state, &asset, &config, false, &original).await?
    } else {
        tracing::warn!("Skipping thumbnail generation for asset {id}: {kind} is not an image or video");
        return Ok(JobStatus::Skipped);
    };

    let edited = edited_thumbnails(&state, &asset, &config, &original).await?;
    let thumbhash = match edited {
        Some(edited) => {
            generated.files.extend(edited.files);
            edited.thumbhash
        }
        None => generated.thumbhash.clone(),
    };

    let old_files = asset["files"].as_array().cloned().unwrap_or_default();
    sync_files(&state, &id, &old_files, &generated.files).await?;

    let thumbhash_hex: String = thumbhash.iter().map(|b| format!("{b:02x}")).collect();
    if asset["thumbhash"].as_str() != Some(thumbhash_hex.as_str()) {
        db::execute(
            &state,
            r#"update "asset" set "id" = $1::uuid, "thumbhash" = decode($2, 'hex') where "id" = $3::uuid"#,
            vec![id.clone(), thumbhash_hex, id.clone()],
        )
        .await?;
    }
    Ok(JobStatus::Success)
}

struct Generated {
    files: Vec<NewFile>,
    thumbhash: Vec<u8>,
}

/// `isSRGB`: srgb in the colourspace or profile, else 8 bits, else assumed.
fn is_srgb(exif: &Value) -> bool {
    let colorspace = exif["colorspace"].as_str().filter(|s| !s.is_empty());
    let profile = exif["profileDescription"].as_str().filter(|s| !s.is_empty());
    if colorspace.is_some() || profile.is_some() {
        return [colorspace, profile].iter().flatten().any(|s| s.to_lowercase().contains("srgb"));
    }
    if let Some(bits) = exif["bitsPerSample"].as_i64().filter(|b| *b != 0) {
        return bits == 8;
    }
    true
}

/// `extractImage`: the first embedded preview at least the preview size.
async fn extract_image(path: &Path, min_size: i32) -> Option<(Vec<u8>, &'static str)> {
    for (tag, format) in
        [("JpgFromRaw2", "jpeg"), ("JpgFromRaw", "jpeg"), ("PreviewJXL", "jxl"), ("PreviewImage", "jpeg")]
    {
        match exiftool::extract_binary_tag(tag, path).await {
            Ok(buffer) => {
                tracing::debug!("Successfully extracted {tag} buffer from image");
                let size = tokio::task::spawn_blocking({
                    let buffer = buffer.clone();
                    move || sharp::metadata(Input::Buffer(&buffer))
                })
                .await
                .ok()?
                .ok()
                .map(|(w, h, _)| w.min(h));
                return (size.unwrap_or(0) >= min_size).then_some((buffer, format));
            }
            Err(error) => tracing::debug!("Could not extract {tag} buffer from image: {error}"),
        }
    }
    None
}

/// the edits an asset carries, as sharp applies them: a crop, then 90 degree turns and mirrors.
struct Edits {
    crop: Option<Crop>,
    /// sharp's `affine([[a, b], [c, d]])`, applied after the resize.
    affine: Option<[f64; 4]>,
}

/// `createAffineMatrix` of the rotate and mirror edits, read back as a rotation and a flop.
fn edits(asset: &Value) -> Option<Edits> {
    let list = asset["edits"].as_array()?;
    if list.is_empty() {
        return None;
    }
    let crop = list.iter().find(|e| e["action"] == "crop").map(|e| {
        let p = &e["parameters"];
        Crop {
            x: p["x"].as_f64().unwrap_or(0.0),
            y: p["y"].as_f64().unwrap_or(0.0),
            width: p["width"].as_f64().unwrap_or(0.0),
            height: p["height"].as_f64().unwrap_or(0.0),
        }
    });
    // transformation-matrix's `compose`, then sharp's `affine([[a, b], [c, d]])`.
    let mut m = [1.0f64, 0.0, 0.0, 1.0];
    for edit in list {
        let next = match edit["action"].as_str() {
            Some("rotate") => {
                let theta = -edit["parameters"]["angle"].as_f64().unwrap_or(0.0) * std::f64::consts::PI / 180.0;
                [theta.cos(), theta.sin(), -theta.sin(), theta.cos()]
            }
            Some("mirror") => {
                if edit["parameters"]["axis"] == "horizontal" {
                    [-1.0, 0.0, 0.0, 1.0]
                } else {
                    [1.0, 0.0, 0.0, -1.0]
                }
            }
            _ => continue,
        };
        m = [
            m[0] * next[0] + m[2] * next[1],
            m[1] * next[0] + m[3] * next[1],
            m[0] * next[2] + m[2] * next[3],
            m[1] * next[2] + m[3] * next[3],
        ];
    }
    let affine = list.iter().any(|e| e["action"] == "rotate" || e["action"] == "mirror").then_some(m);
    Some(Edits { crop, affine })
}

/// `generateImageThumbnails`.
async fn image_thumbnails(
    state: &AppState,
    asset: &Value,
    config: &Value,
    use_edits: bool,
    original: &Path,
) -> anyhow::Result<Generated> {
    let image = &config["image"];
    let exif = &asset["exifInfo"];
    let file_name = asset["originalFileName"].as_str().unwrap_or_default();
    let original_path = asset["originalPath"].as_str().unwrap_or_default();

    let preview_size = image["preview"]["size"].as_i64().unwrap_or(1440) as i32;
    let extract_embedded = image["extractEmbedded"].as_bool() == Some(true) && is_raw(file_name);
    let extracted = if extract_embedded { extract_image(original, preview_size).await } else { None };
    let generate_fullsize = ((image["fullsize"]["enabled"].as_bool() == Some(true)
        || exif["projectionType"] == "EQUIRECTANGULAR")
        && !is_web_supported(original_path))
        || use_edits;
    let convert_fullsize =
        generate_fullsize && extracted.as_ref().is_none_or(|(_, format)| !is_web_supported(&format!(" .{format}")));

    let colorspace =
        if is_srgb(exif) { Colorspace::Srgb } else { Colorspace::parse(image["colorspace"].as_str().unwrap_or("p3")) };
    // only extracted images, which lost their exif, get an explicit orientation.
    let orientation = extracted
        .as_ref()
        .and_then(|_| exif["orientation"].as_str().and_then(|o| o.parse::<i32>().ok()).filter(|o| *o != 0));
    let decode_options = Options {
        colorspace: Some(colorspace),
        process_invalid_images: process_invalid_images(),
        orientation,
        size: (!convert_fullsize).then_some(preview_size),
        crop: None,
        affine: None,
    };
    let is_transparent_input = extracted.is_none() && can_be_transparent(original_path);
    let raw = {
        let extracted = extracted.clone();
        let original = original.to_path_buf();
        tokio::task::spawn_blocking(move || -> anyhow::Result<(Raw, bool)> {
            let raw = match &extracted {
                Some((buffer, _)) => sharp::decode(Input::Buffer(buffer), &decode_options)?,
                None => sharp::decode(Input::File(&original), &decode_options)?,
            };
            let transparent = if is_transparent_input { sharp::metadata(Input::File(&original))?.2 } else { false };
            Ok((raw, transparent))
        })
        .await??
    };
    let (raw, is_transparent) = raw;

    let preview_format = Format::parse(image["preview"]["format"].as_str().unwrap_or("jpeg"));
    let thumbnail_format = Format::parse(image["thumbnail"]["format"].as_str().unwrap_or("webp"));
    for format in [preview_format, thumbnail_format] {
        if is_transparent && format == Format::Jpeg {
            tracing::warn!(
                "Asset {} has transparency but the configured format is jpeg which does not support it, consider using a format that does, such as webp",
                asset["id"].as_str().unwrap_or_default()
            );
        }
    }

    let progressive =
        |section: &str, format: Format| image[section]["progressive"].as_bool() == Some(true) && format != Format::Webp;
    let preview = NewFile {
        kind: "preview",
        path: image_path(state, asset, "preview", preview_format.extension(), use_edits),
        is_edited: use_edits,
        is_progressive: progressive("preview", preview_format),
        is_transparent,
    };
    let thumbnail = NewFile {
        kind: "thumbnail",
        path: image_path(state, asset, "thumbnail", thumbnail_format.extension(), use_edits),
        is_edited: use_edits,
        is_progressive: progressive("thumbnail", thumbnail_format),
        is_transparent,
    };
    ensure_folder(&preview.path)?;

    let applied = if use_edits { edits(asset) } else { None };
    let base = Options {
        colorspace: Some(colorspace),
        process_invalid_images: false,
        orientation: None,
        size: None,
        crop: applied.as_ref().and_then(|e| e.crop),
        affine: applied.as_ref().and_then(|e| e.affine),
    };
    let quality = |section: &str| image[section]["quality"].as_i64().unwrap_or(80) as i32;
    let size = |section: &str| image[section]["size"].as_i64().map(|s| s as i32);
    let mut fullsize: Option<NewFile> = None;
    let fullsize_format = Format::parse(image["fullsize"]["format"].as_str().unwrap_or("jpeg"));
    if convert_fullsize {
        fullsize = Some(NewFile {
            kind: "fullsize",
            path: image_path(state, asset, "fullsize", fullsize_format.extension(), use_edits),
            is_edited: use_edits,
            is_progressive: progressive("fullsize", fullsize_format),
            is_transparent,
        });
    }

    let thumbhash = {
        let raw = raw.clone();
        let base = base.clone();
        let preview = preview.clone();
        let thumbnail = thumbnail.clone();
        let fullsize = fullsize.clone();
        let (preview_q, thumbnail_q, fullsize_q) = (quality("preview"), quality("thumbnail"), quality("fullsize"));
        let (preview_size, thumbnail_size) = (size("preview"), size("thumbnail"));
        let (preview_p, thumbnail_p) = (progressive_flag(image, "preview"), progressive_flag(image, "thumbnail"));
        let fullsize_p = progressive_flag(image, "fullsize");
        tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
            let mut outputs = vec![
                sharp::Output {
                    options: Options { size: thumbnail_size, ..base.clone() },
                    format: thumbnail_format,
                    quality: thumbnail_q,
                    progressive: thumbnail_p,
                    path: &thumbnail.path,
                },
                sharp::Output {
                    options: Options { size: preview_size, ..base.clone() },
                    format: preview_format,
                    quality: preview_q,
                    progressive: preview_p,
                    path: &preview.path,
                },
            ];
            if let Some(fullsize) = &fullsize {
                outputs.push(sharp::Output {
                    options: base.clone(),
                    format: fullsize_format,
                    quality: fullsize_q,
                    progressive: fullsize_p,
                    path: &fullsize.path,
                });
            }
            sharp::generate(&raw, &base, &outputs)
        })
        .await??
    };

    if !convert_fullsize
        && generate_fullsize
        && let Some((buffer, "jpeg")) = &extracted
    {
        let file = NewFile {
            kind: "fullsize",
            path: image_path(state, asset, "fullsize", "jpeg", false),
            is_edited: false,
            is_progressive: image["fullsize"]["progressive"].as_bool() == Some(true) && fullsize_format != Format::Webp,
            is_transparent,
        };
        ensure_folder(&file.path)?;
        tokio::fs::write(&file.path, buffer).await?;
        let mut tags = Vec::new();
        if let Some(orientation) = exif["orientation"].as_str().and_then(|o| o.parse::<i64>().ok()).filter(|o| *o != 0)
        {
            tags.push(("Orientation#", orientation.to_string()));
        }
        if let Some(colorspace) = exif["colorspace"].as_str() {
            tags.push(("ColorSpace", colorspace.to_owned()));
        }
        if let Err(error) = exiftool::write(&file.path, &tags).await {
            tracing::warn!("Could not write exif data to image: {error}");
        }
        fullsize = Some(file);
    }

    if exif["projectionType"] == "EQUIRECTANGULAR" {
        for target in std::iter::once(&preview.path).chain(fullsize.as_ref().map(|f| &f.path)) {
            if let Err(error) = exiftool::copy_tag_group("XMP-GPano", original, target).await {
                tracing::warn!("Could not copy tag data to image: {error}");
            }
        }
    }

    let mut files = vec![preview, thumbnail];
    files.extend(fullsize);
    Ok(Generated { files, thumbhash })
}

fn progressive_flag(image: &Value, section: &str) -> bool {
    image[section]["progressive"].as_bool() == Some(true)
}

/// `generateVideoThumbnails`: two ffmpeg passes, then the thumbhash of the preview.
async fn video_thumbnails(
    state: &AppState,
    asset: &Value,
    config: &Value,
    original: &Path,
) -> anyhow::Result<Generated> {
    let image = &config["image"];
    let preview_format = Format::parse(image["preview"]["format"].as_str().unwrap_or("jpeg"));
    let thumbnail_format = Format::parse(image["thumbnail"]["format"].as_str().unwrap_or("webp"));
    let preview = NewFile {
        kind: "preview",
        path: image_path(state, asset, "preview", preview_format.extension(), false),
        is_edited: false,
        is_progressive: false,
        is_transparent: false,
    };
    let thumbnail = NewFile {
        kind: "thumbnail",
        path: image_path(state, asset, "thumbnail", thumbnail_format.extension(), false),
        is_edited: false,
        is_progressive: false,
        is_transparent: false,
    };
    ensure_folder(&preview.path)?;

    let (Some(stream), Some(format)) = (
        serde_json::from_value::<VideoStream>(asset["videoStream"].clone()).ok(),
        serde_json::from_value::<VideoFormat>(asset["format"].clone()).ok(),
    ) else {
        anyhow::bail!("Missing video metadata for asset {}", asset["id"].as_str().unwrap_or_default());
    };
    let ffmpeg_config = FfmpegConfig::from_config(config)?;
    let preview_size = image["preview"]["size"].as_i64().unwrap_or(1440);
    let thumbnail_size = image["thumbnail"]["size"].as_i64().unwrap_or(250);
    let preview_command = ffmpeg::Config::thumbnail(ffmpeg_config.clone(), preview_size).command(
        Target::Video,
        &stream,
        None,
        Some(&format),
    );
    let thumbnail_command =
        ffmpeg::Config::thumbnail(ffmpeg_config, thumbnail_size).command(Target::Video, &stream, None, Some(&format));
    ffmpeg::transcode(original, &preview.path, &preview_command).await?;
    ffmpeg::transcode(original, &thumbnail.path, &thumbnail_command).await?;

    let colorspace = Colorspace::parse(image["colorspace"].as_str().unwrap_or("p3"));
    let path = preview.path.clone();
    let thumbhash = tokio::task::spawn_blocking(move || {
        let options = Options {
            colorspace: Some(colorspace),
            process_invalid_images: process_invalid_images(),
            ..Options::default()
        };
        sharp::thumbhash(&sharp::decode(Input::File(&path), &options)?, &options)
    })
    .await??;
    Ok(Generated { files: vec![preview, thumbnail], thumbhash })
}

/// `generateEditedThumbnails`: edited files for images with edits, and face and text visibility.
async fn edited_thumbnails(
    state: &AppState,
    asset: &Value,
    config: &Value,
    original: &Path,
) -> anyhow::Result<Option<Generated>> {
    let files = asset["files"].as_array().map_or(0, Vec::len);
    let edit_list = asset["edits"].as_array().map_or(0, Vec::len);
    if asset["type"] != "IMAGE" || (files == 0 && edit_list == 0) {
        return Ok(None);
    }
    let generated =
        if edit_list > 0 { Some(image_thumbnails(state, asset, config, true, original).await?) } else { None };
    let crop_box = edits(asset).and_then(|e| e.crop).map(|c| (c.x, c.y, c.x + c.width, c.y + c.height));

    let exif = &asset["exifInfo"];
    let (width, height) = dimensions(exif);
    let id = asset["id"].as_str().unwrap_or_default().to_owned();
    let owner = asset["ownerId"].as_str().unwrap_or_default().to_owned();

    // `checkFaceVisibility` and `updateVisibility`.
    let faces = db::rows(
        state,
        r#"select "asset_face".* from "asset_face" where "asset_face"."assetId" = $1::uuid and "asset_face"."deletedAt" is null order by "asset_face"."boundingBoxX1" asc"#,
        vec![id.clone()],
    )
    .await?;
    let _ = owner;
    let (mut visible, mut hidden) = (Vec::new(), Vec::new());
    for face in &faces {
        let face_id = face["id"].as_str().unwrap_or_default().to_owned();
        match crop_box {
            None => {
                if face["isVisible"] != true {
                    visible.push(face_id);
                }
            }
            Some(crop) => {
                let (iw, ih) =
                    (face["imageWidth"].as_f64().unwrap_or(1.0), face["imageHeight"].as_f64().unwrap_or(1.0));
                let scaled = (
                    face["boundingBoxX1"].as_f64().unwrap_or(0.0) / iw * width,
                    face["boundingBoxY1"].as_f64().unwrap_or(0.0) / ih * height,
                    face["boundingBoxX2"].as_f64().unwrap_or(0.0) / iw * width,
                    face["boundingBoxY2"].as_f64().unwrap_or(0.0) / ih * height,
                );
                if overlap(scaled, crop) >= 0.5 { visible.push(face_id) } else { hidden.push(face_id) }
            }
        }
    }
    if !visible.is_empty() || !hidden.is_empty() {
        db::set_visibility(state, "asset_face", &visible, &hidden).await?;
    }

    // `checkOcrVisibility` and `updateOcrVisibilities`, which rewrites the search text.
    let ocrs = db::rows(
        state,
        r#"select "asset_ocr".* from "asset_ocr" where "asset_ocr"."assetId" = $1::uuid"#,
        vec![id.clone()],
    )
    .await?;
    let (mut visible, mut hidden) = (Vec::new(), Vec::new());
    let mut texts = Vec::new();
    for ocr in &ocrs {
        let ocr_id = ocr["id"].as_str().unwrap_or_default().to_owned();
        let text = ocr["text"].as_str().unwrap_or_default().trim().to_owned();
        let shown = match crop_box {
            None => ocr["isVisible"] != true,
            Some(crop) => {
                let xs = ["x1", "x2", "x3", "x4"].map(|k| ocr[k].as_f64().unwrap_or(0.0));
                let ys = ["y1", "y2", "y3", "y4"].map(|k| ocr[k].as_f64().unwrap_or(0.0));
                let bx = (
                    xs.iter().copied().fold(f64::INFINITY, f64::min) * width,
                    ys.iter().copied().fold(f64::INFINITY, f64::min) * height,
                    xs.iter().copied().fold(f64::NEG_INFINITY, f64::max) * width,
                    ys.iter().copied().fold(f64::NEG_INFINITY, f64::max) * height,
                );
                overlap(bx, crop) >= 0.5
            }
        };
        if shown {
            visible.push(ocr_id);
            texts.push(text);
        } else if crop_box.is_some() {
            hidden.push(ocr_id);
        }
    }
    db::set_ocr_visibility(state, &id, &visible, &hidden, &texts.join(" ")).await?;
    Ok(generated)
}

/// `getDimensions`: the exif size, swapped for quarter turns.
fn dimensions(exif: &Value) -> (f64, f64) {
    let (Some(width), Some(height)) = (exif["exifImageWidth"].as_f64(), exif["exifImageHeight"].as_f64()) else {
        return (0.0, 0.0);
    };
    if width == 0.0 || height == 0.0 {
        return (0.0, 0.0);
    }
    let orientation = exif["orientation"].as_str().and_then(|o| o.parse::<i64>().ok()).unwrap_or(0);
    if [5, 6, 7, 8, -90, 90].contains(&orientation) { (height, width) } else { (width, height) }
}

/// `boundingBoxOverlap`: the share of the first box inside the second.
fn overlap(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> f64 {
    let (x1, y1, x2, y2) = (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
    let area = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    area / ((a.2 - a.0) * (a.3 - a.1))
}

/// `syncFiles`: upserts what changed, deletes what went away, and queues the old files' removal.
async fn sync_files(state: &AppState, asset_id: &str, old: &[Value], new: &[NewFile]) -> anyhow::Result<()> {
    let mut remaining: Vec<&Value> = old.iter().collect();
    let mut upsert = Vec::new();
    let mut paths_to_delete = Vec::new();
    for file in new {
        let existing = old.iter().find(|o| o["type"] == file.kind && o["isEdited"].as_bool() == Some(file.is_edited));
        if let Some(existing) = existing {
            remaining.retain(|o| !std::ptr::eq(*o, existing));
        }
        let path = file.path.to_string_lossy().to_string();
        let changed = match existing {
            None => true,
            Some(existing) => {
                existing["path"].as_str() != Some(path.as_str())
                    || existing["isProgressive"].as_bool() != Some(file.is_progressive)
                    || existing["isTransparent"].as_bool() != Some(file.is_transparent)
            }
        };
        if changed {
            upsert.push(file);
            if let Some(existing) = existing
                && existing["path"].as_str() != Some(path.as_str())
            {
                tracing::debug!("Deleting old {} image for asset {asset_id} in favor of a replacement", file.kind);
                paths_to_delete.push(existing["path"].clone());
            }
        }
    }
    for file in upsert {
        db::execute(
            state,
            r#"insert into "asset_file" ("assetId", "type", "path", "isEdited", "isProgressive", "isTransparent") values ($1::uuid, $2, $3, $4::boolean, $5::boolean, $6::boolean) on conflict ("assetId", "type", "isEdited") do update set "path" = "excluded"."path", "isProgressive" = "excluded"."isProgressive", "isTransparent" = "excluded"."isTransparent""#,
            vec![
                asset_id.to_owned(),
                file.kind.to_owned(),
                file.path.to_string_lossy().to_string(),
                file.is_edited.to_string(),
                file.is_progressive.to_string(),
                file.is_transparent.to_string(),
            ],
        )
        .await?;
    }
    if !remaining.is_empty() {
        let ids: Vec<String> = remaining.iter().filter_map(|f| f["id"].as_str().map(str::to_owned)).collect();
        paths_to_delete.extend(remaining.iter().map(|f| f["path"].clone()));
        db::execute(
            state,
            r#"delete from "asset_file" where "id" = any($1::uuid[])"#,
            vec![format!("{{{}}}", ids.join(","))],
        )
        .await?;
    }
    if !paths_to_delete.is_empty() {
        state.jobs.queue(JobItem::new("FileDelete", json!({ "files": paths_to_delete }))).await?;
    }
    Ok(())
}

/// `getCrop`: a square around the face, 10% larger, kept inside the image.
fn face_crop(old: (f64, f64), new: (f64, f64), b: (f64, f64, f64, f64)) -> Crop {
    let clamp = |v: f64, max: f64| v.clamp(0.0, max);
    let (x1, y1, x2, y2) = (clamp(b.0, old.0), clamp(b.1, old.1), clamp(b.2, old.0), clamp(b.3, old.1));
    let (ws, hs) = (new.0 / old.0, new.1 / old.1);
    let half_width = ws * (x2 - x1) / 2.0;
    let half_height = hs * (y2 - y1) / 2.0;
    let mx = (ws * x1 + half_width + 0.5).floor();
    let my = (hs * y1 + half_height + 0.5).floor();
    let target = (half_width.max(half_height) * 1.1).floor();
    let half = (mx - (mx - target).max(0.0))
        .min(my - (my - target).max(0.0))
        .min((new.0 - 1.0).min(mx + target) - mx)
        .min((new.1 - 1.0).min(my + target) - my);
    Crop { x: mx - half, y: my - half, width: half * 2.0, height: half * 2.0 }
}

/// `PersonGenerateThumbnail`.
pub async fn person(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let owner = data["ownerId"].as_str().unwrap_or_default().to_owned();
    let group = data["personGroupId"].as_str().unwrap_or_default().to_owned();
    let config = db::config(&state).await?;
    let image = &config["image"];
    let rows = db::rows(
        &state,
        r#"select "person"."ownerId", "asset_face"."boundingBoxX1" as "x1", "asset_face"."boundingBoxY1" as "y1", "asset_face"."boundingBoxX2" as "x2", "asset_face"."boundingBoxY2" as "y2", "asset_face"."imageWidth" as "oldWidth", "asset_face"."imageHeight" as "oldHeight", "asset"."type", "asset"."originalPath", "asset_exif"."orientation" as "exifOrientation", (select "asset_file"."path" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'preview' and "asset_file"."isEdited" = false) as "previewPath" from "person" inner join "asset_face" on "asset_face"."id" = "person"."faceAssetId" inner join "asset" on "asset_face"."assetId" = "asset"."id" left join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "person"."ownerId" = $1::uuid and "person"."personGroupId" = $2::uuid and "asset_face"."deletedAt" is null"#,
        vec![owner.clone(), group.clone()],
    )
    .await?;
    let Some(row) = rows.into_iter().next() else {
        tracing::error!("Could not generate person thumbnail for {group}: missing data");
        return Ok(JobStatus::Failed);
    };

    let original = PathBuf::from(row["originalPath"].as_str().unwrap_or_default());
    let (buffer, file): (Option<Vec<u8>>, PathBuf) = if row["type"] == "VIDEO" {
        let Some(preview) = row["previewPath"].as_str() else {
            tracing::error!("Could not generate person thumbnail for video {group}: missing preview path");
            return Ok(JobStatus::Failed);
        };
        (None, PathBuf::from(preview))
    } else if image["extractEmbedded"].as_bool() == Some(true) && is_raw(&original.to_string_lossy()) {
        let preview_size = image["preview"]["size"].as_i64().unwrap_or(1440) as i32;
        match extract_image(&original, preview_size).await {
            Some((buffer, _)) => (Some(buffer), original.clone()),
            None => (None, original.clone()),
        }
    } else {
        (None, original.clone())
    };

    let colorspace = Colorspace::parse(image["colorspace"].as_str().unwrap_or("p3"));
    let orientation = if buffer.is_some() {
        row["exifOrientation"].as_str().and_then(|o| o.parse::<i32>().ok()).filter(|o| *o != 0)
    } else {
        None
    };
    let thumbnail_path = nested_path(&state, "thumbs", &owner, &format!("{group}.jpeg"));
    ensure_folder(&thumbnail_path)?;
    let quality = image["thumbnail"]["quality"].as_i64().unwrap_or(80) as i32;
    let bounds = (
        row["x1"].as_f64().unwrap_or(0.0),
        row["y1"].as_f64().unwrap_or(0.0),
        row["x2"].as_f64().unwrap_or(0.0),
        row["y2"].as_f64().unwrap_or(0.0),
    );
    let old = (row["oldWidth"].as_f64().unwrap_or(1.0), row["oldHeight"].as_f64().unwrap_or(1.0));
    let output = thumbnail_path.clone();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let decode = Options {
            colorspace: Some(colorspace),
            process_invalid_images: process_invalid_images(),
            orientation,
            ..Options::default()
        };
        let raw = match &buffer {
            Some(buffer) => sharp::decode(Input::Buffer(buffer), &decode)?,
            None => sharp::decode(Input::File(&file), &decode)?,
        };
        let crop = face_crop(old, (f64::from(raw.width), f64::from(raw.height)), bounds);
        let options = Options {
            colorspace: Some(colorspace),
            process_invalid_images: false,
            orientation: None,
            size: Some(FACE_THUMBNAIL_SIZE),
            crop: Some(crop),
            affine: None,
        };
        sharp::thumbnail(&raw, &options, Format::Jpeg, quality, false, &output)
    })
    .await??;

    db::execute(
        &state,
        r#"update "person" set "ownerId" = $1::uuid, "personGroupId" = $2::uuid, "thumbnailPath" = $3 where "person"."ownerId" = $4::uuid and "person"."personGroupId" = $5::uuid"#,
        vec![owner.clone(), group.clone(), thumbnail_path.to_string_lossy().to_string(), owner, group],
    )
    .await?;
    Ok(JobStatus::Success)
}

/// the thumbhash of the unedited image, `extractOriginalImage` then `generateThumbhash` without edits.
async fn original_thumbhash(asset: &Value, config: &Value, original: &Path) -> anyhow::Result<Vec<u8>> {
    let image = &config["image"];
    let exif = &asset["exifInfo"];
    let file_name = asset["originalFileName"].as_str().unwrap_or_default();
    let preview_size = image["preview"]["size"].as_i64().unwrap_or(1440) as i32;
    let extract_embedded = image["extractEmbedded"].as_bool() == Some(true) && is_raw(file_name);
    let extracted = if extract_embedded { extract_image(original, preview_size).await } else { None };
    let original_path = asset["originalPath"].as_str().unwrap_or_default();
    let generate_fullsize = (image["fullsize"]["enabled"].as_bool() == Some(true)
        || exif["projectionType"] == "EQUIRECTANGULAR")
        && !is_web_supported(original_path);
    let convert_fullsize =
        generate_fullsize && extracted.as_ref().is_none_or(|(_, format)| !is_web_supported(&format!(" .{format}")));
    let colorspace =
        if is_srgb(exif) { Colorspace::Srgb } else { Colorspace::parse(image["colorspace"].as_str().unwrap_or("p3")) };
    let orientation = extracted
        .as_ref()
        .and_then(|_| exif["orientation"].as_str().and_then(|o| o.parse::<i32>().ok()).filter(|o| *o != 0));
    let decode = Options {
        colorspace: Some(colorspace),
        process_invalid_images: process_invalid_images(),
        orientation,
        size: (!convert_fullsize).then_some(preview_size),
        crop: None,
        affine: None,
    };
    let base = Options {
        colorspace: Some(colorspace),
        process_invalid_images: false,
        orientation: None,
        size: None,
        crop: None,
        affine: None,
    };
    let original = original.to_path_buf();
    tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
        let raw = match &extracted {
            Some((buffer, _)) => sharp::decode(Input::Buffer(buffer), &decode)?,
            None => sharp::decode(Input::File(&original), &decode)?,
        };
        sharp::thumbhash(&raw, &base)
    })
    .await?
}

async fn set_thumbhash(state: &AppState, asset: &Value, id: &str, thumbhash: &[u8]) -> anyhow::Result<()> {
    let hex: String = thumbhash.iter().map(|b| format!("{b:02x}")).collect();
    if asset["thumbhash"].as_str() != Some(hex.as_str()) {
        db::execute(
            state,
            r#"update "asset" set "id" = $1::uuid, "thumbhash" = decode($2, 'hex') where "id" = $3::uuid"#,
            vec![id.to_owned(), hex, id.to_owned()],
        )
        .await?;
    }
    Ok(())
}

/// `AssetEditThumbnailGeneration`: the edited files of an image, a trimmed video, or the cleanup after
/// a video's edits were removed.
pub async fn edit(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let id = data["id"].as_str().unwrap_or_default().to_owned();
    let config = db::config(&state).await?;
    let Some(asset) = thumbnail_asset(&state, &id).await? else {
        tracing::warn!("Thumbnail generation failed for asset {id}: not found in database or missing metadata");
        return Ok(JobStatus::Failed);
    };
    let original = PathBuf::from(asset["originalPath"].as_str().unwrap_or_default());
    let edits = asset["edits"].as_array().cloned().unwrap_or_default();
    let edited_files: Vec<Value> = asset["files"]
        .as_array()
        .map(|files| files.iter().filter(|f| f["isEdited"] == true).cloned().collect())
        .unwrap_or_default();
    let is_video = asset["type"] == "VIDEO";

    if is_video && let Some(trim) = edits.iter().find(|e| e["action"] == "trim") {
        return video_trim(&state, &asset, &config, trim, &original, &edited_files).await;
    }

    if is_video && edits.is_empty() {
        // undoing a trim: the edited files go and the thumbnails come from the original again.
        sync_files(&state, &id, &edited_files, &[]).await?;
        let video = db::rows(
            &state,
            r#"select "asset_file"."id", "asset_file"."path" from "asset_file" where "asset_file"."assetId" = $1::uuid and "asset_file"."type" = 'encoded_video' and "asset_file"."isEdited" = true"#,
            vec![id.clone()],
        )
        .await?;
        if let Some(video) = video.first() {
            db::execute(
                &state,
                r#"delete from "asset_file" where "id" = any($1::uuid[])"#,
                vec![format!("{{{}}}", video["id"].as_str().unwrap_or_default())],
            )
            .await?;
            state.jobs.queue(JobItem::new("FileDelete", json!({ "files": [video["path"]] }))).await?;
        }
        state.jobs.queue(JobItem::new("AssetGenerateThumbnails", json!({ "id": id }))).await?;
        return Ok(JobStatus::Success);
    }

    let generated = edited_thumbnails(&state, &asset, &config, &original).await?;
    let new_files = generated.as_ref().map(|g| g.files.as_slice()).unwrap_or_default();
    sync_files(&state, &id, &edited_files, new_files).await?;
    let thumbhash = match &generated {
        Some(generated) => generated.thumbhash.clone(),
        None => original_thumbhash(&asset, &config, &original).await?,
    };
    set_thumbhash(&state, &asset, &id, &thumbhash).await?;

    // the edited full size gives the dimensions, else the exif ones.
    let (width, height) = match generated.as_ref().and_then(|g| g.files.iter().find(|f| f.kind == "fullsize")) {
        Some(file) => {
            let path = file.path.clone();
            let (w, h, _) = tokio::task::spawn_blocking(move || sharp::metadata(Input::File(&path))).await??;
            (w as f64, h as f64)
        }
        None => dimensions(&asset["exifInfo"]),
    };
    db::execute(
        &state,
        r#"update "asset" set "id" = $1::uuid, "width" = $2::integer, "height" = $3::integer where "id" = $1::uuid"#,
        vec![id.clone(), (width as i64).to_string(), (height as i64).to_string()],
    )
    .await?;
    Ok(JobStatus::Success)
}

/// `handleVideoTrim`: a stream copy of the kept part, its thumbnails from a frame 10% in.
async fn video_trim(
    state: &AppState,
    asset: &Value,
    config: &Value,
    trim: &Value,
    original: &Path,
    edited_files: &[Value],
) -> anyhow::Result<JobStatus> {
    let id = asset["id"].as_str().unwrap_or_default().to_owned();
    let owner = asset["ownerId"].as_str().unwrap_or_default();
    let start = trim["parameters"]["startTime"].as_f64().unwrap_or(0.0);
    let end = trim["parameters"]["endTime"].as_f64().unwrap_or(0.0);
    let duration = end - start;
    let number = |n: f64| if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n}") };

    let output = nested_path(state, "encoded-video", owner, &format!("{id}_edited.mp4"));
    ensure_folder(&output)?;
    let temp = PathBuf::from(format!("{}.tmp-{}.mp4", output.display(), uuid::Uuid::new_v4()));
    let command = imora_media::ffmpeg::Command {
        input_options: vec!["-ss".into(), number(start)],
        output_options: vec![
            "-t".into(),
            number(duration),
            "-c".into(),
            "copy".into(),
            "-avoid_negative_ts".into(),
            "make_zero".into(),
        ],
        two_pass: false,
    };
    if let Err(error) = imora_media::ffmpeg::transcode(original, &temp, &command).await {
        tracing::error!("FFmpeg trim failed for asset {id}: {error}");
        let _ = tokio::fs::remove_file(&temp).await;
        return Ok(JobStatus::Failed);
    }
    tokio::fs::rename(&temp, &output).await?;

    let frame = PathBuf::from(format!("{}.frame-{}.jpg", output.display(), uuid::Uuid::new_v4()));
    let result: anyhow::Result<JobStatus> = async {
        let probed = imora_media::probe::probe(&output).await?;
        let new_duration = if probed.format.duration > 0.0 {
            (probed.format.duration * 1000.0).round() as i64
        } else {
            (duration * 1000.0).round() as i64
        };
        let extract = imora_media::ffmpeg::Command {
            input_options: vec!["-ss".into(), number(duration * 0.1)],
            output_options: vec!["-frames:v".into(), "1".into(), "-q:v".into(), "2".into()],
            two_pass: false,
        };
        imora_media::ffmpeg::transcode(&output, &frame, &extract).await?;
        let mut from_frame = asset.clone();
        from_frame["originalPath"] = json!(frame.to_string_lossy());
        let generated = image_thumbnails(state, &from_frame, config, true, &frame).await?;
        let _ = tokio::fs::remove_file(&frame).await;

        let mut files = vec![NewFile {
            kind: "encoded_video",
            path: output.clone(),
            is_edited: true,
            is_progressive: false,
            is_transparent: false,
        }];
        files.extend(generated.files);
        sync_files(state, &id, edited_files, &files).await?;
        db::execute(
            state,
            r#"update "asset" set "id" = $1::uuid, "duration" = $2::integer where "id" = $1::uuid"#,
            vec![id.clone(), new_duration.to_string()],
        )
        .await?;
        set_thumbhash(state, asset, &id, &generated.thumbhash).await?;
        Ok(JobStatus::Success)
    }
    .await;
    if let Err(error) = &result {
        tracing::error!("Trim post-processing failed for asset {id}: {error}");
        let _ = tokio::fs::remove_file(&output).await;
        let _ = tokio::fs::remove_file(&frame).await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crops_faces_like_gallery() {
        // the same numbers the face route's crop test uses: a 100x100 face in a 1000x800 image.
        let crop = face_crop((1000.0, 800.0), (1000.0, 800.0), (200.0, 150.0, 300.0, 250.0));
        assert_eq!((crop.x, crop.y, crop.width, crop.height), (195.0, 145.0, 110.0, 110.0));
    }

    #[test]
    fn reads_srgb_like_gallery() {
        assert!(is_srgb(&json!({ "colorspace": "sRGB" })));
        assert!(!is_srgb(&json!({ "profileDescription": "Display P3" })));
        assert!(!is_srgb(&json!({ "bitsPerSample": 16 })));
        assert!(is_srgb(&json!({})));
    }

    /// how far apart two pixel buffers are.
    fn difference(actual: &[u8], expected: &[u8]) -> String {
        if actual.len() != expected.len() {
            return format!("{} bytes against {}", actual.len(), expected.len());
        }
        let (mut max, mut differ, mut squares) = (0u8, 0usize, 0f64);
        for (a, e) in actual.iter().zip(expected) {
            let d = a.abs_diff(*e);
            max = max.max(d);
            differ += usize::from(d != 0);
            squares += f64::from(d) * f64::from(d);
        }
        let psnr = 10.0 * (255.0 * 255.0 / (squares / actual.len() as f64)).log10();
        format!("max {max}, {differ} of {} bytes differ, psnr {psnr:.1} dB", actual.len())
    }

    /// every case `dev/immich-thumbnails.mjs` ran through immich v3.3's pipeline on sharp, replayed
    /// on the same libvips: the decoded pixels, files and thumbhashes must be the same bytes. runs
    /// when `IMORA_THUMBNAIL_REFERENCE` names the script's output folder.
    #[test]
    fn matches_immich_linear_light() {
        let Ok(dir) = std::env::var("IMORA_THUMBNAIL_REFERENCE") else {
            return;
        };
        let dir = PathBuf::from(dir);
        let manifest: Value = serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(
            imora_media::vips::version().as_deref(),
            manifest["vips"].as_str(),
            "IMORA_LIBVIPS should be {}",
            manifest["libvips"]
        );
        let out = std::env::temp_dir().join(format!("imora-linear-light-{}", std::process::id()));
        std::fs::create_dir_all(&out).unwrap();
        let number = |value: &Value| value.as_i64().map(|n| n as i32);
        let pixels = |path: &Path| {
            let image = imora_media::vips::Image::open(path, true).unwrap();
            (image.width(), image.height(), image.to_memory().unwrap())
        };
        let (mut same, mut failures) = (0, Vec::new());
        for (index, case) in manifest["cases"].as_array().unwrap().iter().enumerate() {
            let name = case["name"].as_str().unwrap();
            let decode = Options {
                colorspace: Some(Colorspace::parse(case["decode"]["colorspace"].as_str().unwrap())),
                orientation: number(&case["decode"]["orientation"]),
                size: number(&case["decode"]["size"]),
                ..Options::default()
            };
            let input = PathBuf::from(case["input"].as_str().unwrap());
            let raw = if case["buffer"] == true {
                sharp::decode(Input::Buffer(&std::fs::read(&input).unwrap()), &decode)
            } else {
                sharp::decode(Input::File(&input), &decode)
            }
            .unwrap();
            let expected = std::fs::read(dir.join(index.to_string()).join("decoded.raw")).unwrap();
            let info = &case["decoded"];
            let shape = (number(&info["width"]), number(&info["height"]), number(&info["channels"]));
            if shape != (Some(raw.width), Some(raw.height), Some(raw.channels))
                || info["premultiplied"].as_bool() != Some(raw.premultiplied)
                || raw.data != expected
            {
                failures.push(format!("{name}, decoded: {}", difference(&raw.data, &expected)));
                continue;
            }
            same += 1;
            for (i, output) in case["outputs"].as_array().unwrap().iter().enumerate() {
                let mut options =
                    Options { colorspace: decode.colorspace, size: number(&output["size"]), ..Options::default() };
                if let Some(applied) = edits(&json!({ "edits": output["edits"] })) {
                    (options.crop, options.affine) = (applied.crop, applied.affine);
                }
                if case["face"].is_object() {
                    let at = |key: &str, i: usize| case["face"][key][i].as_f64().unwrap();
                    let crop = face_crop(
                        (at("old", 0), at("old", 1)),
                        (f64::from(raw.width), f64::from(raw.height)),
                        (at("box", 0), at("box", 1), at("box", 2), at("box", 3)),
                    );
                    let given = options.crop.unwrap();
                    assert_eq!(
                        (crop.x, crop.y, crop.width, crop.height),
                        (given.x, given.y, given.width, given.height)
                    );
                }
                let what = format!("{name}, output {i}");
                if output["kind"] == "thumbhash" {
                    let hash: String =
                        sharp::thumbhash(&raw, &options).unwrap().iter().map(|b| format!("{b:02x}")).collect();
                    if output["hex"] == hash.as_str() {
                        same += 1;
                    } else {
                        failures.push(format!("{what}, thumbhash {hash} against {}", output["hex"]));
                    }
                    continue;
                }
                let format = Format::parse(output["format"].as_str().unwrap());
                let path = out.join(format!("{index}-{i}.{}", format.extension()));
                let (quality, progressive) = (number(&output["quality"]).unwrap(), output["progressive"] == true);
                sharp::thumbnail(&raw, &options, format, quality, progressive, &path).unwrap();
                let reference = dir.join(output["file"].as_str().unwrap());
                if std::fs::read(&path).unwrap() == std::fs::read(&reference).unwrap() {
                    same += 1;
                    continue;
                }
                let ((w, h, actual), (ew, eh, expected)) = (pixels(&path), pixels(&reference));
                failures.push(format!("{what}, {w}x{h} against {ew}x{eh}: {}", difference(&actual, &expected)));
            }
        }
        let _ = std::fs::remove_dir_all(&out);
        println!("{same} decodes, files and thumbhashes identical");
        assert!(failures.is_empty(), "{} differ:\n{}", failures.len(), failures.join("\n"));
    }
}
