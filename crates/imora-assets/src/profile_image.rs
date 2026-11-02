//! user profile pictures, stored as `<media location>/profile/<user id>/<uuid>.<format>`.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use jiff::Timestamp;
use serde_json::{Value, json};
use uuid::Uuid;

use imora_core::{
    db::{User, raw::Sql},
    error::{ApiError, ApiResult},
    jobs::JobItem,
    state::AppState,
    system_config,
};
use imora_js as js;
use imora_media::sharp::{self, Colorspace, Format, Input};

const MAX_DOWNLOAD: usize = 20 * 1024 * 1024;

/// stored paths are absolute on disk, keys of other storage backends are relative.
pub fn resolve(media_location: &Path, stored: &str) -> PathBuf {
    let path = Path::new(stored);
    if path.is_absolute() { path.to_path_buf() } else { media_location.join(path) }
}

pub enum Source {
    File(PathBuf),
    Buffer(Vec<u8>),
}

/// `generateProfileImage`: the configured thumbnail of `source`, written in the user's profile folder.
pub async fn generate(state: &AppState, user: Uuid, source: Source) -> anyhow::Result<PathBuf> {
    let config = system_config::load_value_cached(&mut state.db()).await.map_err(|e| anyhow::anyhow!(e.message))?;
    let image = &config["image"];
    let format = Format::parse(image["thumbnail"]["format"].as_str().unwrap_or("webp"));
    let quality = image["thumbnail"]["quality"].as_i64().unwrap_or(80) as i32;
    let progressive = image["thumbnail"]["progressive"].as_bool().unwrap_or(false);
    let size = image["thumbnail"]["size"].as_i64().unwrap_or(250) as i32;
    let colorspace = Colorspace::parse(image["colorspace"].as_str().unwrap_or("p3"));

    let folder = state.config.media_location.join("profile").join(user.to_string());
    std::fs::create_dir_all(&folder)?;
    let output = folder.join(format!("{}.{}", Uuid::new_v4(), format.extension()));

    let decode = sharp::Options { colorspace: Some(colorspace), process_invalid_images: false, ..Default::default() };
    let options = sharp::Options { size: Some(size), ..decode.clone() };
    let path = output.clone();
    tokio::task::spawn_blocking(move || {
        let input = match &source {
            Source::File(path) => Input::File(path),
            Source::Buffer(bytes) => Input::Buffer(bytes),
        };
        let decoded = sharp::decode(input, &decode)?;
        sharp::thumbnail(&decoded, &options, format, quality, progressive, sharp::THUMBNAIL_DECODING_TIER, &path)
    })
    .await??;
    Ok(output)
}

async fn queue_delete(state: &AppState, files: Vec<String>) -> ApiResult<()> {
    state.jobs.queue(JobItem::new("FileDelete", json!({ "files": files }))).await.map_err(ApiError::internal)
}

/// stores `path` as the profile image, answering with the path and change date.
async fn store(state: &AppState, user: Uuid, path: &Path) -> ApiResult<(String, String)> {
    let path = path.to_string_lossy().into_owned();
    let changed_at = js::iso(Timestamp::now());
    let mut sql = Sql::default();
    let (path_param, changed, id) = (sql.param(&path), sql.param(&changed_at), sql.param(user));
    sql.push(&format!(
        r#"update "user" set "profileImagePath" = {path_param}, "profileChangedAt" = {changed}::timestamptz, "updatedAt" = now() where "id" = {id}::uuid and "user"."deletedAt" is null returning "id""#
    ));
    sql.uuids_column(&mut state.db()).await?;
    Ok((path, changed_at))
}

async fn current_path(state: &AppState, user: Uuid) -> ApiResult<String> {
    let mut sql = Sql::default();
    let id = sql.param(user);
    sql.push(&format!(r#"select "profileImagePath" from "user" where "id" = {id}::uuid and "deletedAt" is null"#));
    sql.text(&mut state.db()).await?.ok_or_else(|| ApiError::bad_request("User not found"))
}

/// `createProfileImage` for an uploaded file.
pub async fn create(state: &AppState, user: Uuid, upload: &Path) -> ApiResult<Value> {
    let old_path = current_path(state, user).await?;
    let uploaded = upload.to_string_lossy().into_owned();

    let generated = match generate(state, user, Source::File(upload.to_path_buf())).await {
        Ok(path) => path,
        Err(error) => {
            tracing::debug!("unable to process the profile image: {error}");
            queue_delete(state, vec![uploaded]).await?;
            return Err(ApiError::bad_request("Unable to process profile image"));
        }
    };

    let (path, changed_at) = store(state, user, &generated).await?;
    let mut files = vec![uploaded];
    if !old_path.is_empty() {
        files.push(old_path);
    }
    queue_delete(state, files).await?;
    Ok(json!({ "userId": user, "profileImagePath": path, "profileChangedAt": changed_at }))
}

/// `deleteProfileImage`.
pub async fn delete(state: &AppState, user: Uuid) -> ApiResult<()> {
    let path = current_path(state, user).await?;
    if path.is_empty() {
        return Err(ApiError::bad_request("Can't delete a missing profile Image"));
    }
    let changed_at = js::iso(Timestamp::now());
    let mut sql = Sql::default();
    let (changed, id) = (sql.param(&changed_at), sql.param(user));
    sql.push(&format!(
        r#"update "user" set "profileImagePath" = '', "profileChangedAt" = {changed}::timestamptz, "updatedAt" = now() where "id" = {id}::uuid and "user"."deletedAt" is null returning "id""#
    ));
    sql.uuids_column(&mut state.db()).await?;
    queue_delete(state, vec![path]).await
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

/// `syncProfilePicture`: downloads the picture at `url` and makes it the profile image of `user`.
pub async fn sync_from_url(state: &AppState, user: &mut User, url: &str) -> anyhow::Result<()> {
    let bytes = download(url).await?;
    let path = generate(state, user.id, Source::Buffer(bytes)).await?;
    let (path, _) = store(state, user.id, &path).await.map_err(|e| anyhow::anyhow!(e.message))?;
    user.profile_image_path = path;
    tracing::info!("synced the oauth profile picture of user {}", user.id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_keys() {
        let media = Path::new("/data");
        assert_eq!(resolve(media, "/opt/upload/profile/a.webp"), PathBuf::from("/opt/upload/profile/a.webp"));
        assert_eq!(resolve(media, "profile/a.webp"), PathBuf::from("/data/profile/a.webp"));
    }
}
