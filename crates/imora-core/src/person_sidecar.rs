/// `personIdentityId`.
pub fn identity_id(alias: &str) -> String {
    format!(
        r#"(SELECT "person_identity"."identityId" FROM "person_identity" WHERE "person_identity"."personGroupId" = {alias}."personGroupId")"#
    )
}

/// `personIsPet`: a person is a pet exactly when its group has a `person_pet` row.
pub fn is_pet(alias: &str) -> String {
    format!(r#"EXISTS (SELECT FROM "person_pet" WHERE "person_pet"."personGroupId" = {alias}."personGroupId")"#)
}

/// `personType`.
pub fn kind(alias: &str) -> String {
    format!(r#"(CASE WHEN {} THEN 'pet' ELSE 'person' END)"#, is_pet(alias))
}

/// `personSpecies`.
pub fn species(alias: &str) -> String {
    format!(
        r#"(SELECT "person_pet"."species" FROM "person_pet" WHERE "person_pet"."personGroupId" = {alias}."personGroupId")"#
    )
}

/// `personSidecarColumns`, to add next to `{alias}.*`.
pub fn columns(alias: &str) -> String {
    format!(r#"{} AS "identityId", {} AS "type", {} AS "species""#, identity_id(alias), kind(alias), species(alias))
}

/// `setPersonIdentity`: links the person of a group to an identity, or unlinks it on `None`. a
/// link left by a person deleted ahead of its group still holds the owner and identity key, so it
/// is cleared first. the arguments are sql expressions.
pub fn set_identity(group: &str, identity: Option<&str>) -> String {
    let Some(identity) = identity else {
        return format!(r#"DELETE FROM "person_identity" WHERE "personGroupId" = {group}"#);
    };
    format!(
        r#"WITH "target" AS (SELECT "personGroupId", "ownerId" FROM "person" WHERE "personGroupId" = {group}),
        "cleared" AS (
          DELETE FROM "person_identity" USING "target"
          WHERE "person_identity"."identityId" = {identity} AND "person_identity"."ownerId" = "target"."ownerId"
            AND NOT EXISTS (SELECT FROM "person" WHERE "person"."personGroupId" = "person_identity"."personGroupId")
          RETURNING 1
        )
        INSERT INTO "person_identity" ("personGroupId", "ownerId", "identityId")
        SELECT "personGroupId", "ownerId", {identity} FROM "target" WHERE (SELECT count(*) FROM "cleared") >= 0
        ON CONFLICT ("personGroupId") DO UPDATE SET "identityId" = "excluded"."identityId""#
    )
}

/// `clearOrphanPersonIdentities`: the links of people already deleted to these identities.
pub fn clear_orphan_identities(identities: &str) -> String {
    format!(
        r#"DELETE FROM "person_identity" WHERE "identityId" = ANY({identities})
          AND NOT EXISTS (SELECT FROM "person" WHERE "person"."personGroupId" = "person_identity"."personGroupId")"#
    )
}

/// `writePersonSidecars` with `type: 'pet'`: the group gets its `person_pet` row, a given species
/// replaces the stored one.
pub fn set_pet(group: &str, species: Option<&str>) -> String {
    match species {
        Some(species) => format!(
            r#"INSERT INTO "person_pet" ("personGroupId", "species") VALUES ({group}, {species})
              ON CONFLICT ("personGroupId") DO UPDATE SET "species" = "excluded"."species""#
        ),
        None => format!(
            r#"INSERT INTO "person_pet" ("personGroupId", "species") VALUES ({group}, NULL) ON CONFLICT DO NOTHING"#
        ),
    }
}
