//! reading people: the people page, its statistics, search, one person and their faces.

use std::collections::HashSet;

use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{
    find, find_shared, map, minimum_faces, own_asset, person_json, person_json_shared, uuid_of, viewer_face,
    visible_face,
};
use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::{Sql, iso_sql},
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
    person_sidecar,
    spaces::has_timeline_spaces,
    system_config::SystemConfig,
};

const TYPES: [&str; 2] = ["person", "pet"];

/// `PersonSearchDto`.
pub struct PersonSearch {
    with_hidden: bool,
    with_shared_spaces: bool,
    kind: Option<String>,
    closest_person_id: Option<Uuid>,
    closest_asset_id: Option<Uuid>,
    page: i64,
    size: i64,
    name: Option<String>,
    shared_by_id: Option<Uuid>,
    shared_with_id: Option<Uuid>,
    is_favorite: Option<bool>,
    is_hidden: Option<bool>,
}

impl Dto for PersonSearch {
    fn validate(v: &mut Validator) -> Self {
        Self {
            with_hidden: v.optional_stringbool("withHidden").unwrap_or(false),
            with_shared_spaces: v.optional_stringbool("withSharedSpaces").unwrap_or(false),
            kind: v.optional_enum("type", &TYPES),
            closest_person_id: v.optional_uuid("closestPersonId"),
            closest_asset_id: v.optional_uuid("closestAssetId"),
            page: v.optional_coerced_int("page", 1, i64::MAX).unwrap_or(1),
            size: v.optional_coerced_int("size", 1, 1000).unwrap_or(500),
            name: v.optional_string("name"),
            shared_by_id: v.optional_uuid("sharedById"),
            shared_with_id: v.optional_uuid("sharedWithId"),
            is_favorite: v.optional_stringbool("isFavorite"),
            is_hidden: v.optional_stringbool("isHidden"),
        }
    }
}

impl PersonSearch {
    /// whether a hidden person can be listed: `isHidden` decides when given, else `withHidden`.
    fn shows_hidden(&self) -> bool {
        self.is_hidden.is_some() || self.with_hidden
    }

