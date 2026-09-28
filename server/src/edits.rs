//! `/assets/:id/edits`, gallery's non-destructive editor: crop, rotate, mirror and video trim.

use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::{
    access::{self, Permission},
    assets::queue,
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{
        Dto, Validator,
        validate::{invalid_type_issue, too_small_issue},
    },
    jobs::JobItem,
    people::json_rows,
    state::AppState,
};

const ACTIONS: [&str; 4] = ["crop", "rotate", "mirror", "trim"];
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// one issue of zod, `abort` marks the ones that stop later checks.
struct Issue {
    value: Value,
    abort: bool,
}

fn path_with(base: &[Value], tail: &[Value]) -> Value {
    Value::Array(base.iter().chain(tail).cloned().collect())
}

/// `z.int().min(min)` or `z.number().min(min)` at `key` of `object`, with its path relative to it.
fn number_field(
    object: &Map<String, Value>,
    key: &str,
    int: bool,
    min: f64,
    max: Option<f64>,
    issues: &mut Vec<Issue>,
) {
    let path = json!([key]);
    let Some(number) = object.get(key).and_then(Value::as_f64) else {
        issues.push(Issue { value: invalid_type_issue("number", path, object.get(key)), abort: true });
        return;
    };
    if int && (number.fract() != 0.0 || number.abs() > MAX_SAFE_INTEGER) {
        issues.push(Issue {
            value: json!({ "expected": "int", "format": "safeint", "code": "invalid_type", "path": path, "message": "Invalid input: expected int, received number" }),
            abort: true,
        });
        return;
    }
    let js = |n: f64| if n.fract() == 0.0 { json!(n as i64) } else { json!(n) };
    if number < min {
        issues.push(Issue { value: too_small_issue("number", js(min), path), abort: false });
    } else if let Some(max) = max
        && number > max
    {
        issues.push(Issue {
            value: json!({ "origin": "number", "code": "too_big", "maximum": js(max), "inclusive": true, "path": path, "message": format!("Too big: expected number to be <={}", js(max)) }),
            abort: false,
        });
    }
}

/// one parameter schema run on `value`, issues relative to it.
fn parameters(action: &str, value: &Value) -> Vec<Issue> {
    let Value::Object(object) = value else {
        return vec![Issue { value: invalid_type_issue("object", json!([]), Some(value)), abort: true }];
    };
    let mut issues = Vec::new();
    match action {
        "crop" => {
            number_field(object, "x", true, 0.0, None, &mut issues);
            number_field(object, "y", true, 0.0, None, &mut issues);
            number_field(object, "width", true, 1.0, None, &mut issues);
            number_field(object, "height", true, 1.0, None, &mut issues);
        }
        "rotate" => {
            let before = issues.len();
            number_field(object, "angle", true, 0.0, Some(270.0), &mut issues);
            let aborted = issues[before..].iter().any(|i| i.abort);
            let angle = object.get("angle").and_then(Value::as_f64);
            if !aborted && !angle.is_some_and(|a| [0.0, 90.0, 180.0, 270.0].contains(&a)) {
                issues.push(Issue {
                    value: json!({ "code": "custom", "path": ["angle"], "message": "Angle must be one of the following values: 0, 90, 180, 270" }),
                    abort: false,
                });
            }
        }
        "mirror" => {
            if !matches!(object.get("axis").and_then(Value::as_str), Some("horizontal" | "vertical")) {
                issues.push(Issue {
                    value: json!({ "code": "invalid_value", "values": ["horizontal", "vertical"], "path": ["axis"], "message": "Invalid option: expected one of \"horizontal\"|\"vertical\"" }),
                    abort: true,
                });
            }
        }
        _ => {
            number_field(object, "startTime", false, 0.0, None, &mut issues);
            number_field(object, "endTime", false, 0.0, None, &mut issues);
            if !issues.iter().any(|i| i.abort) {
                let (start, end) =
                    (object["startTime"].as_f64().unwrap_or(0.0), object["endTime"].as_f64().unwrap_or(0.0));
                if end <= start {
                    issues.push(Issue {
                        value: json!({ "code": "custom", "path": ["endTime"], "message": "endTime must be greater than startTime" }),
                        abort: false,
                    });
                }
            }
        }
    }
    issues
}

fn keys(action: &str) -> &'static str {
    match action {
        "crop" => "x, y, width, height",
        "rotate" => "angle",
        "mirror" => "axis",
        _ => "startTime, endTime",
    }
}

