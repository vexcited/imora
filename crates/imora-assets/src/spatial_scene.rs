//! the fork's spatial scene reads: whether the viewer offers it on a photo, decided when the photo is
//! opened, and the photo's depth map.

use serde_json::Value;
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    system_config::load_value_cached,
};

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or(f64::NAN)
}

/// `isSpatialSceneOffered`: sharp depth edges around a subject of a sensible size, or a person or
/// pet face big enough, unless every photo with a map is offered.
fn is_offered(scene: &Value, config: &Value, faces: &Value) -> bool {
    if config["offer"] == "all" {
        return true;
    }
    let ratio = number(&scene["foregroundRatio"]);
    let sharp = number(&scene["boundarySharpness"]) >= number(&config["minBoundarySharpness"])
        || number(&scene["edgeDensity"]) >= number(&config["minEdgeDensity"]);
    let in_band = ratio >= number(&config["minForegroundRatio"]) && ratio <= number(&config["maxForegroundRatio"]);
    if sharp && in_band {
        return true;
    }
    let min_face_height = number(&config["minFaceHeight"]);
    min_face_height > 0.0
        && faces.as_array().into_iter().flatten().any(|face| {
            let height = number(&face["imageHeight"]);
            face["deletedAt"].is_null()
                && face["isVisible"] == true
                && height > 0.0
                && (number(&face["boundingBoxY2"]) - number(&face["boundingBoxY1"])) / height >= min_face_height
        })
}

/// `resolveSpatialScene`: the asset's `spatialScene`, from its stored metrics and its faces.
pub async fn offered(db: &mut imora_core::db::Db, id: Uuid, faces: &Value) -> ApiResult<bool> {
    let config = load_value_cached(db).await?;
    let ml = &config["machineLearning"];
    if ml["enabled"] != true || ml["spatialScene"]["enabled"] != true {
        return Ok(false);
    }
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(
        r#"select json_build_object('boundarySharpness', "boundarySharpness", 'edgeDensity', "edgeDensity", 'foregroundRatio', "foregroundRatio")::text
        from "asset_spatial_scene" where "assetId" = {asset}::uuid"#
    ));
    Ok(sql.json_row(db).await?.is_some_and(|scene| is_offered(&scene, &ml["spatialScene"], faces)))
}

/// `getDepthMap`: the path of the photo's depth map, for anyone who can view the photo.
pub async fn depth_map(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<String> {
    access::require(db, auth, Permission::AssetView, &[id]).await?;
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(r#"select "path" from "asset_spatial_scene" where "assetId" = {asset}::uuid"#));
    sql.text(db).await?.ok_or_else(|| ApiError::not_found_message("Asset has no depth map"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::is_offered;

    fn config() -> serde_json::Value {
        json!({ "offer": "suitable", "minBoundarySharpness": 0.03, "minEdgeDensity": 0.02, "minForegroundRatio": 0.01, "maxForegroundRatio": 0.75, "minFaceHeight": 0.03 })
    }

    fn face(y1: i64, y2: i64) -> serde_json::Value {
        json!({ "imageHeight": 1000, "boundingBoxY1": y1, "boundingBoxY2": y2, "deletedAt": null, "isVisible": true })
    }

    #[test]
    fn offers_sharp_subjects_in_the_band() {
        let scene = json!({ "boundarySharpness": 0.09, "edgeDensity": 0.01, "foregroundRatio": 0.3 });
        assert!(is_offered(&scene, &config(), &json!([])));
        let filling = json!({ "boundarySharpness": 0.09, "edgeDensity": 0.01, "foregroundRatio": 0.8 });
        assert!(!is_offered(&filling, &config(), &json!([])));
    }

    #[test]
    fn offers_flat_photos_with_a_face() {
        let flat = json!({ "boundarySharpness": 0.01, "edgeDensity": 0.001, "foregroundRatio": 0.3 });
        assert!(!is_offered(&flat, &config(), &json!([face(0, 20)])));
        assert!(is_offered(&flat, &config(), &json!([face(0, 30)])));
        let mut no_faces = config();
        no_faces["minFaceHeight"] = json!(0);
        assert!(!is_offered(&flat, &no_faces, &json!([face(0, 300)])));
        let mut all = config();
        all["offer"] = json!("all");
        assert!(is_offered(&flat, &all, &json!([])));
    }
}