    /// upstream's filters of `getAllForUser` on the person `table`, as `and ...` conditions.
    fn filters(&self, sql: &mut Sql, table: &str, owner: &str) -> String {
        let mut conditions = String::new();
        if self.shared_by_id.is_some() || self.shared_with_id.is_some() {
            let mut share = String::new();
            if let Some(by) = self.shared_by_id {
                share.push_str(&format!(r#" and "person_user"."sharedById" = {}::uuid"#, sql.param(by)));
            }
            if let Some(with) = self.shared_with_id {
                share.push_str(&format!(r#" and "person_user"."sharedWithId" = {}::uuid"#, sql.param(with)));
            }
            conditions.push_str(&format!(
                r#" and exists (select from "person_user" where "person_user"."personGroupId" = {table}."personGroupId"
                  and ("person_user"."sharedById" = {owner}::uuid or "person_user"."sharedWithId" = {owner}::uuid){share})"#
            ));
        }
        if let Some(favorite) = self.is_favorite {
            conditions.push_str(&format!(r#" and {table}."isFavorite" = {}::boolean"#, sql.param(favorite)));
        }
        if let Some(hidden) = self.is_hidden {
            conditions.push_str(&format!(r#" and {table}."isHidden" = {}::boolean"#, sql.param(hidden)));
        }
        conditions
    }
}

/// `SearchPeopleDto`.
pub struct SearchPeople {
    name: String,
    with_hidden: bool,
    with_shared_spaces: bool,
}

impl Dto for SearchPeople {
    fn validate(v: &mut Validator) -> Self {
        Self {
            name: v.string_min("name", 1),
            with_hidden: v.optional_stringbool("withHidden").unwrap_or(false),
            with_shared_spaces: v.optional_stringbool("withSharedSpaces").unwrap_or(false),
        }
    }
}

/// `PersonFacePageQueryDto`.
pub struct FacePage {
    page: i64,
    size: i64,
}

impl Dto for FacePage {
    fn validate(v: &mut Validator) -> Self {
        Self {
            page: v.optional_coerced_int("page", 1, i64::MAX).unwrap_or(1),
            size: v.optional_coerced_int("size", 1, 100).unwrap_or(50),
        }
    }
}

async fn require_no_timeline_spaces(db: &mut imora_core::db::Db, user: Uuid) -> ApiResult<()> {
    if has_timeline_spaces(db, user).await? {
        return Err(ApiError::unsupported("people across shared spaces"));
    }
    Ok(())
}

/// `PersonService.getAll`.
pub async fn get_all(db: &mut imora_core::db::Db, auth: &AuthContext, dto: PersonSearch) -> ApiResult<Value> {
    let user = auth.user.id;
    if dto.with_shared_spaces {
        return accessible_people(db, user, &dto).await;
    }

    let mut closest = dto.closest_asset_id;
    if let Some(person) = dto.closest_person_id {
        let mut sql = Sql::default();
        let (owner, group) = (sql.param(user), sql.param(person));
        sql.push(&format!(
            r#"select "faceAssetId" from "person" where "person"."ownerId" = {owner}::uuid and "person"."personGroupId" = {group}::uuid"#
        ));
        let face = sql.uuids_column(db).await?.into_iter().next();
        closest = Some(face.ok_or_else(|| ApiError::not_found_message("Person not found"))?);
    }

    // `getAllForUser`, gallery's order on upstream's faces: the viewer's own, their partners' and those of
    // albums shared with them.
    let mut sql = Sql::default();
    let owner = sql.param(user);
    let order = match closest {
        Some(face) => {
            let face = sql.param(face);
            format!(
                r#"(select "face_search"."embedding" from "face_search" where "face_search"."faceId" = "person"."faceAssetId")
                  <=> (select "face_search"."embedding" from "face_search" where "face_search"."faceId" = {face}::uuid)"#
            )
        }
        None => r#"NULLIF(BTRIM(person.name), '') is null asc, NULLIF(BTRIM(person.name), '') asc nulls last,
          CASE WHEN NULLIF(BTRIM(person.name), '') IS NULL THEN "faces"."faceCount" END desc nulls last,
          "person"."personGroupId""#
            .to_string(),
    };
    let people = people_cte(&mut sql, &owner, &dto);
    let mut order_name = String::new();
    if let Some(search) = dto.name.as_deref().filter(|n| !n.is_empty()) {
        let name = sql.param(search);
        order_name = format!(r#", f_unaccent("person"."name") <->>> f_unaccent({name}::text)"#);
    }
    let hidden = if dto.shows_hidden() { "" } else { r#" where "person"."isHidden" = false"# };
    let (limit, offset) = (sql.param(dto.size + 1), sql.param((dto.page - 1) * dto.size));
    sql.push(&format!(
        r#"with {people}
        select {person} from "people" as "person" inner join "faces" on "faces"."personGroupId" = "person"."personGroupId"{hidden}
        order by "person"."isHidden" asc, "person"."isFavorite" desc, {order}{order_name}
        limit {limit}::int offset {offset}::int"#,
        person = person_json_shared(r#""person""#, &owner),
    ));
    let mut items = sql.json_rows(db).await?;
    let has_next_page = items.len() as i64 > dto.size;
    items.truncate(dto.size as usize);

    let (total, hidden) = number_of_people(db, user, &dto).await?;
    Ok(json!({
        "people": items.iter().map(map).collect::<Vec<_>>(),
        "hasNextPage": has_next_page,
        "total": total,
        "hidden": hidden}))
}

/// the viewer's people with their face counts, the ctes `faces` and `people` of `getAllForUser`.
fn people_cte(sql: &mut Sql, owner: &str, dto: &PersonSearch) -> String {
    let pet = dto.kind.as_deref() == Some("pet");
    let mut conditions = Vec::new();
    if let Some(kind) = &dto.kind {
        conditions.push(format!("{} = {}", person_sidecar::kind(r#""person""#), sql.param(kind)));
    }
    if pet {
        conditions.push(
            r#"exists (select 1 as "one" from "asset_face" as "pet_face" inner join "pet_search" on "pet_search"."faceId" = "pet_face"."id"
              where "pet_face"."personGroupId" = "person"."personGroupId")"#
                .to_string(),
        );
    }
    if let Some(search) = &dto.name {
        let name = sql.param(search);
        conditions.push(format!(r#"f_unaccent("person"."name") %> f_unaccent({name}::text)"#));
    }
    let extra = conditions.iter().map(|c| format!(" and {c}")).collect::<String>();
    let filters = dto.filters(sql, r#""person""#, owner);
    let pet_having = if pet { format!(" or {}", person_sidecar::is_pet(r#""person""#)) } else { String::new() };
    format!(
        r#""similarity_threshold" as (select set_config('pg_trgm.word_similarity_threshold', '0.5', true) as "thresh"),
        "faces" as (
          select "asset_face"."personGroupId", count(*) as "faceCount" from "asset_face"
          where "asset_face"."personGroupId" in (select "person"."personGroupId" from "person" where "person"."ownerId" = {owner}::uuid)
            and {visible}
          group by "asset_face"."personGroupId"
        ),
        "people" as (
          select "person".* from "similarity_threshold", "person"
          inner join "faces" on "faces"."personGroupId" = "person"."personGroupId"
          where "person"."ownerId" = {owner}::uuid{extra}{filters}
            and ("person"."name" != ''{pet_having} or "faces"."faceCount" >= {minimum})
        )"#,
        visible = visible_face(owner),
        minimum = minimum_faces(owner),
    )
}

/// `getNumberOfPeople`, the totals of `getAllForUser`.
async fn number_of_people(db: &mut imora_core::db::Db, user: Uuid, dto: &PersonSearch) -> ApiResult<(i64, i64)> {
    let mut sql = Sql::default();
    let owner = sql.param(user);
    let people = people_cte(&mut sql, &owner, dto);
    sql.push(&format!(
        r#"with {people}
        select json_build_object('total', count(*)::int, 'hidden', count(*) filter (where "isHidden" = true)::int)::text
        from "people""#
    ));
    let row = sql.json_row(db).await?.unwrap_or_default();
    Ok((row["total"].as_i64().unwrap_or(0), row["hidden"].as_i64().unwrap_or(0)))
}

/// `accessible_faces` and `accessible_profiles` for a viewer without timeline spaces, restricted
/// to the identities in `identities` when set.
fn accessible_ctes(user: &str, kind: &str, person_filters: &str) -> String {
    // a space person has no sharing or favorite of its own, the filters keep it out.
    let spaces = if person_filters.is_empty() { "" } else { " AND false" };
    format!(
        r#"timeline_spaces AS (
          SELECT "spaceId" FROM shared_space_member WHERE "userId" = {user}::uuid AND "showInTimeline" = true
        ),
        accessible_faces AS (
          SELECT face_identity_face."identityId", asset_face."assetId"
          FROM face_identity_face
          INNER JOIN asset_face ON asset_face.id = face_identity_face."assetFaceId"
          INNER JOIN asset ON asset.id = asset_face."assetId"
          WHERE asset_face."deletedAt" IS NULL
            AND asset_face."isVisible" = true
            AND asset."deletedAt" IS NULL
            AND asset."isOffline" = false
            AND asset.visibility = 'timeline'
            AND {own}
        ),
        embedded_pet_identities AS (
          SELECT DISTINCT face_identity_face."identityId"
          FROM face_identity_face
          INNER JOIN pet_search ON pet_search."faceId" = face_identity_face."assetFaceId"
        ),
        accessible_profiles AS (
          SELECT person_identity."identityId", person.name, person."isHidden", person."isFavorite", person."updatedAt",
            person."personGroupId" AS "profileId", {person_kind} AS type, 0 AS "profileRank"
          FROM person
          INNER JOIN person_identity ON person_identity."personGroupId" = person."personGroupId"
          WHERE person."ownerId" = {user}::uuid{person_filters}
            AND EXISTS (SELECT 1 FROM accessible_faces WHERE accessible_faces."identityId" = person_identity."identityId")
            AND ({kind}::text = '' OR {person_kind} = {kind}::text)
            AND ({kind}::text <> 'pet' OR person_identity."identityId" IN (SELECT "identityId" FROM embedded_pet_identities))
          UNION ALL
          SELECT shared_space_person."identityId",
            COALESCE(NULLIF(shared_space_person_alias.alias, ''), shared_space_person.name, '') AS name,
            shared_space_person."isHidden", NULL::boolean AS "isFavorite", shared_space_person."updatedAt",
            shared_space_person.id AS "profileId", shared_space_person.type,
            CASE WHEN NULLIF(shared_space_person_alias.alias, '') IS NULL THEN 2 ELSE 1 END AS "profileRank"
          FROM shared_space_person
          INNER JOIN timeline_spaces ON timeline_spaces."spaceId" = shared_space_person."spaceId"
          LEFT JOIN shared_space_person_alias ON shared_space_person_alias."personId" = shared_space_person.id
            AND shared_space_person_alias."userId" = {user}::uuid
          WHERE shared_space_person."identityId" IS NOT NULL{spaces}
            AND EXISTS (SELECT 1 FROM shared_space_person_face
              INNER JOIN asset_face AS profile_face ON profile_face.id = shared_space_person_face."assetFaceId"
              WHERE shared_space_person_face."personId" = shared_space_person.id
                AND profile_face."deletedAt" IS NULL AND profile_face."isVisible" = true)
            AND EXISTS (SELECT 1 FROM accessible_faces WHERE accessible_faces."identityId" = shared_space_person."identityId")
            AND ({kind}::text = '' OR shared_space_person.type = {kind}::text)
            AND ({kind}::text <> 'pet' OR shared_space_person."identityId" IN (SELECT "identityId" FROM embedded_pet_identities))
        )"#,
        own = viewer_face(user),
        person_kind = person_sidecar::kind("person"),
    )
}

struct PageRow {
    identity: Uuid,
    count: i64,
}

/// `queryAccessiblePeoplePage`, with the library wide totals when `with_totals`.
#[allow(clippy::too_many_arguments)]
async fn accessible_page(
    db: &mut imora_core::db::Db,
    user: Uuid,
    with_hidden: bool,
    kind: &str,
    limit: i64,
    offset: i64,
    minimum: i64,
    search: &str,
    with_totals: bool,
    filters: Option<&PersonSearch>,
) -> ApiResult<(Vec<PageRow>, i64, i64)> {
    let mut sql = Sql::default();
    let owner = sql.param(user);
    let person_filters = filters.map(|dto| dto.filters(&mut sql, "person", &owner)).unwrap_or_default();
    let kind = sql.param(kind);
    let (hidden, name, pattern) = (sql.param(with_hidden), sql.param(search), sql.param(format!("%{search}%")));
    let (minimum, limit, offset) = (sql.param(minimum), sql.param(limit), sql.param(offset));
    let totals = if with_totals {
        format!(
            r#",
            all_identity_counts AS (
              SELECT accessible_faces."identityId", COUNT(DISTINCT accessible_faces."assetId") AS "visibleAssetCount"
              FROM accessible_faces GROUP BY accessible_faces."identityId"
            ),
            identity_visibility AS (
              SELECT "identityId", bool_or("isHidden" = false) AS "hasVisibleProfile",
                bool_or(NULLIF(name, '') IS NOT NULL) AS "hasNamedProfile", bool_or(type = 'pet') AS "hasPetProfile"
              FROM accessible_profiles GROUP BY "identityId"
            ),
            totals AS (
              SELECT COUNT(*) AS total, COUNT(*) FILTER (WHERE "hasVisibleProfile" = false) AS hidden
              FROM identity_visibility
              INNER JOIN all_identity_counts ON all_identity_counts."identityId" = identity_visibility."identityId"
              WHERE identity_visibility."hasNamedProfile" = true
                OR ({kind}::text = 'pet' AND identity_visibility."hasPetProfile")
                OR all_identity_counts."visibleAssetCount" >= {minimum}::int
            )"#
        )
    } else {
        String::new()
    };
    let (columns, from) = if with_totals {
        (", 'total', totals.total, 'hidden', totals.hidden", "FROM totals LEFT JOIN page_rows ON true")
    } else {
        ("", "FROM page_rows")
    };
    sql.push(&format!(
        r#"WITH {ctes},
        eligible_profiles AS (
          SELECT * FROM accessible_profiles
          WHERE ({hidden}::boolean OR "isHidden" = false) AND ({name}::text = '' OR name ILIKE {pattern}::text)
        ),
        identity_types AS (
          SELECT "identityId", bool_or(type = 'pet') AS "isPet" FROM eligible_profiles GROUP BY "identityId"
        ),
        identity_counts AS (
          SELECT accessible_faces."identityId", COUNT(DISTINCT accessible_faces."assetId") AS "visibleAssetCount"
          FROM accessible_faces
          WHERE EXISTS (SELECT 1 FROM eligible_profiles WHERE eligible_profiles."identityId" = accessible_faces."identityId")
          GROUP BY accessible_faces."identityId"
        ),
        best_profiles AS (
          SELECT DISTINCT ON ("identityId") "identityId", name FROM eligible_profiles
          ORDER BY "identityId", NULLIF(BTRIM(name), '') IS NULL, "profileRank", lower(NULLIF(BTRIM(name), '')),
            "updatedAt" DESC, "profileId"
        ),
        identity_favorites AS (
          SELECT "identityId", bool_or(COALESCE("isFavorite", false)) AS "isFavorite" FROM eligible_profiles GROUP BY "identityId"
        ),
        page_rows AS (
          SELECT identity_counts."identityId", identity_counts."visibleAssetCount",
            ROW_NUMBER() OVER (ORDER BY COALESCE(identity_favorites."isFavorite", false) DESC,
              NULLIF(BTRIM(best_profiles.name), '') IS NULL, lower(NULLIF(BTRIM(best_profiles.name), '')) ASC NULLS LAST,
              CASE WHEN NULLIF(BTRIM(best_profiles.name), '') IS NULL THEN identity_counts."visibleAssetCount" END DESC NULLS LAST,
              identity_counts."identityId") AS ord
          FROM identity_counts
          INNER JOIN best_profiles ON best_profiles."identityId" = identity_counts."identityId"
          INNER JOIN identity_favorites ON identity_favorites."identityId" = identity_counts."identityId"
          INNER JOIN identity_types ON identity_types."identityId" = identity_counts."identityId"
          WHERE NULLIF(BTRIM(best_profiles.name), '') IS NOT NULL
            OR ({kind}::text = 'pet' AND identity_types."isPet")
            OR identity_counts."visibleAssetCount" >= {minimum}::int
          ORDER BY COALESCE(identity_favorites."isFavorite", false) DESC,
            NULLIF(BTRIM(best_profiles.name), '') IS NULL, lower(NULLIF(BTRIM(best_profiles.name), '')) ASC NULLS LAST,
            CASE WHEN NULLIF(BTRIM(best_profiles.name), '') IS NULL THEN identity_counts."visibleAssetCount" END DESC NULLS LAST,
            identity_counts."identityId"
          LIMIT {limit}::int OFFSET {offset}::int
        ){totals}
        SELECT json_build_object('identityId', page_rows."identityId", 'visibleAssetCount', page_rows."visibleAssetCount"{columns})::text
        {from}
        ORDER BY page_rows.ord"#,
        ctes = accessible_ctes(&owner, &kind, &person_filters),
    ));
    let rows = sql.json_rows(db).await?;
    let total = rows.first().and_then(|r| r["total"].as_i64()).unwrap_or(0);
    let hidden = rows.first().and_then(|r| r["hidden"].as_i64()).unwrap_or(0);
    let page = rows
        .iter()
        .filter_map(|row| {
            Some(PageRow { identity: uuid_of(&row["identityId"])?, count: row["visibleAssetCount"].as_i64()? })
        })
        .collect();
    Ok((page, total, hidden))
}

/// `hydrateAccessiblePeople`, with the asset counts the page query already computed when given.
pub async fn hydrate(
    db: &mut imora_core::db::Db,
    user: Uuid,
    identities: &[Uuid],
    counts: Option<&[i64]>,
    with_hidden: bool,
) -> ApiResult<Vec<Value>> {
    let counted: Option<Vec<(Uuid, i64)>> =
        counts.map(|counts| identities.iter().copied().zip(counts.iter().copied()).filter(|(_, n)| *n > 0).collect());
    let requested: Vec<Uuid> = match &counted {
        Some(counted) => counted.iter().map(|(id, _)| *id).collect(),
        None => identities.to_vec(),
    };
    if requested.is_empty() {
        return Ok(Vec::new());
    }
    if counted.is_none() && has_timeline_spaces(db, user).await? {
        return Err(ApiError::unsupported("people across shared spaces"));
    }

    let mut sql = Sql::default();
    let ids = sql.uuids(&requested);
    let requested_identities = match &counted {
        Some(counted) => {
            let literal = format!("{{{}}}", counted.iter().map(|(_, n)| n.to_string()).collect::<Vec<_>>().join(","));
            let numbers = sql.param(literal);
            format!(
                r#"SELECT * FROM unnest({ids}, {numbers}::bigint[]) WITH ORDINALITY AS requested("identityId", "numberOfAssets", ord)"#
            )
        }
        None => format!(r#"SELECT * FROM unnest({ids}) WITH ORDINALITY AS requested("identityId", ord)"#),
    };
    let owner = sql.param(user);
    let hidden = sql.param(with_hidden);
    // without counts, the query recounts each identity and re-checks it is accessible.
    let (faces_cte, filter, count_column, count_join) = if counted.is_some() {
        (String::new(), String::new(), r#"requested_identities."numberOfAssets""#.to_string(), String::new())
    } else {
        (
            format!(
                r#"accessible_faces AS (
                  SELECT face_identity_face."identityId", asset_face."assetId"
                  FROM face_identity_face
                  INNER JOIN requested_identities ON requested_identities."identityId" = face_identity_face."identityId"
                  INNER JOIN asset_face ON asset_face.id = face_identity_face."assetFaceId"
                  INNER JOIN asset ON asset.id = asset_face."assetId"
                  WHERE asset_face."deletedAt" IS NULL AND asset_face."isVisible" = true AND asset."deletedAt" IS NULL
                    AND asset."isOffline" = false AND asset.visibility = 'timeline' AND {own}
                ),
                asset_counts AS (
                  SELECT "identityId", COUNT(DISTINCT "assetId") AS "numberOfAssets" FROM accessible_faces GROUP BY "identityId"
                ),"#,
                own = viewer_face(&owner)
            ),
            r#"WHERE EXISTS (SELECT 1 FROM accessible_faces WHERE accessible_faces."identityId" = profiles."identityId")"#
                .to_string(),
            r#"asset_counts."numberOfAssets""#.to_string(),
            r#"LEFT JOIN asset_counts ON asset_counts."identityId" = requested_identities."identityId""#.to_string(),
        )
    };
    sql.push(&format!(
        r#"WITH requested_identities AS ({requested_identities}),
        timeline_spaces AS (
          SELECT "spaceId" FROM shared_space_member WHERE "userId" = {owner}::uuid AND "showInTimeline" = true
        ),
        {faces_cte}
        profiles AS (
          SELECT 'user-person'::text AS "profileType", person."personGroupId" AS "profileId", NULL::uuid AS "spaceId",
            person."personGroupId" AS "personGroupId",
            person_identity."identityId", person.name, person."birthDate",
            CASE WHEN person."birthDate" IS NOT NULL THEN 'manual' ELSE 'none' END AS "birthDateSource",
            person."updatedAt" AS "birthDateSourceUpdatedAt", person."thumbnailPath", person."isHidden",
            person."isFavorite", person.color, person."updatedAt", {person_kind} AS type, {person_species} AS species,
            0 AS "profileRank"
          FROM person
          INNER JOIN person_identity ON person_identity."personGroupId" = person."personGroupId"
          INNER JOIN requested_identities ON requested_identities."identityId" = person_identity."identityId"
          WHERE person."ownerId" = {owner}::uuid AND ({hidden}::boolean OR person."isHidden" = false)
          UNION ALL
          SELECT 'space-person'::text AS "profileType", shared_space_person.id AS "profileId", shared_space_person."spaceId",
            NULL::uuid AS "personGroupId",
            shared_space_person."identityId",
            COALESCE(NULLIF(shared_space_person_alias.alias, ''), shared_space_person.name, '') AS name,
            shared_space_person."birthDate", shared_space_person."birthDateSource",
            shared_space_person."birthDateSourceUpdatedAt", ''::text AS "thumbnailPath", shared_space_person."isHidden",
            NULL::boolean AS "isFavorite", NULL::text AS color, shared_space_person."updatedAt", shared_space_person.type,
            NULL::text AS species,
            CASE WHEN NULLIF(shared_space_person_alias.alias, '') IS NULL THEN 2 ELSE 1 END AS "profileRank"
          FROM shared_space_person
          INNER JOIN requested_identities ON requested_identities."identityId" = shared_space_person."identityId"
          INNER JOIN timeline_spaces ON timeline_spaces."spaceId" = shared_space_person."spaceId"
          LEFT JOIN shared_space_person_alias ON shared_space_person_alias."personId" = shared_space_person.id
            AND shared_space_person_alias."userId" = {owner}::uuid
          WHERE ({hidden}::boolean OR shared_space_person."isHidden" = false)
            AND EXISTS (SELECT 1 FROM shared_space_person_face
              INNER JOIN asset_face AS profile_face ON profile_face.id = shared_space_person_face."assetFaceId"
              WHERE shared_space_person_face."personId" = shared_space_person.id
                AND profile_face."deletedAt" IS NULL AND profile_face."isVisible" = true)
        ),
        ranked_profiles AS (
          SELECT profiles.*,
            row_number() OVER (PARTITION BY profiles."identityId" ORDER BY NULLIF(profiles.name, '') IS NULL,
              profiles."profileRank", lower(profiles.name), profiles."updatedAt" DESC, profiles."profileId") AS display_rn,
            row_number() OVER (PARTITION BY profiles."identityId" ORDER BY
              CASE WHEN profiles."profileType" = 'user-person' THEN 0 ELSE profiles."profileRank" END,
              NULLIF(profiles.name, '') IS NULL, lower(profiles.name), profiles."updatedAt" DESC, profiles."profileId") AS primary_rn,
            row_number() OVER (PARTITION BY profiles."identityId" ORDER BY profiles."birthDate" IS NULL,
              CASE WHEN profiles."profileType" = 'user-person' THEN 0 ELSE 1 END,
              CASE profiles."birthDateSource" WHEN 'manual' THEN 0 WHEN 'inherited' THEN 1 ELSE 2 END,
              profiles."birthDateSourceUpdatedAt" DESC NULLS LAST, profiles."updatedAt" DESC, profiles."profileId") AS birthdate_rn
          FROM profiles
          {filter}
        )
        SELECT json_build_object(
          'profileType', primary_profiles."profileType", 'profileId', primary_profiles."profileId",
          'spaceId', primary_profiles."spaceId",
          'name', COALESCE(NULLIF(display_profiles.name, ''), primary_profiles.name, ''),
          'birthDate', to_char(COALESCE(birthdate_profiles."birthDate", primary_profiles."birthDate"), 'YYYY-MM-DD'),
          'thumbnailPath', primary_profiles."thumbnailPath", 'isHidden', primary_profiles."isHidden",
          'isFavorite', primary_profiles."isFavorite", 'color', primary_profiles.color,
          'updatedAt', {updated}, 'type', primary_profiles.type, 'species', primary_profiles.species,
          'numberOfAssets', {count_column}, {sharing})::text
        FROM requested_identities
        INNER JOIN ranked_profiles AS primary_profiles ON primary_profiles."identityId" = requested_identities."identityId"
          AND primary_profiles.primary_rn = 1
        INNER JOIN ranked_profiles AS display_profiles ON display_profiles."identityId" = requested_identities."identityId"
          AND display_profiles.display_rn = 1
        INNER JOIN ranked_profiles AS birthdate_profiles ON birthdate_profiles."identityId" = requested_identities."identityId"
          AND birthdate_profiles.birthdate_rn = 1
        {count_join}
        ORDER BY requested_identities.ord"#,
        updated = iso_sql(r#"primary_profiles."updatedAt""#),
        person_kind = person_sidecar::kind("person"),
        person_species = person_sidecar::species("person"),
        sharing = super::sharing::sharing_fields("primary_profiles", &owner),
    ));
    Ok(sql.json_rows(db).await?.iter().map(map_accessible).collect())
}

/// `mapAccessiblePerson`.
fn map_accessible(row: &Value) -> Value {
    let space = row["profileType"] == "space-person";
    let mut out = Map::new();
    out.insert("id".into(), row["profileId"].clone());
    out.insert("name".into(), if row["name"].is_null() { json!("") } else { row["name"].clone() });
    out.insert("birthDate".into(), row["birthDate"].clone());
    let thumbnail = if space || row["thumbnailPath"].is_null() { json!("") } else { row["thumbnailPath"].clone() };
    out.insert("thumbnailPath".into(), thumbnail);
    out.insert("isHidden".into(), row["isHidden"].clone());
    for key in ["isFavorite", "color", "updatedAt"] {
        if !row[key].is_null() {
            out.insert(key.into(), row[key].clone());
        }
    }
    let primary = if space {
        let mut profile = Map::new();
        profile.insert("type".into(), row["profileType"].clone());
        profile.insert("id".into(), row["profileId"].clone());
        if !row["spaceId"].is_null() {
            profile.insert("spaceId".into(), row["spaceId"].clone());
        }
        Value::Object(profile)
    } else {
        json!({ "type": row["profileType"], "id": row["profileId"] })
    };
    out.insert("primaryProfile".into(), primary);
    let prefix = if space { "space-person" } else { "person" };
    out.insert("filterId".into(), json!(format!("{prefix}:{}", row["profileId"].as_str().unwrap_or_default())));
    out.insert("numberOfAssets".into(), json!(row["numberOfAssets"].as_i64().unwrap_or(0)));
    out.insert("type".into(), if row["type"].is_null() { json!("person") } else { row["type"].clone() });
    out.insert("species".into(), row["species"].clone());
    for key in ["otherPeople", "sharedBy", "sharedWith"] {
        out.insert(key.into(), if row[key].is_array() { row[key].clone() } else { json!([]) });
    }
    let mut out = Value::Object(out);
    super::sharing::map_sharing(&mut out);
    out
}

/// `getAccessiblePeople`.
async fn accessible_people(db: &mut imora_core::db::Db, user: Uuid, dto: &PersonSearch) -> ApiResult<Value> {
    let (page, size) = (dto.page.max(1), dto.size.max(1));
    require_no_timeline_spaces(db, user).await?;
    let minimum = user_minimum_faces(db, user).await?;
    let kind = dto.kind.clone().unwrap_or_default();
    let search = dto.name.clone().unwrap_or_default();
    let (mut rows, total, hidden) = accessible_page(
        db,
        user,
        dto.shows_hidden(),
        &kind,
        size + 1,
        (page - 1) * size,
        minimum,
        &search,
        true,
        Some(dto),
    )
    .await?;
    let has_next_page = rows.len() as i64 > size;
    rows.truncate(size as usize);
    let identities: Vec<Uuid> = rows.iter().map(|r| r.identity).collect();
    let counts: Vec<i64> = rows.iter().map(|r| r.count).collect();
    let people = hydrate(db, user, &identities, Some(&counts), dto.with_hidden).await?;
    Ok(json!({ "total": total, "hidden": hidden, "hasNextPage": has_next_page, "people": people }))
}

async fn user_minimum_faces(db: &mut imora_core::db::Db, user: Uuid) -> ApiResult<i64> {
    let mut sql = Sql::default();
    let owner = sql.param(user);
    sql.push(&format!("select ({})::text", minimum_faces(&owner)));
    Ok(sql.text(db).await?.and_then(|n| n.parse().ok()).unwrap_or(3))
}

/// `searchPerson`.
pub async fn search(db: &mut imora_core::db::Db, auth: &AuthContext, dto: SearchPeople) -> ApiResult<Value> {
    let user = auth.user.id;
    if dto.with_shared_spaces {
        let minimum = SystemConfig::load(db).await?.machine_learning.facial_recognition.min_faces as i64;
        let (rows, _, _) =
            accessible_page(db, user, dto.with_hidden, "", 50, 0, minimum, &dto.name, false, None).await?;
        if has_timeline_spaces(db, user).await? {
            return Err(ApiError::unsupported("people across shared spaces"));
        }
        let identities: Vec<Uuid> = rows.iter().map(|r| r.identity).collect();
        let counts: Vec<i64> = rows.iter().map(|r| r.count).collect();
        return Ok(Value::Array(hydrate(db, user, &identities, Some(&counts), dto.with_hidden).await?));
    }

    // `getByName`.
    let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
    let mut sql = Sql::default();
    let owner = sql.param(user);
    let name = sql.param(&dto.name);
    let hidden = if dto.with_hidden { "" } else { r#" and "person"."isHidden" = false"# };
    let face = |locked: bool| {
        format!(
            r#"select "asset_face"."id" from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId"
            where "asset_face"."personGroupId" = "person"."personGroupId" and "asset_face"."deletedAt" is null
              and "asset_face"."isVisible" is true and "asset"."visibility" {} 'locked'"#,
            if locked { "=" } else { "!=" }
        )
    };
    let locked = if elevated {
        String::new()
    } else {
        format!(" and (not exists ({}) or exists ({}))", face(true), face(false))
    };
    sql.push(&format!(
        r#"with "similarity_threshold" as (select set_config('pg_trgm.word_similarity_threshold', '0.5', true) as "thresh")
        select {person} from "similarity_threshold", "person"
        where "person"."ownerId" = {owner}::uuid
          and (f_unaccent("person"."name") ILIKE '%' || f_unaccent({name}::text) || '%' OR f_unaccent("person"."name") %> f_unaccent({name}::text))
          {hidden}{locked}
        order by f_unaccent("person"."name") <->>> f_unaccent({name}::text) limit 100"#,
        person = person_json_shared(r#""person""#, &owner),
    ));
    Ok(Value::Array(sql.json_rows(db).await?.iter().map(map).collect()))
}

/// `getPeopleStatistics`.
pub async fn statistics(db: &mut imora_core::db::Db, auth: &AuthContext, dto: PersonSearch) -> ApiResult<Value> {
    if dto.closest_person_id.is_some() || dto.closest_asset_id.is_some() {
        return Err(ApiError::bad_request(
            "closestPersonId and closestAssetId are not supported for people statistics",
        ));
    }
    let user = auth.user.id;
    let mut sql = Sql::default();
    let owner = sql.param(user);
    let minimum = minimum_faces(&owner);
    if dto.with_shared_spaces {
        require_no_timeline_spaces(db, user).await?;
        sql.push(&format!(
            r#"WITH {detected},
            accessible_faces AS (
              SELECT face_identity_face."identityId", accessible_detected_faces."assetId"
              FROM accessible_detected_faces
              INNER JOIN face_identity_face ON face_identity_face."assetFaceId" = accessible_detected_faces."assetFaceId"
            ),
            identity_counts AS (
              SELECT accessible_faces."identityId", COUNT(DISTINCT accessible_faces."assetId") AS "visibleAssetCount"
              FROM accessible_faces GROUP BY accessible_faces."identityId"
            ),
            {profiles},
            identity_visibility AS (
              SELECT "identityId", bool_or("isHidden" = false) AS "hasVisibleProfile",
                bool_or(NULLIF(name, '') IS NOT NULL) AS "hasNamedProfile", bool_or(type = 'pet') AS "hasPetProfile"
              FROM accessible_profiles GROUP BY "identityId"
            ),
            eligible_identities AS (
              SELECT identity_visibility."identityId", identity_visibility."hasVisibleProfile"
              FROM identity_visibility
              INNER JOIN identity_counts ON identity_counts."identityId" = identity_visibility."identityId"
              WHERE identity_visibility."hasNamedProfile" = true OR identity_counts."visibleAssetCount" >= {minimum}
            )
            SELECT json_build_object('total', (SELECT COUNT(*) FROM eligible_identities),
              'hidden', (SELECT COUNT(*) FROM eligible_identities WHERE "hasVisibleProfile" = false),
              'detectedFaceCount', (SELECT COUNT(DISTINCT "assetFaceId") FROM accessible_detected_faces))::text"#,
            detected = detected_faces(&owner),
            profiles = statistics_profiles(&owner),
        ));
    } else {
        sql.push(&format!(
            r#"WITH "eligible_faces" AS ({eligible}),
            "eligible_people" AS (
              SELECT "person"."personGroupId", "person"."isHidden"
              FROM "person"
              INNER JOIN "eligible_faces" ON "eligible_faces"."personGroupId" = "person"."personGroupId"
              WHERE "person"."ownerId" = {owner}::uuid
              GROUP BY "person"."ownerId", "person"."personGroupId"
              HAVING NULLIF(BTRIM("person"."name"), '') IS NOT NULL
                OR COUNT(DISTINCT "eligible_faces"."assetFaceId") >= {minimum}
            )
            SELECT json_build_object('total', COUNT(DISTINCT "eligible_people"."personGroupId")::int,
              'hidden', COUNT(DISTINCT "eligible_people"."personGroupId") FILTER (WHERE "eligible_people"."isHidden" = true)::int,
              'detectedFaceCount', COUNT(DISTINCT "eligible_faces"."assetFaceId")::int)::text
            FROM "eligible_faces"
            LEFT JOIN "eligible_people" ON "eligible_people"."personGroupId" = "eligible_faces"."personGroupId""#,
            eligible = eligible_faces(&owner),
        ));
    }
    let row = sql.json_row(db).await?.unwrap_or_default();
    Ok(json!({
        "total": row["total"].as_i64().unwrap_or(0),
        "hidden": row["hidden"].as_i64().unwrap_or(0),
        "detectedFaceCount": row["detectedFaceCount"].as_i64().unwrap_or(0)}))
}

fn eligible_faces(owner: &str) -> String {
    format!(
        r#"SELECT "asset_face"."id" AS "assetFaceId", "asset_face"."personGroupId"
        FROM "asset_face"
        INNER JOIN "asset" ON "asset"."id" = "asset_face"."assetId"
        WHERE "asset"."ownerId" = {owner}::uuid AND "asset"."deletedAt" IS NULL AND "asset"."isOffline" = false
          AND "asset"."visibility" IN ('archive', 'timeline')
          AND "asset_face"."deletedAt" IS NULL AND "asset_face"."isVisible" = true"#
    )
}

fn detected_faces(owner: &str) -> String {
    format!(
        r#"timeline_spaces AS (
          SELECT "spaceId" FROM shared_space_member WHERE "userId" = {owner}::uuid AND "showInTimeline" = true
        ),
        accessible_detected_faces AS (
          SELECT asset_face.id AS "assetFaceId", asset_face."assetId"
          FROM asset_face
          INNER JOIN asset ON asset.id = asset_face."assetId"
          WHERE asset_face."deletedAt" IS NULL AND asset_face."isVisible" = true AND asset."deletedAt" IS NULL
            AND asset."isOffline" = false AND asset.visibility IN ('archive', 'timeline') AND ({own})
        )"#,
        own = own_asset(owner)
    )
}

fn statistics_profiles(owner: &str) -> String {
    format!(
        r#"accessible_profiles AS (
          SELECT person_identity."identityId", person."isHidden", person.name, {person_kind} AS type
          FROM person
          INNER JOIN person_identity ON person_identity."personGroupId" = person."personGroupId"
          WHERE person."ownerId" = {owner}::uuid
            AND EXISTS (SELECT 1 FROM accessible_faces WHERE accessible_faces."identityId" = person_identity."identityId")
          UNION ALL
          SELECT shared_space_person."identityId", shared_space_person."isHidden",
            COALESCE(NULLIF(shared_space_person_alias.alias, ''), shared_space_person.name, '') AS name, shared_space_person.type
          FROM shared_space_person
          INNER JOIN timeline_spaces ON timeline_spaces."spaceId" = shared_space_person."spaceId"
          LEFT JOIN shared_space_person_alias ON shared_space_person_alias."personId" = shared_space_person.id
            AND shared_space_person_alias."userId" = {owner}::uuid
          WHERE shared_space_person."identityId" IS NOT NULL
            AND EXISTS (SELECT 1 FROM shared_space_person_face
              INNER JOIN asset_face AS profile_face ON profile_face.id = shared_space_person_face."assetFaceId"
              WHERE shared_space_person_face."personId" = shared_space_person.id
                AND profile_face."deletedAt" IS NULL AND profile_face."isVisible" = true)
            AND EXISTS (SELECT 1 FROM accessible_faces WHERE accessible_faces."identityId" = shared_space_person."identityId")
        )"#,
        person_kind = person_sidecar::kind("person"),
    )
}

/// `getPeopleFaceStatistics`.
pub async fn face_statistics(db: &mut imora_core::db::Db, auth: &AuthContext, dto: PersonSearch) -> ApiResult<Value> {
    if dto.closest_person_id.is_some() || dto.closest_asset_id.is_some() {
        return Err(ApiError::bad_request(
            "closestPersonId and closestAssetId are not supported for people face statistics",
        ));
    }
    let user = auth.user.id;
    let mut sql = Sql::default();
    let owner = sql.param(user);
    let minimum = minimum_faces(&owner);
    if dto.with_shared_spaces {
        require_no_timeline_spaces(db, user).await?;
        sql.push(&format!(
            r#"WITH {detected},
            accessible_faces AS (
              SELECT DISTINCT face_identity_face."identityId", accessible_detected_faces."assetFaceId", accessible_detected_faces."assetId"
              FROM accessible_detected_faces
              INNER JOIN face_identity_face ON face_identity_face."assetFaceId" = accessible_detected_faces."assetFaceId"
            ),
            identity_counts AS (
              SELECT accessible_faces."identityId", COUNT(DISTINCT accessible_faces."assetId") AS "visibleAssetCount"
              FROM accessible_faces GROUP BY accessible_faces."identityId"
            ),
            {profiles},
            identity_visibility AS (
              SELECT "identityId", bool_or("isHidden" = false) AS "hasVisibleProfile", bool_or("isHidden" = true) AS "hasHiddenProfile",
                bool_or(NULLIF(BTRIM(name), '') IS NOT NULL) AS "hasNamedProfile", bool_or(type = 'pet') AS "hasPetProfile",
                bool_or("isHidden" = false AND NULLIF(BTRIM(name), '') IS NOT NULL) AS "hasNamedVisibleProfile"
              FROM accessible_profiles GROUP BY "identityId"
            ),
            eligible_identities AS (
              SELECT identity_visibility."identityId", identity_visibility."hasVisibleProfile",
                identity_visibility."hasHiddenProfile", identity_visibility."hasNamedVisibleProfile"
              FROM identity_visibility
              INNER JOIN identity_counts ON identity_counts."identityId" = identity_visibility."identityId"
              WHERE identity_visibility."hasNamedProfile" = true OR identity_counts."visibleAssetCount" >= {minimum}
            ),
            face_classification AS (
              SELECT accessible_detected_faces."assetFaceId",
                bool_or(COALESCE(eligible_identities."hasVisibleProfile", false)) AS "isAssignedVisible",
                bool_or(COALESCE(eligible_identities."hasHiddenProfile", false)) AS "isAssignedHidden"
              FROM accessible_detected_faces
              LEFT JOIN accessible_faces ON accessible_faces."assetFaceId" = accessible_detected_faces."assetFaceId"
              LEFT JOIN eligible_identities ON eligible_identities."identityId" = accessible_faces."identityId"
              GROUP BY accessible_detected_faces."assetFaceId"
            )
            SELECT json_build_object(
              'detectedFaceCount', COUNT(DISTINCT "assetFaceId")::int,
              'assignedVisibleFaceCount', COUNT(DISTINCT "assetFaceId") FILTER (WHERE "isAssignedVisible" = true)::int,
              'namedVisiblePersonCount', (SELECT COUNT(*)::int FROM eligible_identities WHERE "hasNamedVisibleProfile" = true),
              'assignedHiddenFaceCount', COUNT(DISTINCT "assetFaceId") FILTER (WHERE "isAssignedVisible" = false AND "isAssignedHidden" = true)::int,
              'unassignedFaceCount', COUNT(DISTINCT "assetFaceId") FILTER (WHERE "isAssignedVisible" = false AND "isAssignedHidden" = false)::int)::text
            FROM face_classification"#,
            detected = detected_faces(&owner),
            profiles = statistics_profiles(&owner),
        ));
    } else {
        sql.push(&format!(
            r#"WITH "eligible_faces" AS ({eligible}),
            "person_face_counts" AS (
              SELECT "personGroupId" AS "personId", COUNT(DISTINCT "assetFaceId")::int AS "assetCount"
              FROM "eligible_faces" WHERE "personGroupId" IS NOT NULL GROUP BY "personGroupId"
            ),
            "detected_faces" AS (
              SELECT "eligible_faces"."assetFaceId", "person"."personGroupId" AS "personId",
                NULLIF(BTRIM("person"."name"), '') IS NOT NULL AS "isNamed",
                CASE WHEN "person"."personGroupId" IS NOT NULL
                  AND (NULLIF(BTRIM("person"."name"), '') IS NOT NULL OR "person_face_counts"."assetCount" >= {minimum})
                THEN "person"."isHidden" ELSE NULL END AS "isHidden"
              FROM "eligible_faces"
              LEFT JOIN "person" ON "person"."personGroupId" = "eligible_faces"."personGroupId" AND "person"."ownerId" = {owner}::uuid
              LEFT JOIN "person_face_counts" ON "person_face_counts"."personId" = "person"."personGroupId"
            )
            SELECT json_build_object(
              'detectedFaceCount', COUNT(DISTINCT "assetFaceId")::int,
              'assignedVisibleFaceCount', COUNT(DISTINCT "assetFaceId") FILTER (WHERE "isHidden" = false)::int,
              'namedVisiblePersonCount', COUNT(DISTINCT "personId") FILTER (WHERE "isHidden" = false AND "isNamed" = true)::int,
              'assignedHiddenFaceCount', COUNT(DISTINCT "assetFaceId") FILTER (WHERE "isHidden" = true)::int,
              'unassignedFaceCount', COUNT(DISTINCT "assetFaceId") FILTER (WHERE "isHidden" IS NULL)::int)::text
            FROM "detected_faces""#,
            eligible = eligible_faces(&owner),
        ));
    }
    let row = sql.json_row(db).await?.unwrap_or_default();
    let n = |key: &str| row[key].as_i64().unwrap_or(0);
    Ok(json!({
        "detectedFaceCount": n("detectedFaceCount"),
        "assignedVisibleFaceCount": n("assignedVisibleFaceCount"),
        "namedVisiblePersonCount": n("namedVisiblePersonCount"),
        "assignedHiddenFaceCount": n("assignedHiddenFaceCount"),
        "unassignedFaceCount": n("unassignedFaceCount")}))
}

/// a space profile the viewer reaches on their timeline, `getAccessibleProfileIdentityId`.
async fn space_profile_identity(db: &mut imora_core::db::Db, user: Uuid, profile: Uuid) -> ApiResult<Option<Uuid>> {
    let mut sql = Sql::default();
    let (user, profile) = (sql.param(user), sql.param(profile));
    sql.push(&format!(
        r#"SELECT shared_space_person."identityId" FROM shared_space_person
        INNER JOIN shared_space_member ON shared_space_member."spaceId" = shared_space_person."spaceId"
          AND shared_space_member."userId" = {user}::uuid AND shared_space_member."showInTimeline" = true
        WHERE shared_space_person.id = {profile}::uuid AND shared_space_person."identityId" IS NOT NULL
          AND shared_space_person."isHidden" = false
          AND EXISTS (SELECT 1 FROM shared_space_person_face
            INNER JOIN asset_face AS profile_face ON profile_face.id = shared_space_person_face."assetFaceId"
            WHERE shared_space_person_face."personId" = shared_space_person.id
              AND profile_face."deletedAt" IS NULL AND profile_face."isVisible" = true)
        LIMIT 1"#
    ));
    Ok(sql.uuids_column(db).await?.into_iter().next())
}

/// the person of a group a viewer without their own row reaches through a space: the row of an owner with faces
/// in the group, the oldest first.
async fn face_owner_person(db: &mut imora_core::db::Db, id: Uuid) -> ApiResult<Option<Value>> {
    let mut sql = Sql::default();
    let id = sql.param(id);
    sql.push(&format!(
        r#"select {} from "person" where "person"."personGroupId" = {id}::uuid
        order by exists (select from "asset_face" where "asset_face"."personGroupId" = "person"."personGroupId"
          and "asset_face"."ownerId" = "person"."ownerId") desc, "person"."createdAt", "person"."ownerId" limit 1"#,
        person_json(r#""person""#)
    ));
    sql.json_row(db).await
}

fn denied() -> ApiError {
    ApiError::bad_request("Not found or no person.read access")
}

/// `getById`.
pub async fn get(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    let user = auth.user.id;
    let granted = access::check(db, auth, Permission::PersonRead, &HashSet::from([id])).await?;
    if granted.contains(&id) {
        let person = match find_shared(db, user, id).await? {
            Some(person) => person,
            None => face_owner_person(db, id).await?.ok_or_else(|| ApiError::bad_request("Person not found"))?,
        };
        let mut response = map(&person);
        if let Some(identity) = uuid_of(&person["identityId"])
            && let Some(resolved) = hydrate(db, user, &[identity], None, false).await?.into_iter().next()
        {
            super::edit::overlay(&mut response, &resolved);
        }
        return Ok(response);
    }
    if let Some(identity) = space_profile_identity(db, user, id).await? {
        return hydrate(db, user, &[identity], None, false).await?.into_iter().next().ok_or_else(denied);
    }
    Err(denied())
}

/// `getStatistics` for one person.
pub async fn person_statistics(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Value> {
    let user = auth.user.id;
    let granted = access::check(db, auth, Permission::PersonRead, &HashSet::from([id])).await?;
    let identity = if granted.contains(&id) {
        let person = match find(db, user, id).await? {
            Some(person) => person,
            None => face_owner_person(db, id).await?.ok_or_else(|| ApiError::bad_request("Person not found"))?,
        };
        match uuid_of(&person["identityId"]) {
            Some(identity) => identity,
            None if person["ownerId"].as_str() != Some(&user.to_string()) => {
                return Err(ApiError::unsupported("statistics of people reached through a shared space"));
            }
            None => {
                // upstream's `getStatistics`: the viewer's faces of the group on their photos, their partners' and
                // those of albums shared with them.
                let mut sql = Sql::default();
                let (owner, group) = (sql.param(user), sql.param(id));
                sql.push(&format!(
                    r#"select json_build_object('assets', count(distinct("asset"."id")), 'faces', count(distinct("asset_face"."id")))::text
                    from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId"
                    where "asset"."visibility" = 'timeline' and "asset"."deletedAt" is null and "asset"."isOffline" = false
                      and {visible} and "asset_face"."personGroupId" = {group}::uuid"#,
                    visible = visible_face(&owner),
                ));
                let row = sql.json_row(db).await?.unwrap_or_default();
                return Ok(
                    json!({ "assets": row["assets"].as_i64().unwrap_or(0), "faces": row["faces"].as_i64().unwrap_or(0) }),
                );
            }
        }
    } else {
        space_profile_identity(db, user, id).await?.ok_or_else(denied)?
    };

    // `getAccessiblePersonStatistics`.
    require_no_timeline_spaces(db, user).await?;
    let mut sql = Sql::default();
    let (owner, identity) = (sql.param(user), sql.param(identity));
    sql.push(&format!(
        r#"WITH selected_faces AS (
          SELECT DISTINCT asset_face.id AS "faceId", asset_face."assetId"
          FROM face_identity_face
          INNER JOIN asset_face ON asset_face.id = face_identity_face."assetFaceId"
          INNER JOIN asset ON asset.id = asset_face."assetId"
          WHERE face_identity_face."identityId" = {identity}::uuid AND asset_face."deletedAt" IS NULL
            AND asset_face."isVisible" = true AND asset."deletedAt" IS NULL AND asset."isOffline" = false
            AND asset.visibility = 'timeline' AND {own}
        )
        SELECT json_build_object('assets', COUNT(DISTINCT "assetId")::int, 'faces', COUNT(DISTINCT "faceId")::int)::text
        FROM selected_faces"#,
        own = viewer_face(&owner),
    ));
    let row = sql.json_row(db).await?.unwrap_or_default();
    Ok(json!({ "assets": row["assets"].as_i64().unwrap_or(0), "faces": row["faces"].as_i64().unwrap_or(0) }))
}

/// the portrait `GET /people/:id/thumbnail` sends: the viewer's own, else one of an owner who shared the person with
/// them, upstream's `getForThumbnail`, else for a viewer through a space the face owner's. a portrait cropped from
/// a locked photo is refused, unless it is the viewer's own and their session is unlocked.
pub async fn thumbnail_path(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid) -> ApiResult<Option<String>> {
    let user = auth.user.id;
    let ids = HashSet::from([id]);
    let is_owner = !access::person_owner(db, user, &ids).await?.is_empty();
    if !is_owner && !access::person_space(db, user, &ids, false).await?.contains(&id) {
        return Err(denied());
    }
    let mut sql = Sql::default();
    let (group, viewer) = (sql.param(id), sql.param(user));
    sql.push(&format!(
        r#"select json_build_object('owner', "person"."ownerId", 'path', "person"."thumbnailPath")::text from "person"
        where "person"."personGroupId" = {group}::uuid and ("person"."ownerId" = {viewer}::uuid
          or exists (select from "person_user" where "person_user"."personGroupId" = "person"."personGroupId"
            and "person_user"."sharedById" = "person"."ownerId" and "person_user"."sharedWithId" = {viewer}::uuid)
          or not exists (select from "person" as "own" where "own"."personGroupId" = {group}::uuid and "own"."ownerId" = {viewer}::uuid))
        order by "person"."ownerId" = {viewer}::uuid desc, "person"."thumbnailPath" = '' asc,
          exists (select from "person_user" where "person_user"."personGroupId" = "person"."personGroupId"
            and "person_user"."sharedById" = "person"."ownerId" and "person_user"."sharedWithId" = {viewer}::uuid) desc,
          "person"."createdAt", "person"."ownerId""#
    ));
    let rows = sql.json_rows(db).await?;
    let own_path = rows.iter().find(|row| uuid_of(&row["owner"]) == Some(user)).and_then(|row| row["path"].as_str());
    let chosen = match own_path.filter(|path| !path.is_empty()) {
        Some(_) => rows.iter().find(|row| uuid_of(&row["owner"]) == Some(user)),
        None => rows
            .iter()
            .find(|row| uuid_of(&row["owner"]) != Some(user) && row["path"].as_str().is_some_and(|p| !p.is_empty())),
    };
    let Some(row) = chosen else { return Ok(None) };
    let owner = uuid_of(&row["owner"]).unwrap_or_default();
    let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
    if !(owner == user && elevated) && !access::person_unlocked_thumbnail(db, owner, id).await? {
        return Err(denied());
    }
    Ok(row["path"].as_str().map(str::to_string))
}

/// the faces a person's representative can be picked from, `getRepresentativeFaces`, of the viewer's person and
/// on photos the viewer sees.
pub fn representative_faces_sql(
    sql: &mut Sql,
    person: Uuid,
    viewer: Uuid,
    elevated: bool,
    face: Option<Uuid>,
) -> String {
    let (person, viewer) = (sql.param(person), sql.param(viewer));
    let face = face.map(|face| format!(r#" and "asset_face"."id" = {}::uuid"#, sql.param(face))).unwrap_or_default();
    let locked = if elevated || !face.is_empty() { "" } else { r#" and "asset"."visibility" != 'locked'"# };
    format!(
        r#"from "person"
        inner join "asset_face" on ("asset_face"."personGroupId" = "person"."personGroupId" or exists (
          select "face_identity_face"."assetFaceId" from "face_identity_face"
          where "face_identity_face"."assetFaceId" = "asset_face"."id" and "face_identity_face"."identityId" = {identity}))
        inner join "asset" on "asset"."id" = "asset_face"."assetId"
        where "person"."personGroupId" = {person}::uuid and "person"."ownerId" = {viewer}::uuid{face}
          and "asset_face"."deletedAt" is null and {scope}
          and "asset_face"."isVisible" = true and "asset"."deletedAt" is null and "asset"."isOffline" = false
          and not exists (select "face_identity_face"."assetFaceId" from "face_identity_face"
            where "face_identity_face"."assetFaceId" = "asset_face"."id"
              and face_identity_face."identityId" IS DISTINCT FROM {identity}){locked}"#,
        identity = person_sidecar::identity_id(r#""person""#),
        scope = viewer_face(&viewer),
    )
}

/// `getFacesForPicker`.
pub async fn faces(db: &mut imora_core::db::Db, auth: &AuthContext, id: Uuid, dto: FacePage) -> ApiResult<Value> {
    access::require(db, auth, Permission::PersonRead, &[id]).await?;
    let Some(person) = find(db, auth.user.id, id).await? else {
        return Err(ApiError::unsupported("faces of people reached through a shared space"));
    };
    let elevated = auth.session.as_ref().is_some_and(|s| s.has_elevated_permission);
    let mut sql = Sql::default();
    let from = representative_faces_sql(&mut sql, id, auth.user.id, elevated, None);
    let (limit, offset) = (sql.param(dto.size + 1), sql.param((dto.page - 1) * dto.size));
    sql.push(&format!(
        r#"select json_build_object('id', "asset_face"."id", 'assetId', "asset_face"."assetId",
          'imageHeight', "asset_face"."imageHeight", 'imageWidth', "asset_face"."imageWidth",
          'boundingBoxX1', "asset_face"."boundingBoxX1", 'boundingBoxX2', "asset_face"."boundingBoxX2",
          'boundingBoxY1', "asset_face"."boundingBoxY1", 'boundingBoxY2', "asset_face"."boundingBoxY2",
          'sourceType', "asset_face"."sourceType", 'fileCreatedAt', {created})::text
        {from}
        order by "asset"."fileCreatedAt" desc, "asset_face"."id" limit {limit}::int offset {offset}::int"#,
        created = iso_sql(r#""asset"."fileCreatedAt""#),
    ));
    let mut rows = sql.json_rows(db).await?;
    let has_next_page = rows.len() as i64 > dto.size;
    rows.truncate(dto.size as usize);
    let representative = person["faceAssetId"].clone();
    let faces: Vec<Value> = rows
        .into_iter()
        .map(|mut face| {
            if face["fileCreatedAt"].is_null() {
                face.as_object_mut().map(|f| f.shift_remove("fileCreatedAt"));
            }
            let is_representative = face["id"] == representative;
            face["isRepresentative"] = json!(is_representative);
            face
        })
        .collect();
    Ok(json!({ "faces": faces, "hasNextPage": has_next_page }))
}