/// the declared keys of an action's parameters, in schema order, as zod outputs them.
fn clean(action: &str, value: &Value) -> Value {
    let keys: &[&str] = match action {
        "crop" => &["x", "y", "width", "height"],
        "rotate" => &["angle"],
        "mirror" => &["axis"],
        _ => &["startTime", "endTime"],
    };
    let mut out = Map::new();
    for key in keys {
        if let Some(v) = value.get(*key) {
            out.insert((*key).into(), v.clone());
        }
    }
    Value::Object(out)
}

/// `AssetEditsCreateDto`.
pub struct EditsCreate {
    edits: Vec<(String, Value)>,
}

impl Dto for EditsCreate {
    fn validate(v: &mut Validator) -> Self {
        let edits_path: Vec<Value> = match v.path("edits") {
            Value::Array(items) => items,
            _ => vec![json!("edits")],
        };
        let raw = v.raw_field("edits");
        let Some(Value::Array(items)) = raw else {
            v.push_issue(invalid_type_issue("array", Value::Array(edits_path), raw.as_ref()));
            return Self { edits: Vec::new() };
        };
        let mut issues: Vec<Issue> = Vec::new();
        let mut edits = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let base: Vec<Value> = edits_path.iter().cloned().chain([json!(index)]).collect();
            let Value::Object(object) = item else {
                issues.push(Issue { value: invalid_type_issue("object", Value::Array(base), Some(item)), abort: true });
                continue;
            };
            let mut own: Vec<Issue> = Vec::new();
            let action = object.get("action").and_then(Value::as_str).filter(|a| ACTIONS.contains(a));
            if action.is_none() {
                own.push(Issue {
                    value: json!({ "code": "invalid_value", "values": ACTIONS, "path": path_with(&base, &[json!("action")]), "message": "Invalid option: expected one of \"crop\"|\"rotate\"|\"mirror\"|\"trim\"" }),
                    abort: true,
                });
            }

            // the parameters union: the first schema that passes, else the only one that failed softly.
            let params = object.get("parameters").cloned().unwrap_or(Value::Null);
            let params_path: Vec<Value> = base.iter().cloned().chain([json!("parameters")]).collect();
            let results: Vec<Vec<Issue>> = ACTIONS.iter().map(|a| parameters(a, &params)).collect();
            let mut chosen: Option<usize> = results.iter().position(Vec::is_empty);
            if chosen.is_none() {
                let soft: Vec<usize> =
                    (0..results.len()).filter(|i| !results[*i].iter().any(|issue| issue.abort)).collect();
                if soft.len() == 1 {
                    chosen = Some(soft[0]);
                    for issue in &results[soft[0]] {
                        let mut value = issue.value.clone();
                        let relative = value["path"].as_array().cloned().unwrap_or_default();
                        value["path"] = path_with(&params_path, &relative);
                        own.push(Issue { value, abort: issue.abort });
                    }
                } else {
                    let errors: Vec<Value> =
                        results.iter().map(|r| Value::Array(r.iter().map(|i| i.value.clone()).collect())).collect();
                    own.push(Issue {
                        value: json!({ "code": "invalid_union", "errors": errors, "path": Value::Array(params_path.clone()), "message": "Invalid parameters for action, expected keys by action: crop: [x, y, width, height]; rotate: [angle]; mirror: [axis]; trim: [startTime, endTime]" }),
                        abort: true,
                    });
                }
            }

            // `superRefine`: the parameters must also fit the action's own schema.
            if !own.iter().any(|i| i.abort)
                && let Some(action) = action
                && !parameters(action, &params).is_empty()
            {
                own.push(Issue {
                    value: json!({ "code": "custom", "path": Value::Array(params_path.clone()), "message": format!("Invalid parameters for action '{action}', expecting keys: {}", keys(action)) }),
                    abort: false,
                });
            }
            if let (Some(action), Some(_)) = (action, chosen) {
                edits.push((action.to_string(), clean(action, &params)));
            }
            issues.extend(own);
        }
        if items.is_empty() {
            issues.push(Issue { value: too_small_issue("array", 1, Value::Array(edits_path.clone())), abort: false });
        }
        // `uniqueEditActions`, mirrors count once per axis.
        if !issues.iter().any(|i| i.abort) {
            let mut seen = std::collections::HashSet::new();
            let duplicate = edits.iter().any(|(action, params)| {
                let key = if action == "mirror" { format!("mirror-{params}") } else { action.clone() };
                !seen.insert(key)
            });
            if duplicate {
                issues.push(Issue {
                    value: json!({ "code": "custom", "path": Value::Array(edits_path.clone()), "message": "Duplicate edit actions are not allowed" }),
                    abort: false,
                });
            }
        }
        for issue in issues {
            v.push_issue(issue.value);
        }
        Self { edits }
    }
}

