//! the vector indexes gallery searches with, and how many lists a search probes.

use crate::{db::raw::Sql, error::ApiResult};

/// `probes[VectorIndex.Clip]`: an eighth of the clip index lists, one without vectorchord.
pub async fn clip_probes(db: &mut crate::db::Db) -> ApiResult<i64> {
    index_probes(db, "clip_index").await
}

/// `probes[index]`, from the lists the index was built with.
pub async fn index_probes(db: &mut crate::db::Db, index: &str) -> ApiResult<i64> {
    let mut sql = Sql::default();
    let name = sql.param(index);
    sql.push(&format!("select indexdef from pg_indexes where indexname = {name}"));
    let definition = sql.text(db).await?.unwrap_or_default();
    if !definition.to_lowercase().contains("using vchordrq") {
        return Ok(1);
    }
    let lists = definition
        .split("lists = [")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .and_then(|n| n.trim().parse::<i64>().ok())
        .unwrap_or(1);
    Ok((lists + 7) / 8)
}
