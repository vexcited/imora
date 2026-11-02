//! gallery's `ConfigInit` and `ConfigUpdate` listeners for the worker features imora has. gallery's
//! workers ran them next to imora before, now imora's own worker has to.

use serde_json::{Value, json};

use super::{JobItem, db, identity, pets, smart_search, spatial};
use imora_core::{
    error::ApiResult,
    state::AppState,
    system_config::admin::{self, AdminConfig},
};

/// `DatabaseLock.CLIPDimSize`.
const CLIP_DIM_LOCK: i64 = 512;

/// `ConfigInit` on the worker, once at startup.
pub fn init(state: AppState) {
    if !state.jobs.microservices() {
        return;
    }
    tokio::spawn(async move {
        if let Err(error) = run_init(&state).await {
            tracing::error!("applying the config on startup: {error}");
        }
    });
}

async fn run_init(state: &AppState) -> anyhow::Result<()> {
    let config = db::config(state).await?;
    classification_init(state, &config).await?;
    clip_init(state, &config, None).await?;
    pets::model_switch(state, &config, None).await?;
    Ok(())
}

/// `ConfigUpdate` on the worker, after an admin saved the config. gallery awaits its listeners
/// before answering the save, so this does too.
pub async fn updated(state: &AppState, old: &Value, new: &Value) {
    if !state.jobs.microservices() {
        return;
    }
    if let Err(error) = run_update(state, old, new).await {
        tracing::error!("applying the new config: {error}");
    }
}

async fn run_update(state: &AppState, old: &Value, new: &Value) -> anyhow::Result<()> {
    // `VersionService`: turning the check on runs one.
    if old["newVersionCheck"]["enabled"] != true && new["newVersionCheck"]["enabled"] == true {
        state.jobs.queue(JobItem::new("VersionCheck", json!({}))).await?;
    }
    // `PersonService`: only turning suggestions on sweeps the library, re-saving does not.
    if !identity::suggestions_enabled(old) && identity::suggestions_enabled(new) {
        state.jobs.queue(JobItem::new("FaceSuggestionMaintenance", json!({}))).await?;
    }
    classification_update(state, old, new).await?;
    clip_init(state, new, Some(old)).await?;
    pets::model_switch(state, new, Some(old)).await?;
    spatial::model_switch(state, new, old).await?;
    Ok(())
}

async fn set_metadata(state: &AppState, key: &str, value: &Value) -> anyhow::Result<()> {
    db::execute(
        state,
        r#"insert into "system_metadata" ("key", "value") values ($1, $2::jsonb) on conflict ("key") do update set "value" = $2::jsonb"#,
        vec![key.to_owned(), value.to_string()],
    )
    .await?;
    Ok(())
}

