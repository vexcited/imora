//! a face cropped out of its photo, `getFaceThumbnail`, made on request like gallery does.

use axum::{
    body::Body,
    http::header,
    response::{IntoResponse, Response},
};
use uuid::Uuid;

use super::{list, uuid_of};
use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::{assets::find_thumbnail, raw::Sql},
    error::{ApiError, ApiResult},
    http::files::PRIVATE_WITH_CACHE,
};

const SIZE: u32 = 250;

struct Crop {
    x: i64,
    y: i64,
    width: i64,
    height: i64,
}

/// `getCenteredFaceThumbnailCrop`.
fn centered(width: u32, height: u32) -> Crop {
    let (width, height) = (width.max(1) as i64, height.max(1) as i64);
    let size = width.min(height);
    Crop { x: (width - size) / 2, y: (height - size) / 2, width: size, height: size }
}

/// `getFaceThumbnailCrop`: a square around the face, grown by a tenth and kept inside the image.
fn crop(old: (f64, f64), new: (u32, u32), (x1, y1, x2, y2): (f64, f64, f64, f64)) -> Crop {
    let (new_w, new_h) = (new.0 as f64, new.1 as f64);
    if old.0 <= 0.0 || old.1 <= 0.0 || new_w <= 0.0 || new_h <= 0.0 || x2 <= x1 || y2 <= y1 {
        return centered(new.0, new.1);
    }
    let (cx1, cy1) = (x1.clamp(0.0, old.0), y1.clamp(0.0, old.1));
    let (cx2, cy2) = (x2.clamp(0.0, old.0), y2.clamp(0.0, old.1));
    let (scale_x, scale_y) = (new_w / old.0, new_h / old.1);
    let half_width = scale_x * (cx2 - cx1) / 2.0;
    let half_height = scale_y * (cy2 - cy1) / 2.0;
    // `Math.round` rounds halves up.
    let middle_x = (scale_x * cx1 + half_width + 0.5).floor();
    let middle_y = (scale_y * cy1 + half_height + 0.5).floor();
    let target = (half_width.max(half_height) * 1.1).floor();
    let half = [
        middle_x - (middle_x - target).max(0.0),
        middle_y - (middle_y - target).max(0.0),
        (new_w - 1.0).min(middle_x + target) - middle_x,
        (new_h - 1.0).min(middle_y + target) - middle_y,
    ]
    .into_iter()
    .fold(f64::INFINITY, f64::min);
    let crop = Crop {
        x: (middle_x - half) as i64,
        y: (middle_y - half) as i64,
        width: (half * 2.0) as i64,
        height: (half * 2.0) as i64,
    };
    if crop.x >= 0 && crop.y >= 0 && crop.width > 0 && crop.height > 0 { crop } else { centered(new.0, new.1) }
}

/// `generateFaceThumbnailResponse`: the source decoded like sharp, then the face cropped out and
/// written as a jpeg, gallery's pipeline with immich v3.3's linear light resampling.
pub fn render(
    source: &std::path::Path,
    face: (f64, f64, f64, f64, f64, f64),
    quality: i32,
    colorspace: &str,
) -> anyhow::Result<Vec<u8>> {
    use imora_media::sharp::{self, Colorspace, Format, Input, Options};
    let colorspace = Colorspace::parse(colorspace);
    let decode = Options {
        colorspace: Some(colorspace),
        process_invalid_images: imora_core::config::process_invalid_images(),
        ..Options::default()
    };
    let raw = sharp::decode(Input::File(source), &decode)?;
    let area = crop((face.0, face.1), (raw.width as u32, raw.height as u32), (face.2, face.3, face.4, face.5));
    let options = Options {
        colorspace: Some(colorspace),
        size: Some(SIZE as i32),
        crop: Some(sharp::Crop {
            x: area.x as f64,
            y: area.y as f64,
            width: area.width as f64,
            height: area.height as f64,
        }),
        ..Options::default()
    };
    let dir = tempfile_dir()?;
    let output = dir.join("thumbnail.jpeg");
    let result =
        sharp::thumbnail(&raw, &options, Format::Jpeg, quality, false, sharp::THUMBNAIL_DECODING_TIER, &output)
            .and_then(|()| Ok(std::fs::read(&output)?));
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// `mkdtemp(join(tmpdir(), 'gallery-face-thumbnail-'))`.
fn tempfile_dir() -> anyhow::Result<std::path::PathBuf> {
    let dir = std::env::temp_dir().join(format!("gallery-face-thumbnail-{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub async fn face(db: &mut imora_core::db::Db, auth: &AuthContext, person: Uuid, face: Uuid) -> ApiResult<Response> {
    access::require(db, auth, Permission::PersonRead, &[person]).await?;
    let mut sql = Sql::default();
    let from = list::representative_faces_sql(&mut sql, person, auth.user.id, true, Some(face));
    sql.push(&format!(
        r#"select json_build_object('assetId', "asset_face"."assetId", 'imageWidth', "asset_face"."imageWidth",
          'imageHeight', "asset_face"."imageHeight", 'x1', "asset_face"."boundingBoxX1", 'y1', "asset_face"."boundingBoxY1",
          'x2', "asset_face"."boundingBoxX2", 'y2', "asset_face"."boundingBoxY2")::text {from}"#
    ));
    let row = sql.json_row(db).await?.ok_or_else(ApiError::not_found)?;
    let asset = uuid_of(&row["assetId"]).unwrap_or_default();
    access::require(db, auth, Permission::AssetRead, &[asset]).await?;

    // `getFaceThumbnailSource`: the preview, else the thumbnail.
    let mut source = find_thumbnail(db, asset, "preview", false).await?.path;
    if source.is_none() {
        source = find_thumbnail(db, asset, "thumbnail", false).await?.path;
    }
    let source = source.ok_or_else(ApiError::not_found)?;

    let config = imora_core::system_config::load_value(db).await?;
    let quality = config["image"]["thumbnail"]["quality"].as_i64().unwrap_or(80) as i32;
    let colorspace = config["image"]["colorspace"].as_str().unwrap_or("p3").to_string();
    let number = |key: &str| row[key].as_f64().unwrap_or(0.0);
    let bounds = (number("imageWidth"), number("imageHeight"), number("x1"), number("y1"), number("x2"), number("y2"));
    let jpeg = tokio::task::spawn_blocking(move || render(std::path::Path::new(&source), bounds, quality, &colorspace))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;

    // a stream in gallery, so no content length.
    let body = Body::from_stream(futures_util::stream::once(async move { Ok::<_, std::io::Error>(jpeg) }));
    Ok(([(header::CACHE_CONTROL, PRIVATE_WITH_CACHE), (header::CONTENT_TYPE, "image/jpeg")], body).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crops_a_square_around_the_face() {
        let area = crop((1000.0, 800.0), (500, 400), (400.0, 300.0, 600.0, 500.0));
        assert_eq!((area.x, area.y, area.width, area.height), (195, 145, 110, 110));
    }

    #[test]
    fn falls_back_to_the_centre_without_a_box() {
        let area = crop((0.0, 0.0), (500, 400), (0.0, 0.0, 0.0, 0.0));
        assert_eq!((area.x, area.y, area.width, area.height), (50, 0, 400, 400));
    }
}
