//! album comments and likes, gallery's `activity.service.ts`.

use serde_json::Value;
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::Sql,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
};

use crate::albums;

const TYPES: [&str; 2] = ["comment", "like"];
const LEVELS: [&str; 2] = ["album", "asset"];

pub struct ActivityQuery {
    pub album_id: Uuid,
    pub asset_id: Option<Uuid>,
}

impl Dto for ActivityQuery {
    fn validate(v: &mut Validator) -> Self {
        Self { album_id: v.uuid("albumId"), asset_id: v.optional_uuid("assetId") }
    }
}

pub struct ActivitySearch {
    pub album_id: Uuid,
    pub asset_id: Option<Uuid>,
    pub kind: Option<String>,
    pub level: Option<String>,
    pub user_id: Option<Uuid>,
}

impl Dto for ActivitySearch {
    fn validate(v: &mut Validator) -> Self {
        Self {
            album_id: v.uuid("albumId"),
            asset_id: v.optional_uuid("assetId"),
            kind: v.optional_enum("type", &TYPES),
            level: v.optional_enum("level", &LEVELS),
            user_id: v.optional_uuid("userId"),
        }
    }
}

pub struct ActivityCreate {
    pub album_id: Uuid,
    pub asset_id: Option<Uuid>,
    pub kind: String,
    pub comment: Option<String>,
}

impl Dto for ActivityCreate {
    fn validate(v: &mut Validator) -> Self {
        let dto = Self {
            album_id: v.uuid("albumId"),
            asset_id: v.optional_uuid("assetId"),
            kind: v.enum_value("type", &TYPES),
            comment: v.optional_string("comment"),
        };
        if !v.has_aborting_issue() {
            let comment = dto.comment.as_deref();
            let is_comment = dto.kind == "comment";
            v.refine(
                "comment",
                !is_comment || comment.is_some_and(|c| !c.trim().is_empty()),
                "Comment is required when type is COMMENT",
            );
            v.refine(
                "comment",
                is_comment || comment.is_none_or(str::is_empty),
                "Comment must not be provided when type is not COMMENT",
            );
        }
        dto
    }
}

