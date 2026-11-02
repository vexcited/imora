//! gallery's `requireAccess`: every requested id must be granted, otherwise the
//! request fails with `Not found or no <permission> access`.

use std::collections::HashSet;

use uuid::Uuid;

use crate::{
    auth::{AuthContext, AuthSharedLink},
    db::raw::Sql,
    error::{ApiError, ApiResult},
};

#[derive(Debug, Clone, Copy)]
pub enum Permission {
    AssetRead,
    AssetView,
    AssetUpdate,
    AssetDelete,
    AssetDownload,
    AssetShare,
    AlbumRead,
    AlbumUpdate,
    AlbumDelete,
    AlbumShare,
    AlbumDownload,
    AlbumAssetCreate,
    AlbumAssetDelete,
    ActivityCreate,
    ActivityDelete,
    StackRead,
    AssetCopy,
    AssetEditCreate,
    AssetEditDelete,
    AssetFileRead,
    AssetFileDelete,
    AssetFileDownload,
    DuplicateDelete,
    TagAsset,
    StackUpdate,
    StackDelete,
    TimelineRead,
    TimelineDownload,
    ArchiveRead,
    SharedSpaceRead,
    PersonRead,
    PersonCreate,
    PersonUpdate,
    PersonDelete,
    PersonMerge,
    FaceDelete,
    ClusterGroupRead,
    ClusterGroupLeave,
    ClusterGroupAdmin,
    ClusterGroupRequestCreate,
    ClusterGroupRequestRead,
    ClusterGroupRequestDelete,
    MemoryRead,
    MemoryUpdate,
    MemoryDelete,
    NotificationRead,
    NotificationUpdate,
    NotificationDelete,
}

impl Permission {
    fn name(self) -> &'static str {
        match self {
            Self::AssetRead => "asset.read",
            Self::AssetView => "asset.view",
            Self::AssetUpdate => "asset.update",
            Self::AssetDelete => "asset.delete",
            Self::AssetDownload => "asset.download",
            Self::AssetShare => "asset.share",
            Self::AlbumRead => "album.read",
            Self::AlbumUpdate => "album.update",
            Self::AlbumDelete => "album.delete",
            Self::AlbumShare => "album.share",
            Self::AlbumDownload => "album.download",
            Self::AlbumAssetCreate => "albumAsset.create",
            Self::AlbumAssetDelete => "albumAsset.delete",
            Self::ActivityCreate => "activity.create",
            Self::ActivityDelete => "activity.delete",
            Self::StackRead => "stack.read",
            Self::AssetCopy => "asset.copy",
            Self::AssetEditCreate => "asset.edit.create",
            Self::AssetEditDelete => "asset.edit.delete",
            Self::AssetFileRead => "assetFile.read",
            Self::AssetFileDelete => "assetFile.delete",
            Self::AssetFileDownload => "assetFile.download",
            Self::DuplicateDelete => "duplicate.delete",
            Self::TagAsset => "tag.asset",
            Self::StackUpdate => "stack.update",
            Self::StackDelete => "stack.delete",
            Self::TimelineRead => "timeline.read",
            Self::TimelineDownload => "timeline.download",
            Self::ArchiveRead => "archive.read",
            Self::SharedSpaceRead => "sharedSpace.read",
            Self::PersonRead => "person.read",
            Self::PersonCreate => "person.create",
            Self::PersonUpdate => "person.update",
            Self::PersonDelete => "person.delete",
            Self::PersonMerge => "person.merge",
            Self::FaceDelete => "face.delete",
            Self::ClusterGroupRead => "clusterGroup.read",
            Self::ClusterGroupLeave => "clusterGroup.leave",
            Self::ClusterGroupAdmin => "clusterGroup.admin",
            Self::ClusterGroupRequestCreate => "clusterGroupRequest.create",
            Self::ClusterGroupRequestRead => "clusterGroupRequest.read",
            Self::ClusterGroupRequestDelete => "clusterGroupRequest.delete",
            Self::MemoryRead => "memory.read",
            Self::MemoryUpdate => "memory.update",
            Self::MemoryDelete => "memory.delete",
            Self::NotificationRead => "notification.read",
            Self::NotificationUpdate => "notification.update",
            Self::NotificationDelete => "notification.delete",
        }
    }
}

pub async fn require(
    db: &mut crate::db::Db,
    auth: &AuthContext,
    permission: Permission,
    ids: &[Uuid],
) -> ApiResult<()> {
    let requested: HashSet<Uuid> = ids.iter().copied().collect();
    let granted = check(db, auth, permission, &requested).await?;
    if requested.is_subset(&granted) && granted.is_subset(&requested) {
        Ok(())
    } else {
        Err(ApiError::bad_request(format!("Not found or no {} access", permission.name())))
    }
}