/// `assetEditRepository.getAll`.
async fn all(db: &mut toasty::Db, id: Uuid) -> ApiResult<Vec<Value>> {
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select "id", "action", "parameters" from "asset_edit" where "assetId" = {asset}::uuid order by "sequence" asc) as t"#
    ));
    json_rows(sql, db).await
}

/// `replaceAll`, in one transaction.
async fn replace_all(db: &mut toasty::Db, id: Uuid, edits: &[(String, Value)]) -> ApiResult<Vec<Value>> {
    let mut tx = db.transaction().await?;
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(r#"delete from "asset_edit" where "assetId" = {asset}::uuid"#));
    sql.execute(&mut tx).await?;
    let rows = if edits.is_empty() {
        Vec::new()
    } else {
        let mut sql = Sql::default();
        let values: Vec<String> = edits
            .iter()
            .enumerate()
            .map(|(i, (action, params))| {
                format!(
                    "({}::uuid, {}::integer, {}, {}::jsonb)",
                    sql.param(id),
                    sql.param(i),
                    sql.param(action),
                    sql.param(params)
                )
            })
            .collect();
        sql.push(&format!(
            r#"with "inserted" as (insert into "asset_edit" ("assetId", "sequence", "action", "parameters") values {} returning "id", "action", "parameters") select row_to_json("inserted")::text from "inserted""#,
            values.join(", ")
        ));
        json_rows(sql, &mut tx).await?
    };
    tx.commit().await?;
    Ok(rows)
}

pub async fn get(db: &mut toasty::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    access::require(db, auth, Permission::AssetRead, &[id]).await?;
    Ok(json!({ "assetId": id, "edits": all(db, id).await? }))
}

/// `getForEdit`.
async fn for_edit(db: &mut toasty::Db, id: Uuid) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(
        r#"select row_to_json(t)::text from (select "asset"."type", "asset"."livePhotoVideoId", "asset"."originalPath", "asset"."originalFileName", "asset"."duration", "asset_exif"."exifImageWidth", "asset_exif"."exifImageHeight", "asset_exif"."orientation", "asset_exif"."projectionType" from "asset" inner join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."id" = {asset}::uuid) as t"#
    ));
    Ok(json_rows(sql, db).await?.into_iter().next())
}