/// `activity.*` with the author, shaped like `mapActivity`.
const ACTIVITY: &str = r#"activity.id, activity."assetId",
  to_char(activity."createdAt" at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') as "createdAt",
  activity.comment, case when activity."isLiked" then 'like' else 'comment' end as type,
  json_build_object('id', "user".id, 'email', "user".email, 'name', "user".name,
    'profileImagePath', "user"."profileImagePath",
    'avatarColor', "user"."avatarColor", 'profileChangedAt', "user"."profileChangedAt") as "user""#;

/// fills the avatar color gallery derives from the email when none is stored.
fn with_avatar_color(mut activity: Value) -> Value {
    if let Some(user) = activity.get_mut("user")
        && user["avatarColor"].is_null()
    {
        let color = imora_core::dto::email_avatar_color(user["email"].as_str().unwrap_or_default());
        user["avatarColor"] = color.into();
    }
    activity
}

struct Search {
    album_id: Uuid,
    user_id: Option<Uuid>,
    /// `Some(None)` searches album level activity only.
    asset_id: Option<Option<Uuid>>,
    is_liked: Option<bool>,
}

async fn search(db: &mut imora_core::db::Db, search: Search) -> ApiResult<Vec<Value>> {
    let mut sql = Sql::default();
    let mut conditions = Vec::new();
    if let Some(user) = search.user_id {
        conditions.push(format!(r#"activity."userId" = {}::uuid"#, sql.param(user)));
    }
    match search.asset_id {
        Some(None) => conditions.push(r#""assetId" is null"#.to_string()),
        Some(Some(asset)) => conditions.push(format!(r#"activity."assetId" = {}::uuid"#, sql.param(asset))),
        None => {}
    }
    conditions.push(format!(r#"activity."albumId" = {}::uuid"#, sql.param(search.album_id)));
    if let Some(liked) = search.is_liked {
        conditions.push(format!(r#"activity."isLiked" = {}::boolean"#, sql.param(liked)));
    }
    sql.push(&format!(
        r#"select coalesce(json_agg(t order by t.sort asc), '[]')::text from (
          select {ACTIVITY}, activity."createdAt" as sort from activity
          inner join "user" on "user".id = activity."userId" and "user"."deletedAt" is null
          left join asset on asset.id = activity."assetId"
          where {} and ((asset."deletedAt" is null and asset.visibility in ('archive', 'timeline')) or asset.id is null)
        ) as t"#,
        conditions.join(" and ")
    ));
    let rows: Vec<Value> = serde_json::from_str(&sql.text(db).await?.unwrap_or_else(|| "[]".into()))?;
    Ok(rows
        .into_iter()
        .map(|mut row| {
            if let Some(map) = row.as_object_mut() {
                map.shift_remove("sort");
            }
            with_avatar_color(row)
        })
        .collect())
}

/// `getAll`.
pub async fn get_all(db: &mut imora_core::db::Db, auth: &AuthContext, dto: ActivitySearch) -> ApiResult<Value> {
    access::require(db, auth, Permission::AlbumRead, &[dto.album_id]).await?;
    let direct = albums::has_direct_access(db, auth.user.id, dto.album_id).await?;
    let activities = search(
        db,
        Search {
            album_id: dto.album_id,
            user_id: dto.user_id,
            asset_id: if dto.level.as_deref() == Some("album") { Some(None) } else { dto.asset_id.map(Some) },
            is_liked: dto.kind.as_deref().map(|kind| kind == "like"),
        },
    )
    .await?;

    Ok(Value::Array(
        activities
            .into_iter()
            .filter(|activity| direct || !activity["assetId"].is_null())
            .map(|mut activity| {
                if !direct {
                    activity["user"]["email"] = "".into();
                }
                activity
            })
            .collect(),
    ))
}

/// `getStatistics`.
pub async fn statistics(db: &mut imora_core::db::Db, auth: &AuthContext, dto: ActivityQuery) -> ApiResult<Value> {
    access::require(db, auth, Permission::AlbumRead, &[dto.album_id]).await?;
    let direct = albums::has_direct_access(db, auth.user.id, dto.album_id).await?;

    let mut sql = Sql::default();
    let asset = dto
        .asset_id
        .map(|asset| format!(r#" and activity."assetId" = {}::uuid"#, sql.param(asset)))
        .unwrap_or_default();
    let album = sql.param(dto.album_id);
    let album_level = if direct { r#" or asset.id is null"# } else { "" };
    sql.push(&format!(
        r#"select json_build_object('comments', count(*) filter (where activity."isLiked" = false), 'likes', count(*) filter (where activity."isLiked" = true))::text
        from activity
        inner join "user" on "user".id = activity."userId" and "user"."deletedAt" is null
        left join asset on asset.id = activity."assetId"
        where activity."albumId" = {album}::uuid{asset}
          and ((asset."deletedAt" is null and asset.visibility in ('archive', 'timeline')){album_level})"#
    ));
    Ok(serde_json::from_str(&sql.text(db).await?.ok_or_else(|| ApiError::internal("no statistics"))?)?)
}

/// `create`, answering whether an existing like was returned instead.
pub async fn create(db: &mut imora_core::db::Db, auth: &AuthContext, dto: ActivityCreate) -> ApiResult<(bool, Value)> {
    access::require(db, auth, Permission::ActivityCreate, &[dto.album_id]).await?;
    let like = dto.kind == "like";

    if like {
        let existing = search(
            db,
            Search {
                album_id: dto.album_id,
                user_id: Some(auth.user.id),
                asset_id: Some(dto.asset_id),
                is_liked: Some(true),
            },
        )
        .await?;
        if let Some(activity) = existing.into_iter().next() {
            return Ok((true, activity));
        }
    }

    let mut sql = Sql::default();
    let (album, user) = (sql.param(dto.album_id), sql.param(auth.user.id));
    let asset = dto.asset_id.map(|asset| format!("{}::uuid", sql.param(asset))).unwrap_or_else(|| "null".into());
    let comment = match (&dto.comment, like) {
        (Some(comment), false) => sql.param(comment),
        _ => "null".into(),
    };
    sql.push(&format!(
        r#"with inserted as (
          insert into activity ("albumId", "userId", "assetId", "isLiked", comment)
          values ({album}::uuid, {user}::uuid, {asset}, {like}, {comment}) returning *
        )
        select row_to_json(t)::text from (select {} from inserted as activity inner join "user" on "user".id = activity."userId") as t"#,
        ACTIVITY
    ));
    let text = sql.text(db).await?.ok_or_else(|| ApiError::internal("activity not created"))?;
    Ok((false, with_avatar_color(serde_json::from_str(&text)?)))
}

/// `delete`.
pub async fn delete(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<()> {
    access::require(db, auth, Permission::ActivityDelete, &[id]).await?;
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(r#"delete from activity where id = {id}::uuid returning id"#));
    sql.uuids_column(db).await?;
    Ok(())
}
