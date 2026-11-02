//! person sharing, immich's `person_user`: an owner gives another user of their cluster group a person in a
//! role. the recipient gets a person row of their own in the group, made by the table's insert trigger, so
//! sharing a person never shares its photos.

use serde_json::{Value, json};
use uuid::Uuid;

use imora_core::{
    access::{self, Permission},
    auth::AuthContext,
    db::raw::{Sql, iso_sql},
    dto::email_avatar_color,
    error::{ApiError, ApiResult},
    http::{Dto, Validator},
};

pub const ROLES: [&str; 3] = ["read", "write", "admin"];

/// the columns of `columns.user`, as json.
fn user_json(table: &str) -> String {
    format!(
        r#"'id', {t}."id", 'name', {t}."name", 'email', {t}."email", 'avatarColor', {t}."avatarColor",
          'profileImagePath', {t}."profileImagePath", 'profileChangedAt', {changed}"#,
        t = table,
        changed = iso_sql(&format!(r#"{table}."profileChangedAt""#)),
    )
}

/// upstream's `withSharing` for the viewer's person `table`: `otherPeople`, the people other owners shared with
/// the viewer in the group with their names, `sharedBy`, who shared it with the viewer, and `sharedWith`, who
/// the viewer shared it with. json object fields, `viewer` is an sql expression.
pub fn sharing_fields(table: &str, viewer: &str) -> String {
    sharing(table, viewer).map(|(name, query)| format!("'{name}', {query}")).join(",\n        ")
}

/// [`sharing_fields`] as columns, to add next to `{table}.*`.
pub fn sharing_columns(table: &str, viewer: &str) -> String {
    sharing(table, viewer).map(|(name, query)| format!(r#"{query} as "{name}""#)).join(", ")
}

fn sharing(table: &str, viewer: &str) -> [(&'static str, String); 3] {
    let user = user_json(r#""user""#);
    [
        (
            "otherPeople",
            format!(
                r#"(select coalesce(json_agg(json_build_object('sharedById', "person_user"."sharedById",
                  'name', "other"."name", 'birthDate', to_char("other"."birthDate", 'YYYY-MM-DD'), 'role', "person_user"."role")), '[]')
                from "person" as "other"
                inner join "person_user" on "person_user"."personGroupId" = "other"."personGroupId"
                  and "person_user"."sharedById" = "other"."ownerId" and "person_user"."sharedWithId" = {viewer}::uuid
                where "other"."personGroupId" = {table}."personGroupId")"#
            ),
        ),
        (
            "sharedBy",
            format!(
                r#"(select coalesce(json_agg(json_build_object({user}, 'role', "person_user"."role") order by "user"."name"), '[]')
                from "person_user" inner join "user" on "user"."id" = "person_user"."sharedById" and "user"."deletedAt" is null
                where "person_user"."personGroupId" = {table}."personGroupId" and "person_user"."sharedWithId" = {viewer}::uuid)"#
            ),
        ),
        (
            "sharedWith",
            format!(
                r#"(select coalesce(json_agg(json_build_object({user}, 'role', "person_user"."role") order by "user"."name"), '[]')
                from "person_user" inner join "user" on "user"."id" = "person_user"."sharedWithId" and "user"."deletedAt" is null
                where "person_user"."personGroupId" = {table}."personGroupId" and "person_user"."sharedById" = {viewer}::uuid)"#
            ),
        ),
    ]
}

/// `mapUser`: the avatar color falls back to the one gallery derives from the email.
pub fn map_user(user: &Value) -> Value {
    let email = user["email"].as_str().unwrap_or_default();
    let color = user["avatarColor"].as_str().map_or_else(|| email_avatar_color(email).to_string(), str::to_string);
    let mut out = json!({
        "id": user["id"],
        "email": user["email"],
        "name": user["name"],
        "profileImagePath": user["profileImagePath"],
        "avatarColor": color,
        "profileChangedAt": user["profileChangedAt"],
    });
    if let Some(role) = user.get("role") {
        out["role"] = role.clone();
    }
    out
}

/// `mapPerson`'s sharing arrays, with the users mapped.
pub fn map_sharing(person: &mut Value) {
    for key in ["sharedBy", "sharedWith"] {
        if let Some(users) = person.get_mut(key).and_then(Value::as_array_mut) {
            for user in users.iter_mut() {
                *user = map_user(user);
            }
        }
    }
}

