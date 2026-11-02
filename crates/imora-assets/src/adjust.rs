use serde_json::{Value, json};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    jobs::JobItem,
    state::AppState,
};
use imora_js as js;
use imora_media::adjust::Adjust;

use crate::{edits::for_edit, queue};

/// `AssetImageAdjustDto`, each amount defaulting to unchanged.
pub struct AdjustUpdate(Adjust);

impl Dto for AdjustUpdate {
    fn validate(v: &mut Validator) -> Self {
        let mut amount = |key: &str| v.optional_number_range(key, -100.0, 100.0).unwrap_or(0.0);
        let (exposure, contrast, saturation) = (amount("exposure"), amount("contrast"), amount("saturation"));
        let invert = v.optional_bool("invert").unwrap_or(false);
        Self(Adjust { exposure, contrast, saturation, invert })
    }
}

fn response(adjust: &Adjust) -> Value {
    json!({
        "exposure": js::number_value(adjust.exposure),
        "contrast": js::number_value(adjust.contrast),
        "saturation": js::number_value(adjust.saturation),
        "invert": adjust.invert,
    })
}

/// `GalleryAssetService.getAdjust`, neutral when the image has none.
pub async fn get(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    access::require(db, auth, Permission::AssetRead, &[id]).await?;
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select "exposure", "contrast", "saturation", "invert" from "asset_image_adjust" where "assetId" = {asset}::uuid) as t"#
    ));
    let adjust = sql.json_rows(db).await?.into_iter().next().map_or_else(Adjust::default, |row| Adjust {
        exposure: row["exposure"].as_f64().unwrap_or(0.0),
        contrast: row["contrast"].as_f64().unwrap_or(0.0),
        saturation: row["saturation"].as_f64().unwrap_or(0.0),
        invert: row["invert"].as_bool() == Some(true),
    });
    Ok(response(&adjust))
}

/// `GalleryAssetService.setAdjust`: neutral values remove the adjustment.
pub async fn set(state: &AppState, auth: &AuthContext, id: Uuid, dto: AdjustUpdate) -> ApiResult<Value> {
    let adjust = dto.0;
    let db = &mut state.db();
    access::require(db, auth, Permission::AssetEditCreate, &[id]).await?;
    if adjust.is_neutral() {
        remove(state, auth, id).await?;
        return Ok(response(&Adjust::default()));
    }

    // the images gallery lets you crop, rotate and mirror.
    let Some(asset) = for_edit(db, id).await? else {
        return Err(ApiError::bad_request("Asset not found"));
    };
    if asset["type"] != "IMAGE" {
        return Err(ApiError::bad_request("Only images can be adjusted"));
    }
    if !asset["livePhotoVideoId"].is_null() {
        return Err(ApiError::bad_request("Adjusting live photos is not supported"));
    }
    let name = asset["originalFileName"].as_str().unwrap_or_default().to_lowercase();
    if asset["projectionType"] == "EQUIRECTANGULAR" || name.ends_with(".insp") {
        return Err(ApiError::bad_request("Adjusting panorama images is not supported"));
    }
    let original = asset["originalPath"].as_str().unwrap_or_default().to_lowercase();
    if original.ends_with(".gif") || original.ends_with(".svg") {
        return Err(ApiError::bad_request("Adjusting GIF or SVG images is not supported"));
    }

    // `ImageAdjustRepository.upsert`: the adjusted thumbnails are the edited ones.
    let mut tx = db.transaction().await?;
    let mut sql = Sql::default();
    let (asset, exposure, contrast, saturation, invert) = (
        sql.param(id),
        sql.param(adjust.exposure),
        sql.param(adjust.contrast),
        sql.param(adjust.saturation),
        sql.param(adjust.invert),
    );
    sql.push(&format!(
        r#"insert into "asset_image_adjust" ("assetId", "exposure", "contrast", "saturation", "invert") values ({asset}::uuid, {exposure}::double precision, {contrast}::double precision, {saturation}::double precision, {invert}::boolean) on conflict ("assetId") do update set "exposure" = {exposure}::double precision, "contrast" = {contrast}::double precision, "saturation" = {saturation}::double precision, "invert" = {invert}::boolean"#
    ));
    sql.execute(&mut tx).await?;
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(r#"update "asset" set "isEdited" = true where "id" = {asset}::uuid and "isEdited" = false"#));
    sql.execute(&mut tx).await?;
    tx.commit().await?;

    queue(state, vec![JobItem::new("AssetEditThumbnailGeneration", json!({ "id": id }))]).await?;
    Ok(response(&adjust))
}

/// `GalleryAssetService.removeAdjust`: the image stays edited while a crop, rotate, mirror or trim
/// still applies to it.
pub async fn remove(state: &AppState, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    let db = &mut state.db();
    access::require(db, auth, Permission::AssetEditDelete, &[id]).await?;
    let mut tx = db.transaction().await?;
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(r#"delete from "asset_image_adjust" where "assetId" = {asset}::uuid returning "assetId"::text"#));
    if sql.text(&mut tx).await?.is_some() {
        let mut sql = Sql::default();
        let asset = sql.param(id);
        sql.push(&format!(
            r#"update "asset" set "isEdited" = false where "id" = {asset}::uuid and "isEdited" = true and not (exists (select "asset_edit"."assetId" from "asset_edit" where "asset_edit"."assetId" = "asset"."id") or exists (select "asset_video_trim"."assetId" from "asset_video_trim" where "asset_video_trim"."assetId" = "asset"."id"))"#
        ));
        sql.execute(&mut tx).await?;
    }
    tx.commit().await?;
    // the edit job drops or renders the edited files again.
    queue(state, vec![JobItem::new("AssetEditThumbnailGeneration", json!({ "id": id }))]).await
}