/// `ClassificationService.onConfigInit`: changes made while no worker ran are reconciled against the
/// last classification config it saw.
async fn classification_init(state: &AppState, config: &Value) -> anyhow::Result<()> {
    let snapshot =
        db::rows(state, r#"select "value" from "system_metadata" where "key" = 'classification-config-state'"#, vec![])
            .await?;
    if let Some(snapshot) = snapshot.first().map(|row| &row["value"])
        && !snapshot.is_null()
    {
        reconcile_auto_tags(state, snapshot, &config["classification"]).await?;
    }
    set_metadata(state, "classification-config-state", &config["classification"]).await
}

/// `ClassificationService.onConfigUpdate`.
async fn classification_update(state: &AppState, old: &Value, new: &Value) -> anyhow::Result<()> {
    let clip = |c: &Value| c.pointer("/machineLearning/clip/modelName").cloned();
    let clip_changed = clip(old) != clip(new);
    // `JSON.stringify` on both sides, so the key order counts like in gallery.
    let text = |c: &Value| serde_json::to_string(&c["classification"]).ok();
    let classification_changed = text(old) != text(new);
    if !clip_changed && !classification_changed {
        return Ok(());
    }
    if classification_changed {
        reconcile_auto_tags(state, &old["classification"], &new["classification"]).await?;
        set_metadata(state, "classification-config-state", &new["classification"]).await?;
    }
    Ok(())
}

/// `reconcileAutoTags`: a removed category, or one made stricter, loses the tags it gave.
async fn reconcile_auto_tags(state: &AppState, previous: &Value, current: &Value) -> anyhow::Result<()> {
    let categories = |c: &Value| c["categories"].as_array().cloned().unwrap_or_default();
    let current = categories(current);
    for previous in categories(previous) {
        let name = previous["name"].as_str().unwrap_or_default();
        match current.iter().find(|c| c["name"].as_str() == Some(name)) {
            None => {
                tracing::info!("Classification category \"{name}\" removed; clearing auto-tag assignments");
                remove_auto_tags(state, name).await?;
            }
            Some(category) => {
                let (before, after) =
                    (previous["similarity"].as_f64().unwrap_or(0.0), category["similarity"].as_f64().unwrap_or(0.0));
                if after > before {
                    tracing::info!(
                        "Classification category \"{name}\" similarity increased ({before} → {after}); clearing auto-tag assignments"
                    );
                    remove_auto_tags(state, name).await?;
                }
            }
        }
    }
    Ok(())
}

/// `removeAutoTagAssignments`: photos the category archived come back, then its tags come off.
async fn remove_auto_tags(state: &AppState, name: &str) -> anyhow::Result<()> {
    let tags = db::rows(state, r#"select "id" from "tag" where "value" = $1"#, vec![format!("Auto/{name}")]).await?;
    if tags.is_empty() {
        return Ok(());
    }
    let ids: Vec<String> = tags.iter().filter_map(|t| t["id"].as_str().map(str::to_owned)).collect();
    let ids = format!("{{{}}}", ids.join(","));
    let assets =
        db::rows(state, r#"select "assetId" from "tag_asset" where "tagId" = any($1::uuid[])"#, vec![ids.clone()])
            .await?;
    if !assets.is_empty() {
        let assets: Vec<String> = assets.iter().filter_map(|a| a["assetId"].as_str().map(str::to_owned)).collect();
        db::execute(
            state,
            r#"update "asset" set "visibility" = 'timeline' where "id" = any($1::uuid[]) and "visibility" = 'archive'"#,
            vec![format!("{{{}}}", assets.join(","))],
        )
        .await?;
    }
    db::execute(state, r#"delete from "tag_asset" where "tagId" = any($1::uuid[])"#, vec![ids]).await?;
    Ok(())
}

/// `SmartInfoService.init`: the embedding column follows the clip model's size, and a new model
/// drops the embeddings of the old one.
async fn clip_init(state: &AppState, new: &Value, old: Option<&Value>) -> anyhow::Result<()> {
    if !smart_search::enabled(new) {
        return Ok(());
    }
    db::with_lock(state, CLIP_DIM_LOCK, async {
        let model = smart_search::model(new);
        let dimension = smart_search::clip_dimension(&model)?;
        let current = smart_search::dimension_size(state, "smart_search").await?;
        tracing::trace!("Current database CLIP dimension size is {current}");
        let model_change = old.is_some_and(|old| smart_search::model(old) != model);
        let size_change = current != dimension;
        if !model_change && !size_change {
            return Ok(());
        }
        if size_change {
            tracing::info!("Dimension size of model {model} is {dimension}, but database expects {current}.");
            tracing::info!("Updating database CLIP dimension size to {dimension}.");
            smart_search::set_dimension_size(state, dimension).await?;
            tracing::info!("Successfully updated database CLIP dimension size from {current} to {dimension}.");
        } else {
            db::execute(state, r#"truncate "smart_search""#, vec![]).await?;
        }
        Ok(())
    })
    .await
}

/// `updateAdminConfig`: saves the config, then runs gallery's `ConfigUpdate` listeners and tells the
/// clients, answering the saved config.
pub async fn update(state: &AppState, config: AdminConfig) -> ApiResult<Value> {
    let (old, new) = admin::save(&mut state.db(), config).await?;
    updated(state, &old, &new).await;
    imora_core::socket::events::config_updated(state, old, new.clone());
    Ok(new)
}
