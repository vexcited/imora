//! the shared space checks imora needs to know when to refuse, since it answers spaces with an error.

use uuid::Uuid;

use crate::{db::raw::Sql, error::ApiResult};

/// `shared_space_member` rows that put a space on the viewer's timeline.
pub async fn has_timeline_spaces(db: &mut dyn crate::db::Executor, user: Uuid) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let user = sql.param(user);
    sql.push(&format!(
        r#"select "spaceId" from "shared_space_member" where "userId" = {user}::uuid and "showInTimeline" = true limit 1"#
    ));
    Ok(!sql.uuids_column(db).await?.is_empty())
}

/// whether the user belongs to any shared space.
pub async fn has_space_membership(db: &mut dyn crate::db::Executor, user: Uuid) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let user = sql.param(user);
    sql.push(&format!(r#"select "spaceId" from "shared_space_member" where "userId" = {user}::uuid limit 1"#));
    Ok(!sql.uuids_column(db).await?.is_empty())
}