/// the subset of `ids` the caller may act on, gallery's `checkAccess`.
pub async fn check(
    db: &mut crate::db::Db,
    auth: &AuthContext,
    permission: Permission,
    ids: &HashSet<Uuid>,
) -> ApiResult<HashSet<Uuid>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    if let Some(link) = &auth.shared_link {
        return shared_link(db, link, permission, ids).await;
    }
    let user = auth.user.id;

    Ok(match permission {
        Permission::AssetRead | Permission::AssetView | Permission::AssetDownload => {
            let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
            let mut granted = asset_owner(db, user, ids, elevated).await?;
            let rest = ids.difference(&granted).copied().collect();
            granted.extend(asset_album(db, user, rest).await?);
            let rest = ids.difference(&granted).copied().collect();
            granted.extend(asset_partner(db, user, rest).await?);
            let rest = ids.difference(&granted).copied().collect();
            granted.extend(asset_space(db, user, rest).await?);
            granted
        }
        Permission::AssetUpdate => {
            let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
            let mut granted = asset_owner(db, user, ids, elevated).await?;
            let rest = ids.difference(&granted).copied().collect();
            granted.extend(asset_space_editor(db, user, rest).await?);
            granted
        }
        Permission::AssetDelete => {
            let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
            asset_owner(db, user, ids, elevated).await?
        }
        Permission::PersonRead => {
            let mut granted = person_owner(db, user, ids).await?;
            let rest: HashSet<Uuid> = ids.difference(&granted).copied().collect();
            granted.extend(person_space(db, user, &rest, false).await?);
            granted
        }
        Permission::PersonUpdate | Permission::PersonDelete | Permission::PersonMerge => {
            person_owner(db, user, ids).await?
        }
        Permission::PersonCreate | Permission::FaceDelete => face_owner(db, user, ids).await?,
        Permission::ClusterGroupAdmin | Permission::ClusterGroupLeave | Permission::ClusterGroupRequestCreate => {
            cluster_group_member(db, user, ids).await?
        }
        Permission::ClusterGroupRead => {
            let mut granted = cluster_group_member(db, user, ids).await?;
            let rest: HashSet<Uuid> = ids.difference(&granted).copied().collect();
            granted.extend(cluster_group_invited(db, user, &rest).await?);
            granted
        }
        Permission::ClusterGroupRequestRead => cluster_group_request(db, user, ids, false).await?,
        Permission::ClusterGroupRequestDelete => {
            let mut granted = cluster_group_request(db, user, ids, false).await?;
            let rest: HashSet<Uuid> = ids.difference(&granted).copied().collect();
            granted.extend(cluster_group_request(db, user, &rest, true).await?);
            granted
        }
        Permission::AssetFileRead | Permission::AssetFileDelete | Permission::AssetFileDownload => {
            let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
            let mut sql = Sql::default();
            let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
            let locked = if elevated { "" } else { r#" and "asset"."visibility" != 'locked'"# };
            sql.push(&format!(
                r#"select "asset_file"."id" from "asset_file" inner join "asset" on "asset"."id" = "asset_file"."assetId" where "asset"."ownerId" = {user}::uuid and "asset_file"."id" = any({ids}){locked}"#
            ));
            sql.uuids_column(db).await?.into_iter().collect()
        }
        Permission::AssetCopy | Permission::AssetEditCreate | Permission::AssetEditDelete => {
            let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
            asset_owner(db, user, ids, elevated).await?
        }
        Permission::DuplicateDelete => {
            let mut sql = Sql::default();
            let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
            sql.push(&format!(
                r#"select "asset"."duplicateId" from "asset" where "asset"."duplicateId" = any({ids}) and "asset"."ownerId" = {user}::uuid and "asset"."deletedAt" is null"#
            ));
            sql.uuids_column(db).await?.into_iter().collect()
        }
        Permission::TagAsset => {
            let mut sql = Sql::default();
            let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
            sql.push(&format!(
                r#"select "tag"."id" from "tag" where "tag"."id" = any({ids}) and "tag"."userId" = {user}::uuid"#
            ));
            sql.uuids_column(db).await?.into_iter().collect()
        }
        Permission::StackRead | Permission::StackUpdate | Permission::StackDelete => {
            let mut sql = Sql::default();
            let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
            sql.push(&format!(r#"select "stack"."id" from "stack" where "stack"."id" = any({ids}) and "stack"."ownerId" = {user}::uuid"#));
            sql.uuids_column(db).await?.into_iter().collect()
        }
        Permission::AssetShare => {
            let mut granted = asset_owner(db, user, ids, false).await?;
            let rest = ids.difference(&granted).copied().collect();
            granted.extend(asset_album(db, user, rest).await?);
            let rest = ids.difference(&granted).copied().collect();
            granted.extend(asset_partner(db, user, rest).await?);
            granted
        }
        Permission::AlbumRead
        | Permission::AlbumDownload
        | Permission::AlbumAssetCreate
        | Permission::AlbumAssetDelete => {
            let read = matches!(permission, Permission::AlbumRead | Permission::AlbumDownload);
            let roles: &[&str] = if read { &["editor", "viewer"] } else { &["editor"] };
            let mut granted = album_owner(db, user, ids).await?;
            let rest: HashSet<Uuid> = ids.difference(&granted).copied().collect();
            granted.extend(album_shared(db, user, &rest, roles).await?);
            let rest: HashSet<Uuid> = ids.difference(&granted).copied().collect();
            let editors = !read;
            granted.extend(album_space_linked(db, user, &rest, editors).await?);
            granted
        }
        Permission::AlbumUpdate | Permission::AlbumShare => {
            let mut granted = album_owner(db, user, ids).await?;
            let rest: HashSet<Uuid> = ids.difference(&granted).copied().collect();
            granted.extend(album_shared(db, user, &rest, &["editor"]).await?);
            granted
        }
        Permission::AlbumDelete => album_owner(db, user, ids).await?,
        Permission::MemoryRead | Permission::MemoryUpdate | Permission::MemoryDelete => {
            memory_owner(db, user, ids).await?
        }
        Permission::NotificationRead | Permission::NotificationUpdate | Permission::NotificationDelete => {
            notification_owner(db, user, ids).await?
        }
        Permission::ActivityCreate => {
            let mut sql = Sql::default();
            let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
            sql.push(&format!(
                r#"select album.id from album
                inner join album_user as "albumUsers" on "albumUsers"."albumId" = album.id
                inner join "user" on "user".id = "albumUsers"."userId" and "user"."deletedAt" is null
                where album.id = any({ids}) and album."isActivityEnabled" = true and "user".id = {user}::uuid
                  and album."deletedAt" is null"#
            ));
            sql.uuids_column(db).await?.into_iter().collect()
        }
        Permission::ActivityDelete => {
            let mut sql = Sql::default();
            let (targets, user) = (sql.uuids(&list(ids)), sql.param(user));
            sql.push(&format!(
                r#"select activity.id from activity where activity.id = any({targets}) and activity."userId" = {user}::uuid
                union
                select activity.id from activity
                inner join album on activity."albumId" = album.id and album."deletedAt" is null
                inner join album_user on album.id = album_user."albumId" and album_user.role = 'owner'
                  and album_user."userId" = {user}::uuid
                where activity.id = any({targets})"#
            ));
            sql.uuids_column(db).await?.into_iter().collect()
        }
        Permission::TimelineRead => {
            let mut granted: HashSet<Uuid> = ids.iter().copied().filter(|id| *id == user).collect();
            let rest: Vec<Uuid> = ids.difference(&granted).copied().collect();
            granted.extend(partner_timeline(db, user, &rest).await?);
            granted
        }
        Permission::ArchiveRead | Permission::TimelineDownload => {
            ids.iter().copied().filter(|id| *id == user).collect()
        }
        Permission::SharedSpaceRead => {
            let mut sql = Sql::default();
            let (list, user) = (sql.uuids(&ids.iter().copied().collect::<Vec<_>>()), sql.param(user));
            sql.push(&format!(
                r#"select "spaceId" from shared_space_member where "spaceId" = any({list}) and "userId" = {user}::uuid"#
            ));
            sql.uuids_column(db).await?.into_iter().collect()
        }
    })
}

/// `checkSharedLinkAccess`: a link reaches its own assets or its album, and nothing else.
async fn shared_link(
    db: &mut crate::db::Db,
    link: &AuthSharedLink,
    permission: Permission,
    ids: &HashSet<Uuid>,
) -> ApiResult<HashSet<Uuid>> {
    Ok(match permission {
        Permission::AssetRead | Permission::AssetView => shared_link_assets(db, link.id, ids).await?,
        Permission::AssetDownload if link.allow_download => shared_link_assets(db, link.id, ids).await?,
        Permission::AlbumRead => shared_link_album(db, link.id, ids).await?,
        Permission::AlbumDownload if link.allow_download => shared_link_album(db, link.id, ids).await?,
        Permission::AlbumAssetCreate if link.allow_upload => shared_link_album(db, link.id, ids).await?,
        _ => HashSet::new(),
    })
}

/// an asset of a link is servable when the creator owns it or the space tether still holds.
pub const SHARED_LINK_ASSET_SERVABLE: &str = r#"(
    "asset"."ownerId" = "shared_link"."userId"
    or (
      "shared_link_space"."spaceId" is not null
      and exists (select 1 as "exists" from "shared_space_member"
        where "shared_space_member"."spaceId" = "shared_link_space"."spaceId" and "shared_space_member"."userId" = "shared_link"."userId"
          and "shared_space_member"."role" in ('owner', 'editor'))
      and "asset"."visibility" in ('archive', 'timeline')
      and (
        exists (select 1 as "exists" from "shared_space_asset"
          where "shared_space_asset"."assetId" = "asset"."id" and "shared_space_asset"."spaceId" = "shared_link_space"."spaceId")
        or exists (select 1 as "exists" from "shared_space_library"
          where "shared_space_library"."libraryId" = "asset"."libraryId" and "shared_space_library"."spaceId" = "shared_link_space"."spaceId")
        or (
          exists (select 1 as "exists" from "shared_space_album"
            inner join "album_asset" on "album_asset"."albumId" = "shared_space_album"."albumId"
            inner join "album" on "album"."id" = "shared_space_album"."albumId" and "album"."deletedAt" is null
            where "album_asset"."assetId" = "asset"."id" and "shared_space_album"."spaceId" = "shared_link_space"."spaceId")
          or exists (select 1 as "exists" from "shared_space_album"
            inner join "album_space_asset" on "album_space_asset"."albumId" = "shared_space_album"."albumId"
              and "album_space_asset"."spaceId" = "shared_space_album"."spaceId"
            inner join "album" on "album"."id" = "shared_space_album"."albumId" and "album"."deletedAt" is null
            where "album_space_asset"."assetId" = "asset"."id" and "shared_space_album"."spaceId" = "shared_link_space"."spaceId")
        )
      )
    )
  )"#;

async fn shared_link_assets(db: &mut crate::db::Db, link: Uuid, ids: &HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    let mut sql = Sql::default();
    let (link, targets) = (sql.param(link), sql.uuids(&list(ids)));
    sql.push(&format!(
        r#"select "asset"."id", "asset"."livePhotoVideoId", "albumAssets"."id", "albumAssets"."livePhotoVideoId",
          "contributedAssets"."id", "contributedAssets"."livePhotoVideoId"
        from "shared_link"
        left join "shared_link_space" on "shared_link_space"."sharedLinkId" = "shared_link"."id"
        left join "album" on "album"."id" = "shared_link"."albumId" and "album"."deletedAt" is null
        left join "shared_link_asset" on "shared_link_asset"."sharedLinkId" = "shared_link"."id"
        left join "asset" on "asset"."id" = "shared_link_asset"."assetId" and "asset"."deletedAt" is null
          and {SHARED_LINK_ASSET_SERVABLE}
        left join "album_asset" on "album_asset"."albumId" = "album"."id"
        left join "asset" as "albumAssets" on "albumAssets"."id" = "album_asset"."assetId" and "albumAssets"."deletedAt" is null
        left join "album_space_asset" on "album_space_asset"."albumId" = "album"."id"
          and "album_space_asset"."spaceId" = "shared_link_space"."spaceId"
          and exists (select 1 as "exists" from "shared_space_album"
            where "shared_space_album"."albumId" = "album_space_asset"."albumId" and "shared_space_album"."spaceId" = "album_space_asset"."spaceId")
          and exists (select 1 as "exists" from "shared_space_member"
            where "shared_space_member"."spaceId" = "shared_link_space"."spaceId" and "shared_space_member"."userId" = "shared_link"."userId"
              and "shared_space_member"."role" in ('owner', 'editor'))
        left join "asset" as "contributedAssets" on "contributedAssets"."id" = "album_space_asset"."assetId"
          and "contributedAssets"."deletedAt" is null and "contributedAssets"."visibility" in ('archive', 'timeline')
        where "shared_link"."id" = {link}::uuid
          and array["asset"."id", "asset"."livePhotoVideoId", "albumAssets"."id", "albumAssets"."livePhotoVideoId",
            "contributedAssets"."id", "contributedAssets"."livePhotoVideoId"] && {targets}"#
    ));
    granted_with_live_videos(db, sql, ids).await
}

async fn shared_link_album(db: &mut crate::db::Db, link: Uuid, ids: &HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    let mut sql = Sql::default();
    let (link, targets) = (sql.param(link), sql.uuids(&list(ids)));
    sql.push(&format!(r#"select "albumId" from shared_link where id = {link}::uuid and "albumId" = any({targets})"#));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

fn list(ids: &HashSet<Uuid>) -> Vec<Uuid> {
    ids.iter().copied().collect()
}

pub async fn asset_owner(
    db: &mut crate::db::Db,
    user: Uuid,
    ids: &HashSet<Uuid>,
    elevated: bool,
) -> ApiResult<HashSet<Uuid>> {
    let mut sql = Sql::default();
    let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
    let locked = if elevated { "" } else { r#" and visibility != 'locked'"# };
    sql.push(&format!(r#"select id from asset where id = any({ids}) and "ownerId" = {user}::uuid{locked}"#));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

/// the album, partner and space checks also grant the video of a live photo.
async fn granted_with_live_videos(db: &mut crate::db::Db, sql: Sql, ids: &HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    let mut granted = HashSet::new();
    for row in sql.text_rows(db).await? {
        for id in row.into_iter().flatten().filter_map(|id| id.parse().ok()) {
            if ids.contains(&id) {
                granted.insert(id);
            }
        }
    }
    Ok(granted)
}

async fn asset_album(db: &mut crate::db::Db, user: Uuid, ids: HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    {
        if ids.is_empty() {
            return Ok(HashSet::new());
        }
        let mut sql = Sql::default();
        let (targets, user) = (sql.uuids(&list(&ids)), sql.param(user));
        sql.push(&format!(
            r#"select asset.id, asset."livePhotoVideoId" from album
            inner join album_asset on album.id = album_asset."albumId"
            inner join asset on asset.id = album_asset."assetId" and asset."deletedAt" is null
            left join album_user on album_user."albumId" = album.id
            left join "user" on "user".id = album_user."userId" and "user"."deletedAt" is null
            where (asset.id = any({targets}) or asset."livePhotoVideoId" = any({targets}))
              and "user".id = {user}::uuid and album."deletedAt" is null"#
        ));
        granted_with_live_videos(db, sql, &ids).await
    }
}

async fn asset_partner(db: &mut crate::db::Db, user: Uuid, ids: HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    {
        if ids.is_empty() {
            return Ok(HashSet::new());
        }
        let mut sql = Sql::default();
        let (user, targets) = (sql.param(user), sql.uuids(&list(&ids)));
        sql.push(&format!(
            r#"select asset.id from partner
            inner join "user" as "sharedBy" on "sharedBy".id = partner."sharedById" and "sharedBy"."deletedAt" is null
            inner join asset on asset."ownerId" = "sharedBy".id and asset."deletedAt" is null
            where partner."sharedWithId" = {user}::uuid
              and (asset.visibility = 'timeline' or asset.visibility = 'hidden')
              and asset.id = any({targets})"#
        ));
        Ok(sql.uuids_column(db).await?.into_iter().collect())
    }
}

async fn asset_space(db: &mut crate::db::Db, user: Uuid, ids: HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    {
        if ids.is_empty() {
            return Ok(HashSet::new());
        }
        let mut sql = Sql::default();
        let (user, targets) = (sql.param(user), sql.uuids(&list(&ids)));
        let filter = format!(
            r#""shared_space_member"."userId" = {user}::uuid and asset.visibility in ('archive', 'timeline')
              and (asset.id = any({targets}) or asset."livePhotoVideoId" = any({targets}))"#
        );
        sql.push(&format!(
            r#"select id, "livePhotoVideoId" from (
              select asset.id, asset."livePhotoVideoId" from shared_space_asset
              inner join shared_space_member on shared_space_member."spaceId" = shared_space_asset."spaceId"
              inner join asset on asset.id = shared_space_asset."assetId" and asset."deletedAt" is null
              where {filter}
              union
              select asset.id, asset."livePhotoVideoId" from shared_space_library
              inner join shared_space_member on shared_space_member."spaceId" = shared_space_library."spaceId"
              inner join asset on asset."libraryId" = shared_space_library."libraryId" and asset."deletedAt" is null and asset."isOffline" = false
              where {filter}
              union
              select asset.id, asset."livePhotoVideoId" from shared_space_album
              inner join album on album.id = shared_space_album."albumId" and album."deletedAt" is null
              inner join shared_space_member on shared_space_member."spaceId" = shared_space_album."spaceId"
              inner join album_asset on album_asset."albumId" = shared_space_album."albumId"
              inner join asset on asset.id = album_asset."assetId" and asset."deletedAt" is null and asset."isOffline" = false
              where {filter}
              union
              select asset.id, asset."livePhotoVideoId" from shared_space_album
              inner join album on album.id = shared_space_album."albumId" and album."deletedAt" is null
              inner join shared_space_member on shared_space_member."spaceId" = shared_space_album."spaceId"
              inner join album_space_asset on album_space_asset."albumId" = shared_space_album."albumId"
                and album_space_asset."spaceId" = shared_space_album."spaceId"
              inner join asset on asset.id = album_space_asset."assetId" and asset."deletedAt" is null and asset."isOffline" = false
              where {filter}
            ) as combined"#
        ));
        granted_with_live_videos(db, sql, &ids).await
    }
}

/// assets of spaces the user edits, `checkSpaceEditAccess`.
async fn asset_space_editor(db: &mut crate::db::Db, user: Uuid, ids: HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut sql = Sql::default();
    let (user, targets) = (sql.param(user), sql.uuids(&list(&ids)));
    let filter = format!(
        r#""shared_space_member"."userId" = {user}::uuid and "asset"."visibility" in ('archive', 'timeline')
          and ("asset"."id" = any({targets}) or "asset"."livePhotoVideoId" = any({targets}))
          and "shared_space_member"."role" in ('owner', 'editor')"#
    );
    sql.push(&format!(
        r#"select "combined"."id", "combined"."livePhotoVideoId" from (
          select "asset"."id", "asset"."livePhotoVideoId" from "shared_space_asset"
          inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_asset"."spaceId"
          inner join "asset" on "asset"."id" = "shared_space_asset"."assetId" and "asset"."deletedAt" is null
          where {filter}
          union
          select "asset"."id", "asset"."livePhotoVideoId" from "shared_space_library"
          inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_library"."spaceId"
          inner join "asset" on "asset"."libraryId" = "shared_space_library"."libraryId" and "asset"."deletedAt" is null
            and "asset"."isOffline" = false
          where {filter}
        ) as "combined""#
    ));
    granted_with_live_videos(db, sql, &ids).await
}

async fn memory_owner(db: &mut crate::db::Db, user: Uuid, ids: &HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    let mut sql = Sql::default();
    let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
    sql.push(&format!(
        r#"select "memory"."id" from "memory" where "memory"."id" = any({ids}) and "memory"."ownerId" = {user}::uuid
          and "memory"."deletedAt" is null"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

/// `notification.checkOwnerAccess`, deleted notifications included.
async fn notification_owner(db: &mut crate::db::Db, user: Uuid, ids: &HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    let mut sql = Sql::default();
    let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
    sql.push(&format!(
        r#"select "notification"."id" from "notification" where "notification"."id" = any({ids}) and "notification"."userId" = {user}::uuid"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

async fn album_owner(db: &mut crate::db::Db, user: Uuid, ids: &HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    let mut sql = Sql::default();
    let (user, ids) = (sql.param(user), sql.uuids(&list(ids)));
    sql.push(&format!(
        r#"select album.id from album
        inner join album_user on album.id = album_user."albumId" and album_user.role = 'owner' and album_user."userId" = {user}::uuid
        where album.id = any({ids}) and album."deletedAt" is null"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

async fn album_shared(
    db: &mut crate::db::Db,
    user: Uuid,
    ids: &HashSet<Uuid>,
    roles: &[&str],
) -> ApiResult<HashSet<Uuid>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut sql = Sql::default();
    let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
    let roles = sql.param(format!("{{{}}}", roles.join(",")));
    sql.push(&format!(
        r#"select album.id from album
        inner join album_user on album_user."albumId" = album.id
        inner join "user" on "user".id = album_user."userId" and "user"."deletedAt" is null
        where album.id = any({ids}) and album."deletedAt" is null and "user".id = {user}::uuid
          and album_user.role::text = any({roles}::text[])"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

/// albums linked into a space the user is a member of, editors and owners only when `editors` is set.
async fn album_space_linked(
    db: &mut crate::db::Db,
    user: Uuid,
    ids: &HashSet<Uuid>,
    editors: bool,
) -> ApiResult<HashSet<Uuid>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut sql = Sql::default();
    let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
    sql.push(&format!(
        r#"select distinct album.id from album
        inner join shared_space_album on shared_space_album."albumId" = album.id
        inner join shared_space_member on shared_space_member."spaceId" = shared_space_album."spaceId"
        where album.id = any({ids}) and album."deletedAt" is null and shared_space_member."userId" = {user}::uuid{role}"#,
        role = if editors { r#" and shared_space_member.role in ('owner', 'editor')"# } else { "" }
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

async fn partner_timeline(db: &mut crate::db::Db, user: Uuid, ids: &[Uuid]) -> ApiResult<HashSet<Uuid>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut sql = Sql::default();
    let (ids, user) = (sql.uuids(ids), sql.param(user));
    sql.push(&format!(
        r#"select "sharedById" from partner where "sharedById" = any({ids}) and "sharedWithId" = {user}::uuid"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

/// `person.checkOwnerAccess`.
pub async fn person_owner(db: &mut crate::db::Db, user: Uuid, ids: &HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut sql = Sql::default();
    let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
    sql.push(&format!(
        r#"select "person"."personGroupId" from "person" where "person"."personGroupId" = any({ids}) and "person"."ownerId" = {user}::uuid"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

/// the `person_user` roles that grant a permission on another owner's person, upstream's `PERSON_*_ROLES`.
fn person_roles(permission: Permission) -> &'static [&'static str] {
    match permission {
        Permission::PersonRead => &["read", "write", "admin"],
        Permission::PersonUpdate => &["write", "admin"],
        Permission::PersonDelete | Permission::PersonMerge => &["admin"],
        _ => &[],
    }
}

/// upstream's `checkPersonAccess`: the `(personGroupId, ownerId)` people the user may act on, their own or one
/// another owner shared with them in a role that grants the permission. sharing a person never grants its photos.
pub async fn check_person(
    db: &mut crate::db::Db,
    user: Uuid,
    permission: Permission,
    people: &[(Uuid, Uuid)],
) -> ApiResult<HashSet<(Uuid, Uuid)>> {
    let roles = person_roles(permission);
    if people.is_empty() || roles.is_empty() {
        return Ok(HashSet::new());
    }
    let groups: Vec<Uuid> = people.iter().map(|(group, _)| *group).collect();
    let owners: Vec<Uuid> = people.iter().map(|(_, owner)| *owner).collect();
    let mut sql = Sql::default();
    let (groups, owners, user, roles) =
        (sql.uuids(&groups), sql.uuids(&owners), sql.param(user), sql.param(format!("{{{}}}", roles.join(","))));
    sql.push(&format!(
        r#"select json_build_object('group', "people"."personGroupId", 'owner', "people"."ownerId")::text
        from unnest({groups}, {owners}) as "people"("personGroupId", "ownerId")
        where exists (select from "person" where "person"."personGroupId" = "people"."personGroupId"
            and "person"."ownerId" = "people"."ownerId" and "person"."ownerId" = {user}::uuid)
          or exists (select from "person_user" where "person_user"."personGroupId" = "people"."personGroupId"
            and "person_user"."sharedById" = "people"."ownerId" and "person_user"."sharedWithId" = {user}::uuid
            and "person_user"."role" = any({roles}::person_user_role_enum[]))"#
    ));
    Ok(sql
        .json_rows(db)
        .await?
        .iter()
        .filter_map(|row| Some((row["group"].as_str()?.parse().ok()?, row["owner"].as_str()?.parse().ok()?)))
        .collect())
}

/// upstream's `requirePersonAccess`.
pub async fn require_person(
    db: &mut crate::db::Db,
    auth: &AuthContext,
    permission: Permission,
    people: &[(Uuid, Uuid)],
) -> ApiResult<()> {
    let requested: HashSet<(Uuid, Uuid)> = people.iter().copied().collect();
    let granted = check_person(db, auth.user.id, permission, people).await?;
    if requested == granted {
        Ok(())
    } else {
        Err(ApiError::bad_request(format!("Not found or no {} access", permission.name())))
    }
}

/// `clusterGroup.checkOwnerAccess`: the user's own cluster group.
async fn cluster_group_member(db: &mut crate::db::Db, user: Uuid, ids: &HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    let mut sql = Sql::default();
    let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
    sql.push(&format!(
        r#"select "user"."clusterGroupId" from "user" where "user"."clusterGroupId" = any({ids}) and "user"."id" = {user}::uuid"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

/// `clusterGroup.checkInviteAccess`: cluster groups that invited the user.
async fn cluster_group_invited(db: &mut crate::db::Db, user: Uuid, ids: &HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut sql = Sql::default();
    let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
    sql.push(&format!(
        r#"select "cluster_group_request"."clusterGroupId" from "cluster_group_request"
        where "cluster_group_request"."clusterGroupId" = any({ids}) and "cluster_group_request"."userId" = {user}::uuid"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

/// `clusterGroupRequest.checkOwnerAccess`, requests for the user, or with `group` `checkGroupAccess`, requests
/// the user's own cluster group sent.
async fn cluster_group_request(
    db: &mut crate::db::Db,
    user: Uuid,
    ids: &HashSet<Uuid>,
    group: bool,
) -> ApiResult<HashSet<Uuid>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut sql = Sql::default();
    let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
    let filter = if group {
        format!(
            r#""cluster_group_request"."clusterGroupId" = (select "user"."clusterGroupId" from "user" where "user"."id" = {user}::uuid)"#
        )
    } else {
        format!(r#""cluster_group_request"."userId" = {user}::uuid"#)
    };
    sql.push(&format!(
        r#"select "cluster_group_request"."id" from "cluster_group_request" where "cluster_group_request"."id" = any({ids}) and {filter}"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

/// `person.checkSharedSpaceAccess`, or `checkSharedSpaceEditAccess` for owners and editors.
pub async fn person_space(
    db: &mut crate::db::Db,
    user: Uuid,
    ids: &HashSet<Uuid>,
    edit: bool,
) -> ApiResult<HashSet<Uuid>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut sql = Sql::default();
    let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
    let role = if edit { r#" and "shared_space_member"."role" in ('owner', 'editor')"# } else { "" };
    sql.push(&format!(
        r#"select "person"."personGroupId" from "person" where "person"."personGroupId" = any({ids}) and exists (
          select from "asset_face"
          inner join "asset" on "asset"."id" = "asset_face"."assetId" and "asset"."deletedAt" is null
            and "asset"."visibility" in ('archive', 'timeline')
          where "asset_face"."personGroupId" = "person"."personGroupId" and "asset_face"."deletedAt" is null
            and "asset_face"."isVisible" is true
            and (
              exists (select 1 as "exists" from "shared_space_asset"
                inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_asset"."spaceId"
                where "shared_space_member"."userId" = {user}::uuid{role} and "shared_space_asset"."assetId" = "asset"."id")
              or exists (select 1 as "exists" from "shared_space_library"
                inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_library"."spaceId"
                where "shared_space_member"."userId" = {user}::uuid{role} and "shared_space_library"."libraryId" = "asset"."libraryId")
              or (
                exists (select 1 as "exists" from "shared_space_album"
                  inner join "album_asset" on "album_asset"."albumId" = "shared_space_album"."albumId"
                  inner join "album" on "album"."id" = "shared_space_album"."albumId" and "album"."deletedAt" is null
                  inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_album"."spaceId"
                  where "shared_space_member"."userId" = {user}::uuid{role} and "album_asset"."assetId" = "asset"."id")
                or exists (select 1 as "exists" from "shared_space_album"
                  inner join "album_space_asset" on "album_space_asset"."albumId" = "shared_space_album"."albumId"
                    and "album_space_asset"."spaceId" = "shared_space_album"."spaceId"
                  inner join "album" on "album"."id" = "shared_space_album"."albumId" and "album"."deletedAt" is null
                  inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_album"."spaceId"
                  where "shared_space_member"."userId" = {user}::uuid{role} and "album_space_asset"."assetId" = "asset"."id")
              )
            )
        )"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}

/// `person.checkUnlockedThumbnailAccess`: the representative face of the owner's person is not in the locked
/// folder.
pub async fn person_unlocked_thumbnail(db: &mut crate::db::Db, owner: Uuid, id: Uuid) -> ApiResult<bool> {
    let mut sql = Sql::default();
    let (owner, id) = (sql.param(owner), sql.param(id));
    sql.push(&format!(
        r#"select "person"."personGroupId" from "person"
        left join "asset_face" on "asset_face"."id" = "person"."faceAssetId"
        left join "asset" on "asset"."id" = "asset_face"."assetId"
        where "person"."personGroupId" = {id}::uuid and "person"."ownerId" = {owner}::uuid
          and ("asset"."visibility" is null or "asset"."visibility" != 'locked')"#
    ));
    Ok(!sql.uuids_column(db).await?.is_empty())
}

/// `person.checkFaceOwnerAccess`: faces on the user's own live assets.
async fn face_owner(db: &mut crate::db::Db, user: Uuid, ids: &HashSet<Uuid>) -> ApiResult<HashSet<Uuid>> {
    let mut sql = Sql::default();
    let (ids, user) = (sql.uuids(&list(ids)), sql.param(user));
    sql.push(&format!(
        r#"select "asset_face"."id" from "asset_face"
        left join "asset" on "asset"."id" = "asset_face"."assetId" and "asset"."deletedAt" is null
        where "asset_face"."id" = any({ids}) and "asset"."ownerId" = {user}::uuid"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().collect())
}
