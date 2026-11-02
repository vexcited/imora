use serde_json::{Value, json};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{
        Dto, Validator,
        validate::{invalid_type_issue, too_small_issue},
    },
    jobs::JobItem,
    state::AppState,
};
use imora_js as js;

use crate::queue;

/// `AssetVideoTrimDto`.
pub struct TrimUpdate {
    start_time: f64,
    end_time: f64,
}

impl Dto for TrimUpdate {
    fn validate(v: &mut Validator) -> Self {
        let mut seconds = |key: &str| {
            let value = v.raw_field(key);
            let path = v.path(key);
            let Some(number) = value.as_ref().and_then(Value::as_f64) else {
                v.push_issue(invalid_type_issue("number", path, value.as_ref()));
                return 0.0;
            };
            if number < 0.0 {
                v.push_issue(too_small_issue("number", 0, path));
            }
            number
        };
        let (start_time, end_time) = (seconds("startTime"), seconds("endTime"));
        if !v.has_aborting_issue() {
            v.refine("endTime", end_time > start_time, "endTime must be greater than startTime");
        }
        Self { start_time, end_time }
    }
}

fn response(start: f64, end: f64, original: f64) -> Value {
    json!({ "startTime": js::number_value(start), "endTime": js::number_value(end), "originalDuration": js::number_value(original) })
}

/// `VideoTrimRepository.getForTrim`.
async fn for_trim(db: &mut imora_core::db::Db, id: Uuid) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select "asset"."type", "asset"."livePhotoVideoId", "asset"."originalPath", "asset"."duration", "asset_video_trim"."startTime", "asset_video_trim"."endTime" from "asset" left join "asset_video_trim" on "asset_video_trim"."assetId" = "asset"."id" where "asset"."id" = {asset}::uuid) as t"#
    ));
    Ok(sql.json_rows(db).await?.into_iter().next())
}

async fn set_edited(db: &mut imora_core::db::Db, id: Uuid, edited: bool) -> ApiResult<()> {
    let mut sql = Sql::default();
    let (edited, asset) = (sql.param(edited), sql.param(id));
    sql.push(&format!(r#"update "asset" set "isEdited" = {edited}::boolean where "id" = {asset}::uuid"#));
    sql.execute(db).await?;
    Ok(())
}

/// `GalleryAssetService.getTrim`.
pub async fn get(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    access::require(db, auth, Permission::AssetRead, &[id]).await?;
    let asset = for_trim(db, id).await?;
    let trim = asset.as_ref().and_then(|a| Some((a["startTime"].as_f64()?, a["endTime"].as_f64()?)));
    let (Some(asset), Some((start, end))) = (asset.as_ref(), trim) else {
        return Err(ApiError::not_found_message("Asset is not trimmed"));
    };
    Ok(response(start, end, asset["duration"].as_f64().unwrap_or(0.0) / 1000.0))
}

/// `GalleryAssetService.setTrim`.
pub async fn set(state: &AppState, auth: &AuthContext, id: Uuid, dto: TrimUpdate) -> ApiResult<Value> {
    let db = &mut state.db();
    access::require(db, auth, Permission::AssetEditCreate, &[id]).await?;
    let Some(asset) = for_trim(db, id).await? else {
        return Err(ApiError::bad_request("Asset not found"));
    };
    if asset["type"] != "VIDEO" {
        return Err(ApiError::bad_request("Trim is only supported for video assets"));
    }
    if !asset["livePhotoVideoId"].is_null() {
        return Err(ApiError::bad_request("Trimming live photos is not supported"));
    }
    let original = asset["originalPath"].as_str().unwrap_or_default().to_string();
    let media = state.config.media_location.to_string_lossy().to_string();
    if original.starts_with('/') && !original.starts_with(&media) {
        return Err(ApiError::bad_request("Video trimming is not available for external library videos"));
    }
    let duration = asset["duration"].as_f64().unwrap_or(0.0) / 1000.0;
    if duration <= 0.0 {
        return Err(ApiError::bad_request("Video duration is not available"));
    }
    if duration < 2.0 {
        return Err(ApiError::bad_request("Video is too short to trim (minimum 2 seconds)"));
    }
    let (start, end) = (dto.start_time, dto.end_time);
    if end > duration {
        return Err(ApiError::bad_request("End time exceeds video duration"));
    }
    if start == 0.0 && end >= duration {
        if asset["startTime"].is_null() {
            return Err(ApiError::bad_request("Trim must actually remove content"));
        }
        // the full range sent back by the editor is an undo.
        remove(state, auth, id).await?;
        return Ok(response(0.0, duration, duration));
    }
    match imora_media::probe::probe(std::path::Path::new(&original)).await {
        Ok(probed) if probed.video_streams.is_empty() => {
            return Err(ApiError::bad_request("Cannot trim audio-only files"));
        }
        Ok(_) => {}
        Err(_) => {
            tracing::error!("Failed to probe video for trim (asset {id})");
            return Err(ApiError::bad_request("Unable to read video for trimming"));
        }
    }

    let mut sql = Sql::default();
    let (asset_id, start_param, end_param) = (sql.param(id), sql.param(start), sql.param(end));
    sql.push(&format!(
        r#"insert into "asset_video_trim" ("assetId", "startTime", "endTime") values ({asset_id}::uuid, {start_param}::double precision, {end_param}::double precision) on conflict ("assetId") do update set "startTime" = "excluded"."startTime", "endTime" = "excluded"."endTime""#
    ));
    sql.execute(db).await?;
    // the trimmed thumbnails are the edited ones, which clients ask for while isEdited is set.
    set_edited(db, id, true).await?;
    queue(state, vec![JobItem::new("AssetEditThumbnailGeneration", json!({ "id": id }))]).await?;
    Ok(response(start, end, duration))
}

/// `GalleryAssetService.removeTrim`: the edit job then drops the trimmed files.
pub async fn remove(state: &AppState, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    let db = &mut state.db();
    access::require(db, auth, Permission::AssetEditDelete, &[id]).await?;
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(r#"delete from "asset_video_trim" where "assetId" = {asset}::uuid returning "assetId"::text"#));
    if sql.text(db).await?.is_some() {
        set_edited(db, id, false).await?;
    }
    queue(state, vec![JobItem::new("AssetEditThumbnailGeneration", json!({ "id": id }))]).await
}
