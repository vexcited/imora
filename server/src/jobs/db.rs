//! the queries job handlers run: gallery's sql as text, rows back as json.

use serde_json::Value;

use crate::{db::raw::Sql, state::AppState};

fn sql(text: &str, params: Vec<String>) -> Sql {
    let mut sql = Sql::default();
    for param in params {
        sql.param(param);
    }
    sql.push(text);
    sql
}

/// the json text a statement's first column holds, database errors kept in the message.
pub async fn json(state: &AppState, statement: &str, params: Vec<String>) -> anyhow::Result<Vec<Value>> {
    let rows = sql(statement, params).try_text_rows(&mut state.db()).await.map_err(|e| anyhow::anyhow!(e))?;
    let text = rows.into_iter().next().and_then(|row| row.into_iter().next()).flatten();
    Ok(serde_json::from_str(text.as_deref().unwrap_or("[]"))?)
}

/// every row of `query`, as json objects.
pub async fn rows(state: &AppState, query: &str, params: Vec<String>) -> anyhow::Result<Vec<Value>> {
    json(state, &format!("select coalesce(json_agg(t), '[]')::text from ({query}) t"), params).await
}

/// the rows an `insert`, `update` or `delete ... returning` gives back, which postgres only runs at
/// the top level of a statement.
pub async fn returning(state: &AppState, statement: &str, params: Vec<String>) -> anyhow::Result<Vec<Value>> {
    json(
        state,
        &format!(
            r#"with "returned" as ({statement}) select coalesce(json_agg("returned"), '[]')::text from "returned""#
        ),
        params,
    )
    .await
}

pub async fn execute(state: &AppState, query: &str, params: Vec<String>) -> anyhow::Result<usize> {
    sql(query, params).try_execute(&mut state.db()).await.map_err(|e| anyhow::anyhow!(e))
}

/// the full system config, read fresh like `getConfig({ withCache: false })`.
pub async fn config(state: &AppState) -> anyhow::Result<Value> {
    crate::system_config::load_value(&mut state.db()).await.map_err(|e| anyhow::anyhow!("{e:?}"))
}

fn uuid_array(ids: &[String]) -> String {
    format!("{{{}}}", ids.join(","))
}

/// `updateVisibility(visible, hidden)` on faces, in one transaction.
pub async fn set_visibility(
    state: &AppState,
    table: &str,
    visible: &[String],
    hidden: &[String],
) -> anyhow::Result<()> {
    let mut statements = Vec::new();
    if !visible.is_empty() {
        statements.push(format!(
            r#"update "{table}" set "isVisible" = true where "{table}"."id" = any('{}'::uuid[])"#,
            uuid_array(visible)
        ));
    }
    if !hidden.is_empty() {
        statements.push(format!(
            r#"update "{table}" set "isVisible" = false where "{table}"."id" = any('{}'::uuid[])"#,
            uuid_array(hidden)
        ));
    }
    transaction(state, statements, vec![]).await
}

/// `updateOcrVisibilities`: the visibility flags, then the search text of the visible boxes.
pub async fn set_ocr_visibility(
    state: &AppState,
    asset: &str,
    visible: &[String],
    hidden: &[String],
    text: &str,
) -> anyhow::Result<()> {
    let mut statements = Vec::new();
    if !visible.is_empty() {
        statements.push(format!(
            r#"update "asset_ocr" set "isVisible" = true where "asset_ocr"."id" = any('{}'::uuid[])"#,
            uuid_array(visible)
        ));
    }
    if !hidden.is_empty() {
        statements.push(format!(
            r#"update "asset_ocr" set "isVisible" = false where "asset_ocr"."id" = any('{}'::uuid[])"#,
            uuid_array(hidden)
        ));
    }
    statements.push(r#"update "ocr_search" set "text" = $1 where "assetId" = $2::uuid"#.to_owned());
    transaction(state, statements, vec![text.to_owned(), asset.to_owned()]).await
}

/// runs statements in one transaction; only the last one takes `params`.
async fn transaction(state: &AppState, statements: Vec<String>, params: Vec<String>) -> anyhow::Result<()> {
    if statements.is_empty() {
        return Ok(());
    }
    let mut db = state.db();
    let mut tx = db.transaction().await?;
    let last = statements.len() - 1;
    for (index, statement) in statements.into_iter().enumerate() {
        let bound = if index == last { params.clone() } else { vec![] };
        sql(&statement, bound).try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    }
    tx.commit().await?;
    Ok(())
}

/// `withLock`: `body` runs while this server holds the advisory lock `id`, one connection keeps it.
pub async fn with_lock<T, F>(state: &AppState, id: i64, body: F) -> anyhow::Result<T>
where
    F: std::future::Future<Output = anyhow::Result<T>>,
{
    let mut connection = state.db();
    let mut tx = connection.transaction().await?;
    let mut lock = Sql::default();
    // `pg_advisory_lock` returns void, which toasty cannot read.
    lock.push(&format!("select true from pg_advisory_lock({id})"));
    lock.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    let result = body.await;
    let mut unlock = Sql::default();
    unlock.push(&format!("select pg_advisory_unlock({id})"));
    unlock.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    tx.commit().await?;
    result
}
