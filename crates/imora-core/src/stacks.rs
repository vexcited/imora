use uuid::Uuid;

use crate::{
    db::{Executor, raw::Sql},
    error::ApiResult,
};

/// gallery's `AssetTrashAll` listener: a trashed cover hands its stack to the oldest member left
/// outside the trash, like a permanent delete does. A stack with no such member keeps its cover.
pub async fn promote_trashed_covers(db: &mut dyn Executor, trashed: &[Uuid]) -> ApiResult<()> {
    if trashed.is_empty() {
        return Ok(());
    }
    let mut sql = Sql::default();
    let ids = sql.uuids(trashed);
    sql.push(&format!(
        r#"update "stack" set "id" = "next"."stackId", "primaryAssetId" = "next"."assetId" from (select "stack"."id" as "stackId", (select "member"."id" from "asset" as "member" where "member"."stackId" = "stack"."id" and "member"."deletedAt" is null and "member"."visibility" in ('archive', 'timeline') and "member"."id" != all({ids}) order by "member"."fileCreatedAt" asc limit 1) as "assetId" from "stack" inner join "asset" on "asset"."id" = "stack"."primaryAssetId" and "asset"."stackId" = "stack"."id" where "asset"."id" = any({ids})) as "next" where "stack"."id" = "next"."stackId" and "next"."assetId" is not null"#
    ));
    sql.execute(db).await?;
    Ok(())
}
