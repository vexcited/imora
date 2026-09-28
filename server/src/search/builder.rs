//! `searchAssetBuilderLegacy`, gallery's flat search filters over `asset`, written as the sql
//! kysely emits so the planner orders ties the same way. imora never has timeline spaces here,
//! callers with one are refused before a query is built.

use uuid::Uuid;

use crate::db::raw::Sql;

/// the visibility modes the builder understands.
#[derive(Clone, Debug, PartialEq)]
pub enum Visibility {
    NotLocked,
    Exact(String),
    /// `timeline-or-archive`, what `withDefaultVisibility` admits.
    TimelineOrArchive,
}

/// `AssetSearchBuilderOptions`, outer options mean presence where gallery tells `undefined` apart.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub visibility: Option<Visibility>,
    pub force_empty: bool,
    pub album_ids: Vec<Uuid>,
    /// `albumAccessIsBoundary`, album access alone scopes an album query.
    pub album_access_is_boundary: bool,
    pub user_ids: Option<Vec<Uuid>>,
    pub person_ids: Vec<Uuid>,
    pub identity_ids: Vec<Uuid>,
    pub tag_ids: Option<Option<Vec<Uuid>>>,
    pub created_before: Option<String>,
    pub created_after: Option<String>,
    pub updated_before: Option<String>,
    pub updated_after: Option<String>,
    pub trashed_before: Option<String>,
    pub trashed_after: Option<String>,
    pub taken_before: Option<String>,
    pub taken_after: Option<String>,
    pub city: Option<Option<String>>,
    pub state: Option<Option<String>>,
    pub country: Option<Option<String>>,
    pub make: Option<Option<String>>,
    pub model: Option<Option<String>>,
    pub lens_model: Option<Option<String>>,
    pub owner_id: Option<Uuid>,
    pub rating: Option<Option<i64>>,
    pub rating_is_minimum: bool,
    pub checksum: Option<Vec<u8>>,
    pub id: Option<Uuid>,
    pub library_id: Option<Uuid>,
    pub encoded_video_path: Option<String>,
    pub original_path: Option<String>,
    pub original_file_name: Option<String>,
    pub description: Option<String>,
    pub ocr: Option<String>,
    pub asset_type: Option<String>,
    pub is_favorite: Option<bool>,
    pub is_offline: Option<bool>,
    pub is_encoded: Option<bool>,
    pub is_motion: Option<bool>,
    pub is_not_in_album: bool,
    pub is_in_album: bool,
    pub with_stacked: Option<bool>,
    pub with_exif: bool,
    pub with_people: bool,
    pub with_deleted: bool,
    pub viewing_user_id: Option<Uuid>,
}

/// the pieces of the query, the caller adds its own selections and ordering.
#[derive(Default)]
pub struct Built {
    /// selections the builder adds before the caller's columns.
    pub selects: Vec<String>,
    pub joins: Vec<String>,
    pub conditions: Vec<String>,
}

impl Built {
    /// kysely's `DeduplicateJoinsPlugin` drops a join already made.
    pub fn join(&mut self, join: String) {
        if !self.joins.contains(&join) {
            self.joins.push(join);
        }
    }