/// `PersonUsersSearchDto`.
pub struct PersonUsersSearch {
    person_id: Option<Uuid>,
    direction: Option<String>,
    shared_by_id: Option<Uuid>,
    shared_with_id: Option<Uuid>,
    role: Option<String>,
}

impl Dto for PersonUsersSearch {
    fn validate(v: &mut Validator) -> Self {
        Self {
            person_id: v.optional_uuid("personId"),
            direction: v.optional_enum("direction", &["shared-by", "shared-with"]),
            shared_by_id: v.optional_uuid("sharedById"),
            shared_with_id: v.optional_uuid("sharedWithId"),
            role: v.optional_enum("role", &ROLES),
        }
    }
}

/// `PersonService.getUsersForPeople`, `searchPeopleUsers`.
pub async fn users(db: &mut imora_core::db::Db, auth: &AuthContext, dto: PersonUsersSearch) -> ApiResult<Value> {
    let mut sql = Sql::default();
    let user = sql.param(auth.user.id);
    let mut filters = Vec::new();
    if let Some(person) = dto.person_id {
        filters.push(format!(r#""person_user"."personGroupId" = {}::uuid"#, sql.param(person)));
    }
    if let Some(with) = dto.shared_with_id {
        filters.push(format!(r#""person_user"."sharedWithId" = {}::uuid"#, sql.param(with)));
    }
    if let Some(by) = dto.shared_by_id {
        filters.push(format!(r#""person_user"."sharedById" = {}::uuid"#, sql.param(by)));
    }
    if let Some(role) = &dto.role {
        filters.push(format!(r#""person_user"."role" = {}::person_user_role_enum"#, sql.param(role)));
    }
    filters.push(match dto.direction.as_deref() {
        None => {
            format!(r#"("person_user"."sharedById" = {user}::uuid or "person_user"."sharedWithId" = {user}::uuid)"#)
        }
        Some("shared-by") => format!(r#""person_user"."sharedById" = {user}::uuid"#),
        Some(_) => format!(r#""person_user"."sharedWithId" = {user}::uuid"#),
    });
    sql.push(&format!(
        r#"select json_build_object('personId', "person_user"."personGroupId", 'sharedById', "person_user"."sharedById",
          'sharedWithId', "person_user"."sharedWithId", 'role', "person_user"."role",
          'sharedBy', (select json_build_object({by}) from "user" where "user"."id" = "person_user"."sharedById"),
          'sharedWith', (select json_build_object({with}) from "user" where "user"."id" = "person_user"."sharedWithId"))::text
        from "person_user" where {}"#,
        filters.join(" and "),
        by = user_json(r#""user""#),
        with = user_json(r#""user""#),
    ));
    let rows = sql.json_rows(db).await?;
    Ok(Value::Array(
        rows.into_iter()
            .map(|row| {
                json!({
                    "personId": row["personId"],
                    "sharedById": row["sharedById"],
                    "sharedWithId": row["sharedWithId"],
                    "sharedBy": map_user(&row["sharedBy"]),
                    "sharedWith": map_user(&row["sharedWith"]),
                    "role": row["role"],
                })
            })
            .collect(),
    ))
}

/// `PeopleUsersUpsertDto`.
pub struct PeopleUsersUpsert {
    person_ids: Option<Vec<Uuid>>,
    shared_with_ids: Vec<Uuid>,
    role: String,
}

/// `uniqueIds`: uuids, each once.
fn unique_ids(v: &mut Validator, key: &str, optional: bool) -> Option<Vec<Uuid>> {
    let ids = v.uuid_list(key, optional)?;
    let unique = ids.iter().collect::<std::collections::HashSet<_>>().len() == ids.len();
    v.refine(key, unique, "Must contain unique values");
    Some(ids)
}

impl Dto for PeopleUsersUpsert {
    fn validate(v: &mut Validator) -> Self {
        let person_ids = unique_ids(v, "personIds", true);
        let kind = v.optional_enum("type", &["everyone"]);
        let shared_with_ids = unique_ids(v, "sharedWithIds", false).unwrap_or_default();
        let role = v.enum_value("role", &ROLES);
        if person_ids.is_none() && kind.is_none() {
            v.refine("personIds", false, "Either personIds or type must be provided");
        }
        Self { person_ids, shared_with_ids, role }
    }
}

/// `PersonService.upsertPeopleUsers`: shares the people, or with `type: everyone` every person of the caller,
/// with users of the caller's cluster group. a share that exists takes the new role.
pub async fn upsert(db: &mut imora_core::db::Db, auth: &AuthContext, dto: PeopleUsersUpsert) -> ApiResult<()> {
    let me = auth.user.id;
    if dto.shared_with_ids.contains(&me) {
        return Err(ApiError::bad_request("Cannot share a person with yourself"));
    }
    if let Some(ids) = &dto.person_ids {
        let people: Vec<(Uuid, Uuid)> = ids.iter().map(|id| (*id, me)).collect();
        access::require_person(db, auth, Permission::PersonUpdate, &people).await?;
    }

    let mut sql = Sql::default();
    let user = sql.param(me);
    sql.push(&format!(
        r#"select "user"."id" from "user" where "user"."deletedAt" is null
          and "user"."clusterGroupId" = (select "clusterGroupId" from "user" where "id" = {user}::uuid)"#
    ));
    let members = sql.uuids_column(db).await?;
    if dto.shared_with_ids.iter().any(|id| !members.contains(id)) {
        return Err(ApiError::bad_request("All users must be in the same cluster group"));
    }
    if dto.shared_with_ids.is_empty() {
        return Ok(());
    }

    let mut sql = Sql::default();
    let (owner, with, role) = (sql.param(me), sql.uuids(&dto.shared_with_ids), sql.param(&dto.role));
    let people = match &dto.person_ids {
        Some(ids) if ids.is_empty() => return Ok(()),
        Some(ids) => format!(r#" and "person"."personGroupId" = any({})"#, sql.uuids(ids)),
        None => String::new(),
    };
    sql.push(&format!(
        r#"insert into "person_user" ("personGroupId", "sharedById", "sharedWithId", "role")
        select "person"."personGroupId", "person"."ownerId", "shared"."sharedWithId", {role}::person_user_role_enum
        from "person" cross join unnest({with}) as "shared"("sharedWithId")
        where "person"."ownerId" = {owner}::uuid{people}
        on conflict ("personGroupId", "sharedById", "sharedWithId") do update set "role" = "excluded"."role""#
    ));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}

/// one entry of `PersonUsersDeleteDto`, a json array.
pub struct PersonUserDelete {
    person_id: Uuid,
    shared_with_id: Uuid,
    shared_by_id: Option<Uuid>,
}

impl Dto for PersonUserDelete {
    fn validate(v: &mut Validator) -> Self {
        Self {
            person_id: v.uuid("personId"),
            shared_with_id: v.uuid("sharedWithId"),
            shared_by_id: v.optional_uuid("sharedById"),
        }
    }
}

/// `PersonUsersDeleteDto`, validated item by item.
pub fn parse_deletes(body: Option<&Value>) -> ApiResult<Vec<PersonUserDelete>> {
    let Some(Value::Array(items)) = body else {
        return Err(imora_core::http::validate::failed(vec![imora_core::http::validate::invalid_type_issue(
            "array",
            json!([]),
            body,
        )]));
    };
    items.iter().map(|item| imora_core::http::validate::parse::<PersonUserDelete>(Some(item))).collect()
}

/// `PersonService.removeUsersFromPeople`. upstream checks the access of the given sharer but always deletes the
/// caller's own shares, a recipient with admin on a person cannot remove the sharer's other shares.
pub async fn remove(db: &mut imora_core::db::Db, auth: &AuthContext, items: Vec<PersonUserDelete>) -> ApiResult<()> {
    let me = auth.user.id;
    let people: Vec<(Uuid, Uuid)> = items.iter().map(|i| (i.person_id, i.shared_by_id.unwrap_or(me))).collect();
    access::require_person(db, auth, Permission::PersonUpdate, &people).await?;
    if items.is_empty() {
        return Ok(());
    }
    let groups: Vec<Uuid> = items.iter().map(|i| i.person_id).collect();
    let with: Vec<Uuid> = items.iter().map(|i| i.shared_with_id).collect();
    let mut sql = Sql::default();
    let (groups, with, me) = (sql.uuids(&groups), sql.uuids(&with), sql.param(me));
    sql.push(&format!(
        r#"delete from "person_user" where exists (
          select from unnest({groups}, {with}) as "people"("personGroupId", "sharedWithId")
          where "people"."personGroupId" = "person_user"."personGroupId" and "people"."sharedWithId" = "person_user"."sharedWithId")
        and "person_user"."sharedById" = {me}::uuid"#
    ));
    sql.try_execute(db).await.map_err(ApiError::internal)?;
    Ok(())
}
