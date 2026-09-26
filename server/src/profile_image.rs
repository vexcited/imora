//! user profile pictures, stored as `<media location>/profile/<user id>/<uuid>.<ext>`.

use std::{
    io::Cursor,
    path::{Path, PathBuf},
    time::Duration,
};

use image::{DynamicImage, codecs::jpeg::JpegEncoder, imageops::FilterType};
use jiff::Timestamp;
use uuid::Uuid;

use crate::{
    db::User,
    state::AppState,
    system_config::{ImageFormat, ThumbnailConfig},
};

const MAX_DOWNLOAD: usize = 20 * 1024 * 1024;

/// stored paths are absolute on disk, keys of other storage backends are relative.
pub fn resolve(media_location: &Path, stored: &str) -> PathBuf {
    let path = Path::new(stored);
    if path.is_absolute() { path.to_path_buf() } else { media_location.join(path) }
}

/// gallery's profile thumbnail: the shortest side is scaled down to the configured
/// size, never up, then encoded in the configured thumbnail format.
fn thumbnail(bytes: &[u8], config: &ThumbnailConfig) -> anyhow::Result<Vec<u8>> {
    let image = image::load_from_memory(bytes)?;
    let shortest = image.width().min(image.height());

    let image = if shortest > config.size {
        let scale = f64::from(config.size) / f64::from(shortest);
        let width = (f64::from(image.width()) * scale).round() as u32;
        let height = (f64::from(image.height()) * scale).round() as u32;
        image.resize_exact(width, height, FilterType::Lanczos3)
    } else {
        image
    };

    match config.format {
        ImageFormat::Jpeg => {
            let mut output = Cursor::new(Vec::new());
            DynamicImage::ImageRgb8(image.to_rgb8())
                .write_with_encoder(JpegEncoder::new_with_quality(&mut output, config.quality))?;
            Ok(output.into_inner())
        }
        ImageFormat::Webp => {
            let rgba = image.to_rgba8();
            let encoded =
                webp::Encoder::from_rgba(&rgba, rgba.width(), rgba.height()).encode(f32::from(config.quality));
            Ok(encoded.to_vec())
        }
    }
}

async fn download(url: &str) -> anyhow::Result<Vec<u8>> {
    let mut response =
        reqwest::Client::new().get(url).timeout(Duration::from_secs(15)).send().await?.error_for_status()?;

    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        bytes.extend_from_slice(&chunk);
        anyhow::ensure!(bytes.len() <= MAX_DOWNLOAD, "profile picture is larger than {MAX_DOWNLOAD} bytes");
    }

    Ok(bytes)
}

/// downloads the picture at `url` and makes it the profile image of `user`.
pub async fn sync_from_url(
    state: &AppState,
    db: &mut toasty::Db,
    user: &mut User,
    url: &str,
    config: &ThumbnailConfig,
) -> anyhow::Result<()> {
    let bytes = download(url).await?;
    let config = config.clone();
    let format = config.format;
    let encoded = tokio::task::spawn_blocking(move || thumbnail(&bytes, &config)).await??;

    let folder = state.config.media_location.join("profile").join(user.id.to_string());
    tokio::fs::create_dir_all(&folder).await?;
    let path = folder.join(format!("{}.{}", Uuid::new_v4(), format.extension()));
    tokio::fs::write(&path, encoded).await?;

    let profile_image_path = path.to_string_lossy().into_owned();
    toasty::update!(user { profile_image_path, profile_changed_at: Timestamp::now() }).exec(db).await?;

    tracing::info!("synced the oauth profile picture of user {}", user.id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbImage;

    #[test]
    fn resolves_relative_keys() {
        let media = Path::new("/data");
        assert_eq!(resolve(media, "/opt/upload/profile/a.webp"), PathBuf::from("/opt/upload/profile/a.webp"));
        assert_eq!(resolve(media, "profile/a.webp"), PathBuf::from("/data/profile/a.webp"));
    }

    #[test]
    fn scales_the_shortest_side() {
        let mut png = Cursor::new(Vec::new());
        RgbImage::new(1000, 500).write_to(&mut png, image::ImageFormat::Png).unwrap();

        let config = ThumbnailConfig { format: ImageFormat::Webp, size: 250, quality: 80 };
        let webp = thumbnail(png.get_ref(), &config).unwrap();
        let output = image::load_from_memory(&webp).unwrap();
        assert_eq!((output.width(), output.height()), (500, 250));
    }
}