    pub fn sql_tail(&self) -> String {
        let mut text = String::from(r#"from "asset""#);
        for join in &self.joins {
            text.push(' ');
            text.push_str(join);
        }
        if !self.conditions.is_empty() {
            text.push_str(" where ");
            text.push_str(&self.conditions.join(" and "));
        }
        text
    }
}

pub const EXIF_JOIN: &str = r#"inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId""#;

/// `escapeLikePattern`.
pub fn escape_like(value: &str) -> String {
    value.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

fn unique(ids: &[Uuid]) -> Vec<Uuid> {
    let mut out = Vec::new();
    for id in ids {
        if !out.contains(id) {
            out.push(*id);
        }
    }
    out
}

/// `withFacesAndPeople`, the viewer's person preferred over the owner's.
pub fn faces_and_people(sql: &mut Sql, viewer: Option<Uuid>) -> String {
    let order = match viewer {
        Some(viewer) => format!(
            r#"case when "person"."ownerId" = {}::uuid then 0 when "person"."ownerId" = "asset"."ownerId" then 1 else 2 end"#,
            sql.param(viewer)
        ),
        None => r#"case when "person"."ownerId" = "asset"."ownerId" then 0 else 1 end"#.into(),
    };
    format!(
        r#"(select coalesce(json_agg(agg), '[]') from (select "asset_face".*, "person" as "person" from "asset_face" left join lateral (select "person".* from "person" where "person"."personGroupId" = "asset_face"."personGroupId" order by {order} limit 1) as "person" on true where "asset_face"."assetId" = "asset"."id" and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true) as agg) as "faces""#
    )
}

/// `hasPeople`, assets showing every one of the people.
pub fn has_people(sql: &mut Sql, ids: &[Uuid]) -> String {
    let ids = unique(ids);
    let (list, count) = (sql.uuids(&ids), sql.param(ids.len()));
    format!(
        r#"inner join (select "assetId" from "asset_face" where "personGroupId" = any({list}) and "deletedAt" is null and "isVisible" is true group by "assetId" having count(distinct "personGroupId") = {count}::bigint) as "has_people" on "has_people"."assetId" = "asset"."id""#
    )
}

/// `hasFaceIdentities`.
fn has_face_identities(sql: &mut Sql, ids: &[Uuid]) -> String {
    let ids = unique(ids);
    let (list, count) = (sql.uuids(&ids), sql.param(ids.len()));
    format!(
        r#"inner join (select "asset_face"."assetId" from "asset_face" inner join "face_identity_face" on "face_identity_face"."assetFaceId" = "asset_face"."id" where "face_identity_face"."identityId" = any({list}) and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true group by "asset_face"."assetId" having count(distinct "face_identity_face"."identityId") = {count}::bigint) as "has_face_identities" on "has_face_identities"."assetId" = "asset"."id""#
    )
}

/// one `exists` per identity, the form the smart search and suggestion paths use.
pub fn each_identity(sql: &mut Sql, ids: &[Uuid]) -> String {
    let parts: Vec<String> = ids
        .iter()
        .map(|id| {
            format!(
                r#"exists (select from "asset_face" inner join "face_identity_face" on "face_identity_face"."assetFaceId" = "asset_face"."id" where "asset_face"."assetId" = "asset"."id" and "asset_face"."deletedAt" is null and "asset_face"."isVisible" is true and "face_identity_face"."identityId" = {}::uuid)"#,
                sql.param(id)
            )
        })
        .collect();
    if parts.len() == 1 { parts.into_iter().next().unwrap() } else { format!("({})", parts.join(" and ")) }
}

/// `hasTags`, assets tagged with every tag or one of its descendants.
pub fn has_tags(sql: &mut Sql, ids: &[Uuid]) -> String {
    let (list, count) = (sql.uuids(ids), sql.param(ids.len()));
    format!(
        r#"inner join (select "assetId" from "tag_asset" inner join "tag_closure" on "tag_asset"."tagId" = "tag_closure"."id_descendant" where "tag_closure"."id_ancestor" = any({list}) group by "assetId" having count(distinct "tag_closure"."id_ancestor") >= {count}::bigint) as "has_tags" on "has_tags"."assetId" = "asset"."id""#
    )
}

pub const NO_TAGS: &str = r#"not exists (select from "tag_asset" where "assetId" = "asset"."id")"#;

/// `inAlbums` without shared space contributions.
fn in_albums(sql: &mut Sql, ids: &[Uuid]) -> String {
    let (list, count) = (sql.uuids(ids), sql.param(ids.len()));
    format!(
        r#"inner join (select "album_members"."assetId" from (select "album_asset"."assetId" as "assetId", "album_asset"."albumId" as "albumId" from "album_asset" where "album_asset"."albumId" = any({list})) as "album_members" group by "album_members"."assetId" having count(distinct "album_members"."albumId") = {count}::bigint) as "has_album" on "has_album"."assetId" = "asset"."id""#
    )
}

/// `spaceVisibilityGate`, what the album grid shows.
pub const SPACE_VISIBILITY_GATE: &str = r#""asset"."visibility" in ('archive', 'timeline')"#;

/// `albumSharedSpaceScope` without timeline spaces: plain album assets, space ones stay out.
const ALBUM_SHARED_SPACE_SCOPE: &str = r#"("asset"."visibility" in ('archive', 'timeline') and "asset"."deletedAt" is null and not exists (select from "shared_space_asset" where "shared_space_asset"."assetId" = "asset"."id") and not exists (select from "shared_space_library" where "shared_space_library"."libraryId" = "asset"."libraryId"))"#;

/// a `$n::type` placeholder.
fn typed(sql: &mut Sql, value: impl ToString, cast: &str) -> String {
    format!("{}::{cast}", sql.param(value))
}

/// `column = value`, or `column is null` for a null filter.
fn nullable_eq(sql: &mut Sql, column: &str, value: &Option<String>) -> String {
    match value {
        None => format!("{column} is null"),
        Some(value) => format!("{column} = {}", sql.param(value)),
    }
}

fn ilike(sql: &mut Sql, column: &str, value: &str) -> String {
    let value = sql.param(escape_like(value));
    format!(r#"f_unaccent({column}) ilike '%' || f_unaccent({value}) || '%' escape '\'"#)
}

/// `tokenizeForSearch`: whitespace separated words, cjk runs as overlapping pairs.
pub fn tokenize_for_search(text: &str) -> Vec<String> {
    const MAX_SEARCH_LENGTH: usize = 1000;
    let is_cjk = |c: u16| {
        (0x4e00..=0x9fff).contains(&c)
            || (0xac00..=0xd7af).contains(&c)
            || (0x3040..=0x309f).contains(&c)
            || (0x30a0..=0x30ff).contains(&c)
            || (0x3400..=0x4dbf).contains(&c)
    };
    // javascript indexes utf-16 code units, surrogate halves are never cjk.
    let units: Vec<u16> = text.encode_utf16().collect();
    let len = units.len().min(MAX_SEARCH_LENGTH);
    let slice = |from: usize, to: usize| String::from_utf16_lossy(&units[from..to]);
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < len {
        let c = units[i];
        if c <= 32 {
            i += 1;
            continue;
        }
        let start = i;
        if is_cjk(c) {
            while i < len && is_cjk(units[i]) {
                i += 1;
            }
            if i - start == 1 {
                tokens.push(slice(start, start + 1));
            } else {
                for k in start..i - 1 {
                    tokens.push(slice(k, k + 2));
                }
            }
        } else {
            while i < len && units[i] > 32 && !is_cjk(units[i]) {
                i += 1;
            }
            tokens.push(slice(start, i));
        }
    }
    tokens
}

/// builds the filters in the order gallery chains them.
pub fn build(sql: &mut Sql, options: &Options) -> Built {
    let o = options;
    let mut b = Built::default();
    let with_deleted =
        o.with_deleted || o.trashed_after.is_some() || o.trashed_before.is_some() || o.is_offline == Some(true);

    if let Some(visibility) = &o.visibility {
        b.conditions.push(match visibility {
            Visibility::NotLocked => {
                format!(r#""asset"."visibility" != {}"#, typed(sql, "locked", "asset_visibility_enum"))
            }
            Visibility::Exact(value) => {
                format!(r#""asset"."visibility" = {}"#, typed(sql, value, "asset_visibility_enum"))
            }
            Visibility::TimelineOrArchive => r#""asset"."visibility" in ('archive', 'timeline')"#.into(),
        });
    }
    if o.force_empty {
        b.conditions.push("false".into());
    }
    if !o.album_ids.is_empty() {
        let join = in_albums(sql, &o.album_ids);
        b.join(join);
    }
    if !o.album_ids.is_empty() && o.user_ids.is_none() && !o.album_access_is_boundary {
        b.conditions.push(ALBUM_SHARED_SPACE_SCOPE.into());
    }
    if !o.person_ids.is_empty() {
        let join = has_people(sql, &o.person_ids);
        b.join(join);
    }
    if !o.identity_ids.is_empty() {
        let join = has_face_identities(sql, &o.identity_ids);
        b.join(join);
    }
    match &o.tag_ids {
        Some(Some(ids)) if !ids.is_empty() => {
            let join = has_tags(sql, ids);
            b.join(join);
        }
        Some(None) => b.conditions.push(NO_TAGS.into()),
        _ => {}
    }

    for (column, value, operator) in [
        ("createdAt", &o.created_before, "<="),
        ("createdAt", &o.created_after, ">="),
        ("updatedAt", &o.updated_before, "<="),
        ("updatedAt", &o.updated_after, ">="),
        ("deletedAt", &o.trashed_before, "<="),
        ("deletedAt", &o.trashed_after, ">="),
        ("fileCreatedAt", &o.taken_before, "<="),
        ("fileCreatedAt", &o.taken_after, ">="),
    ] {
        if let Some(value) = value {
            let value = typed(sql, value, "timestamptz");
            b.conditions.push(format!(r#""asset"."{column}" {operator} {value}"#));
        }
    }

    for (column, value) in [
        ("city", &o.city),
        ("state", &o.state),
        ("country", &o.country),
        ("make", &o.make),
        ("model", &o.model),
        ("lensModel", &o.lens_model),
    ] {
        if let Some(value) = value {
            b.join(EXIF_JOIN.into());
            let condition = nullable_eq(sql, &format!(r#""asset_exif"."{column}""#), value);
            b.conditions.push(condition);
        }
    }
    if let Some(owner) = o.owner_id {
        let owner = typed(sql, owner, "uuid");
        b.conditions.push(format!(r#""asset"."ownerId" = {owner}"#));
    }
    if let Some(rating) = &o.rating {
        b.join(EXIF_JOIN.into());
        b.conditions.push(match rating {
            None => r#""asset_exif"."rating" is null"#.into(),
            Some(rating) => {
                let operator = if o.rating_is_minimum { ">=" } else { "=" };
                format!(r#""asset_exif"."rating" {operator} {}"#, typed(sql, rating, "integer"))
            }
        });
    }
    if let Some(checksum) = o.checksum.as_ref().filter(|c| !c.is_empty()) {
        let hex: String = checksum.iter().map(|b| format!("{b:02x}")).collect();
        let checksum = typed(sql, format!("\\x{hex}"), "bytea");
        b.conditions.push(format!(r#""asset"."checksum" = {checksum}"#));
    }
    if let Some(id) = o.id {
        let id = typed(sql, id, "uuid");
        b.conditions.push(format!(r#""asset"."id" = {id}"#));
    }
    if let Some(library) = o.library_id {
        let library = typed(sql, library, "uuid");
        b.conditions.push(format!(r#""asset"."libraryId" = {library}"#));
    }
    if let Some(users) = &o.user_ids {
        let users = sql.uuids(users);
        b.conditions.push(format!(r#""asset"."ownerId" = any({users})"#));
    }
    if let Some(path) = o.encoded_video_path.as_ref().filter(|p| !p.is_empty()) {
        b.join(r#"inner join "asset_file" on "asset"."id" = "asset_file"."assetId" and "asset_file"."type" = 'encoded_video' and "asset_file"."isEdited" = false"#.into());
        let path = sql.param(path);
        b.conditions.push(format!(r#""asset_file"."path" = {path}"#));
    }
    if let Some(path) = o.original_path.as_ref().filter(|p| !p.is_empty()) {
        let condition = ilike(sql, r#"asset."originalPath""#, path);
        b.conditions.push(condition);
    }
    if let Some(name) = o.original_file_name.as_ref().filter(|n| !n.is_empty()) {
        let condition = ilike(sql, r#"asset."originalFileName""#, name);
        b.conditions.push(condition);
    }
    if let Some(description) = o.description.as_ref().filter(|d| !d.is_empty()) {
        b.join(EXIF_JOIN.into());
        let condition = ilike(sql, "asset_exif.description", description);
        b.conditions.push(condition);
    }
    if let Some(ocr) = o.ocr.as_ref().filter(|o| !o.is_empty()) {
        b.join(r#"inner join "ocr_search" on "asset"."id" = "ocr_search"."assetId""#.into());
        let text = sql.param(tokenize_for_search(ocr).join(" "));
        b.conditions.push(format!("f_unaccent(ocr_search.text) %>> f_unaccent({text})"));
    }
    if let Some(kind) = o.asset_type.as_ref().filter(|t| !t.is_empty()) {
        let kind = sql.param(kind);
        b.conditions.push(format!(r#""asset"."type" = {kind}"#));
    }
    if let Some(favorite) = o.is_favorite {
        let favorite = typed(sql, favorite, "boolean");
        b.conditions.push(format!(r#""asset"."isFavorite" = {favorite}"#));
    }
    if let Some(offline) = o.is_offline {
        let offline = typed(sql, offline, "boolean");
        b.conditions.push(format!(r#""asset"."isOffline" = {offline}"#));
    }
    if let Some(encoded) = o.is_encoded {
        let exists = r#"exists (select from "asset_file" where "assetId" = "asset"."id" and "type" = 'encoded_video')"#;
        b.conditions.push(if encoded { exists.into() } else { format!("not {exists}") });
    }
    if let Some(motion) = o.is_motion {
        b.conditions.push(format!(r#""asset"."livePhotoVideoId" is {}null"#, if motion { "not " } else { "" }));
    }
    if o.is_not_in_album && o.album_ids.is_empty() {
        b.conditions.push(r#"not exists (select from "album_asset" where "assetId" = "asset"."id")"#.into());
    }
    if o.is_in_album && o.album_ids.is_empty() {
        b.conditions.push(r#"exists (select from "album_asset" where "assetId" = "asset"."id")"#.into());
    }
    if o.with_stacked == Some(false) {
        b.conditions.push(r#""asset"."stackId" is null"#.into());
    }
    if o.with_exif {
        b.join(EXIF_JOIN.into());
        b.selects.push(r#"to_json("asset_exif") as "exifInfo""#.into());
    }
    if o.with_people {
        let faces = faces_and_people(sql, o.viewing_user_id);
        b.selects.push(faces);
    }
    if !with_deleted {
        b.conditions.push(r#""asset"."deletedAt" is null"#.into());
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_like_gallery() {
        assert_eq!(tokenize_for_search("  hello   world "), ["hello", "world"]);
        assert_eq!(tokenize_for_search("東京タワー"), ["東京", "京タ", "タワ", "ワー"]);
        assert_eq!(tokenize_for_search("a東b"), ["a", "東", "b"]);
    }

    #[test]
    fn deduplicates_exif_joins() {
        let mut sql = Sql::default();
        let options = Options {
            city: Some(Some("Paris".into())),
            make: Some(None),
            with_exif: true,
            description: Some("x".into()),
            ..Default::default()
        };
        let built = build(&mut sql, &options);
        assert_eq!(built.joins, [EXIF_JOIN]);
        assert!(built.conditions.contains(&r#""asset_exif"."make" is null"#.to_string()));
    }
}
