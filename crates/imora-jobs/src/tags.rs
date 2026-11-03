//! gallery's `upsertTags`: every level of a `a/b/c` tag path created with its closure rows.

use serde_json::Value;

use super::{db, worker::JobStatus};
use imora_core::{db::raw::Sql, state::AppState};

/// `TagCleanup`: tags with no asset under them, themselves or a child, are deleted.
pub async fn cleanup(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    let count = db::execute(
        &state,
        r#"delete from "tag" where not exists (select from "tag_closure" inner join "tag_asset" on "tag_closure"."id_descendant" = "tag_asset"."tagId" where "tag"."id" = "tag_closure"."id_ancestor")"#,
        vec![],
    )
    .await?;
    if count > 0 {
        tracing::info!("Deleted {count} empty tags");
    }
    Ok(JobStatus::Success)
}

/// the leaf tag of each path, created as needed, in the order given and deduplicated.
pub async fn upsert_tags(state: &AppState, owner: &str, tags: &[String]) -> anyhow::Result<Vec<String>> {
    let mut seen = std::collections::HashSet::new();
    let mut leaves = Vec::new();
    for tag in tags.iter().filter(|t| seen.insert((*t).clone())) {
        let mut parent: Option<(String, String)> = None;
        for part in tag.split('/').filter(|p| !p.is_empty()) {
            let value = match &parent {
                Some((_, parent_value)) => format!("{parent_value}/{part}"),
                None => part.to_string(),
            };
            let mut sql = Sql::default();
            let (user, text) = (sql.param(owner), sql.param(&value));
            let parent_id = match &parent {
                Some((id, _)) => format!("{}::uuid", sql.param(id)),
                None => "null".into(),
            };
            sql.push(&format!(
                r#"with "created_tag" as (insert into "tag" ("userId", "value", "parentId") values ({user}::uuid, {text}, {parent_id}) on conflict ("userId", "value") do update set "parentId" = {parent_id} returning *), "created_tag_closures" as (insert into "tag_closure" ("id_ancestor", "id_descendant") select "created_tag"."id" as "id_ancestor", "created_tag"."id" as "id_descendant" from "created_tag" union all select "tag_closure"."id_ancestor", "created_tag"."id" as "id_descendant" from "created_tag" inner join "tag_closure" on "tag_closure"."id_descendant" = "created_tag"."parentId" on conflict do nothing) select coalesce(json_agg("created_tag"), '[]')::text from "created_tag""#
            ));
            let rows = sql.try_text_rows(&mut state.db()).await.map_err(|e| anyhow::anyhow!(e))?;
            let text = rows.into_iter().next().and_then(|r| r.into_iter().next()).flatten();
            let rows: Vec<Value> = serde_json::from_str(text.as_deref().unwrap_or("[]"))?;
            let row = rows.into_iter().next().ok_or_else(|| anyhow::anyhow!("no tag returned"))?;
            parent = Some((
                row["id"].as_str().unwrap_or_default().to_string(),
                row["value"].as_str().unwrap_or_default().to_string(),
            ));
        }
        if let Some((id, _)) = parent {
            leaves.push(id);
        }
    }
    Ok(leaves)
}
