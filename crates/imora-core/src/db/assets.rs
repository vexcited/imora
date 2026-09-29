//! the asset file lookups several services share, gallery's `getForThumbnail` and `getForOriginal`.

use uuid::Uuid;

use crate::{
    db::raw::Sql,
    error::{ApiError, ApiResult},
};

/// the file [`find_thumbnail`] answers with.
pub struct Thumbnail {
    pub original_path: String,
    pub original_file_name: String,
    pub path: Option<String>,
}

/// `getForThumbnail`: the requested file, a thumbnail falling back to the preview.
pub async fn find_thumbnail(db: &mut crate::db::Db, id: Uuid, size: &str, edited: bool) -> ApiResult<Thumbnail> {
    let types: &[&str] = if size == "thumbnail" { &["thumbnail", "preview"] } else { &[size] };
    let mut sql = Sql::default();
    let list = types.iter().map(|t| format!("'{t}'")).collect::<Vec<_>>().join(", ");
    let (id, size) = (sql.param(id), sql.param(size));
    let direction = if edited { "desc" } else { "asc" };
    sql.push(&format!(
        r#"select "asset"."originalPath", "asset"."originalFileName", "asset_file"."path" from "asset"
        left join "asset_file" on "asset"."id" = "asset_file"."assetId" and "asset_file"."type" in ({list})
        where "asset"."id" = {id}::uuid
        order by case when asset_file.type = {size} then 0 else 1 end, "asset_file"."isEdited" {direction}
        limit 1"#
    ));

    let row = sql.text_rows(db).await?.into_iter().next().ok_or_else(|| ApiError::internal("no result"))?;
    let mut columns = row.into_iter();
    Ok(Thumbnail {
        original_path: columns.next().flatten().unwrap_or_default(),
        original_file_name: columns.next().flatten().unwrap_or_default(),
        path: columns.next().flatten(),
    })
}

/// `getForOriginal`: the original path and, when asked, the edited full size or video.
pub async fn find_originals(
    db: &mut crate::db::Db,
    ids: &[Uuid],
    edited: bool,
) -> ApiResult<Vec<(Uuid, String, String, Option<String>)>> {
    let mut sql = Sql::default();
    let list = sql.uuids(ids);
    let edited_path = if edited {
        r#"(select "asset_file"."path" from "asset_file" where "asset_file"."assetId" = "asset"."id"
          and "asset_file"."isEdited" = true and "asset_file"."type" in ('fullsize', 'encoded_video')
          order by "asset_file"."type" asc limit 1)"#
    } else {
        "null"
    };
    sql.push(&format!(
        r#"select "asset"."id", "originalFileName", "originalPath", {edited_path} from "asset" where "asset"."id" = any({list})"#
    ));
    Ok(sql
        .text_rows(db)
        .await?
        .into_iter()
        .filter_map(|row| {
            let mut columns = row.into_iter();
            let id = columns.next().flatten()?.parse().ok()?;
            let name = columns.next().flatten().unwrap_or_default();
            let path = columns.next().flatten().unwrap_or_default();
            Some((id, name, path, columns.next().flatten()))
        })
        .collect())
}