/// `AssetService.editAsset`.
pub async fn create(state: &AppState, auth: &AuthContext, id: Uuid, dto: EditsCreate) -> ApiResult<Value> {
    let db = &mut state.db();
    access::require(db, auth, Permission::AssetEditCreate, &[id]).await?;
    let Some(asset) = for_edit(db, id).await? else {
        return Err(ApiError::bad_request("Asset not found"));
    };
    let mut edits = dto.edits;
    let has_trim = edits.iter().any(|(action, _)| action == "trim");
    let has_spatial = edits.iter().any(|(action, _)| action != "trim");
    if has_trim && has_spatial {
        return Err(ApiError::bad_request("Cannot combine trim with spatial edits"));
    }
    let original = asset["originalPath"].as_str().unwrap_or_default().to_string();

    if has_trim {
        if asset["type"] != "VIDEO" {
            return Err(ApiError::bad_request("Trim is only supported for video assets"));
        }
        if !asset["livePhotoVideoId"].is_null() {
            return Err(ApiError::bad_request("Trimming live photos is not supported"));
        }
        let media = state.config.media_location.to_string_lossy().to_string();
        if original.starts_with('/') && !original.starts_with(&media) {
            return Err(ApiError::bad_request("Video trimming is not available for external library videos"));
        }
        let probed = match crate::media::probe::probe(std::path::Path::new(&original)).await {
            Ok(probed) => probed,
            Err(_) => {
                tracing::error!("Failed to probe video for trim (asset {id})");
                return Err(ApiError::bad_request("Unable to read video for trimming"));
            }
        };
        if probed.video_streams.is_empty() {
            return Err(ApiError::bad_request("Cannot trim audio-only files"));
        }
        let existing = all(db, id).await?;
        let existing_trim = existing.iter().find(|e| e["action"] == "trim");
        let existing_original = existing_trim.and_then(|t| t["parameters"]["originalDuration"].as_f64());
        let duration = existing_original.or_else(|| asset["duration"].as_f64().map(|d| d / 1000.0));
        let Some(duration) = duration.filter(|d| *d > 0.0) else {
            return Err(ApiError::bad_request("Video duration is not available"));
        };
        if duration < 2.0 {
            return Err(ApiError::bad_request("Video is too short to trim (minimum 2 seconds)"));
        }
        let trim = edits.iter_mut().find(|(action, _)| action == "trim").map(|(_, p)| p).expect("a trim");
        let (start, end) = (trim["startTime"].as_f64().unwrap_or(0.0), trim["endTime"].as_f64().unwrap_or(0.0));
        if end > duration {
            return Err(ApiError::bad_request("End time exceeds video duration"));
        }
        if start == 0.0 && end >= duration && existing_trim.is_none() {
            return Err(ApiError::bad_request("Trim must actually remove content"));
        }
        trim["originalDuration"] = json!(duration);
    } else {
        if asset["type"] != "IMAGE" {
            return Err(ApiError::bad_request("Only images can be edited"));
        }
        if !asset["livePhotoVideoId"].is_null() {
            return Err(ApiError::bad_request("Editing live photos is not supported"));
        }
        let name = asset["originalFileName"].as_str().unwrap_or_default().to_lowercase();
        if asset["projectionType"] == "EQUIRECTANGULAR" || name.ends_with(".insp") {
            return Err(ApiError::bad_request("Editing panorama images is not supported"));
        }
        if original.to_lowercase().ends_with(".gif") {
            return Err(ApiError::bad_request("Editing GIF images is not supported"));
        }
        if original.to_lowercase().ends_with(".svg") {
            return Err(ApiError::bad_request("Editing SVG images is not supported"));
        }
        // `getDimensions`, swapped for quarter turns.
        let (w, h) =
            (asset["exifImageWidth"].as_f64().unwrap_or(0.0), asset["exifImageHeight"].as_f64().unwrap_or(0.0));
        let flipped = asset["orientation"]
            .as_str()
            .and_then(|o| o.parse::<i64>().ok())
            .is_some_and(|o| [5, 6, 7, 8, -90, 90].contains(&o));
        let (width, height) = if w == 0.0 || h == 0.0 {
            (0.0, 0.0)
        } else if flipped {
            (h, w)
        } else {
            (w, h)
        };
        if width == 0.0 || height == 0.0 {
            return Err(ApiError::bad_request("Asset dimensions are not available for editing"));
        }
        if let Some((_, crop)) = edits.iter().find(|(action, _)| action == "crop") {
            if edits[0].0 != "crop" {
                return Err(ApiError::bad_request("Crop action must be the first edit action"));
            }
            let n = |k: &str| crop[k].as_f64().unwrap_or(0.0);
            if n("x") + n("width") > width || n("y") + n("height") > height {
                return Err(ApiError::bad_request("Crop parameters are out of bounds"));
            }
        }
    }

    let saved = replace_all(db, id, &edits).await?;
    queue(state, vec![JobItem::new("AssetEditThumbnailGeneration", json!({ "id": id }))]).await?;
    Ok(json!({ "assetId": id, "edits": saved }))
}

/// `AssetService.removeAssetEdits`, a trimmed video gets its original length back.
pub async fn remove(state: &AppState, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    let db = &mut state.db();
    access::require(db, auth, Permission::AssetEditDelete, &[id]).await?;
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(r#"select "id"::text from "asset" where "id" = {asset}::uuid"#));
    if sql.text(db).await?.is_none() {
        return Err(ApiError::bad_request("Asset not found"));
    }
    let existing = all(db, id).await?;
    if let Some(original) = existing
        .iter()
        .find(|e| e["action"] == "trim")
        .and_then(|t| t["parameters"]["originalDuration"].as_f64())
        .filter(|d| *d != 0.0)
    {
        let mut sql = Sql::default();
        let (duration, asset) = (sql.param((original * 1000.0).round() as i64), sql.param(id));
        sql.push(&format!(r#"update "asset" set "duration" = {duration}::integer where "id" = {asset}::uuid"#));
        sql.execute(db).await?;
    }
    replace_all(db, id, &[]).await?;
    queue(state, vec![JobItem::new("AssetEditThumbnailGeneration", json!({ "id": id }))]).await
}
