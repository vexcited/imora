use futures_util::future::BoxFuture;
use tokio_postgres::Client;

use super::{Context, exec};

type Result = anyhow::Result<()>;

/// `clusterGroupsApplied`: upstream's `ClusterGroups` dropped `person.id` for `person.personGroupId`. it ran
/// before every fork migration on a database gallery took over from immich.
async fn cluster_groups_applied(client: &Client) -> anyhow::Result<bool> {
    let row = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns
               WHERE table_schema = current_schema() AND table_name = 'person' AND column_name = 'personGroupId')",
            &[],
        )
        .await?;
    Ok(row.get(0))
}

/// `personKeyTarget`: the table a fork face review key references, quoted like `sql.table`.
async fn person_key_target(client: &Client) -> anyhow::Result<&'static str> {
    Ok(if cluster_groups_applied(client).await? { "\"person_group\"" } else { "\"person\"" })
}

pub(super) fn admin_scoped_classification<'a>(client: &'a Client, _: &'a Context) -> BoxFuture<'a, Result> {
    Box::pin(async move {
        let admin = client
            .query_opt(r#"SELECT "id" FROM "user" WHERE "isAdmin" = true ORDER BY "createdAt" ASC LIMIT 1"#, &[])
            .await?;
        if let Some(admin) = admin {
            let id: uuid::Uuid = admin.get(0);
            client
                .execute(
                    r#"UPDATE "classification_category" cc
      SET "name" = cc."name" || ' (' || u."name" || ')'
      FROM "user" u
      WHERE cc."userId" = u."id"
        AND cc."userId" != $1
        AND EXISTS (
          SELECT 1 FROM "classification_category" admin_cc
          WHERE admin_cc."userId" = $2
            AND admin_cc."name" = cc."name"
        )"#,
                    &[&id, &id],
                )
                .await?;
            client
                .execute(r#"UPDATE "classification_category" SET "userId" = $1 WHERE "userId" != $2"#, &[&id, &id])
                .await?;
        }
        exec(
            client,
            r#"ALTER TABLE "classification_category" DROP COLUMN "tagId";
ALTER TABLE "classification_category" DROP CONSTRAINT "classification_category_userId_name_uq";
ALTER TABLE "classification_category" DROP COLUMN "userId";
ALTER TABLE "classification_category" ADD CONSTRAINT "classification_category_name_uq" UNIQUE ("name");"#,
        )
        .await
    })
}

/// the categories with prompts become the `classification` key of the system config.
pub(super) fn move_classification_to_config<'a>(client: &'a Client, _: &'a Context) -> BoxFuture<'a, Result> {
    Box::pin(async move {
        let row = client
            .query_one(
                r#"WITH "categories" AS (
    SELECT c.name, c.similarity, c.action, c.enabled,
           array_remove(array_agg(p.prompt ORDER BY p."createdAt"), NULL) AS prompts
    FROM classification_category c
    LEFT JOIN classification_prompt_embedding p ON p."categoryId" = c.id
    GROUP BY c.id, c.name, c.similarity, c.action, c.enabled
  )
  SELECT count(*), jsonb_agg(jsonb_build_object('name', name, 'prompts', prompts, 'similarity', similarity,
      'action', action, 'enabled', enabled) ORDER BY name) FILTER (WHERE cardinality(prompts) > 0)
  FROM "categories""#,
                &[],
            )
            .await?;
        let (total, categories): (i64, Option<serde_json::Value>) = (row.get(0), row.get(1));
        let valid = categories.as_ref().and_then(|c| c.as_array()).map_or(0, Vec::len);
        if total as usize > valid {
            tracing::info!(
                "Classification migration: skipping {} category(ies) with no prompts",
                total as usize - valid
            );
        }
        if let Some(categories) = categories {
            let config = serde_json::json!({ "classification": { "enabled": true, "categories": categories } });
            client
                .execute(
                    r#"INSERT INTO system_metadata (key, value) VALUES ('system-config', $1)
  ON CONFLICT (key) DO UPDATE SET value = CASE WHEN jsonb_typeof(system_metadata.value) = 'object'
    THEN system_metadata.value ELSE '{}'::jsonb END || EXCLUDED.value"#,
                    &[&config],
                )
                .await?;
            tracing::info!("Classification migration: migrated {valid} category(ies) to system config");
        }
        exec(
            client,
            "DROP TABLE IF EXISTS classification_prompt_embedding;
DROP TABLE IF EXISTS classification_category;
DELETE FROM migration_overrides WHERE name = 'trigger_classification_category_updatedAt';",
        )
        .await
    })
}

pub(super) fn add_face_identities<'a>(client: &'a Client, _: &'a Context) -> BoxFuture<'a, Result> {
    Box::pin(async move {
        exec(client, FACE_IDENTITIES).await?;
        // upstream's `ClusterGroups` already renamed the column and indexes it.
        if !cluster_groups_applied(client).await? {
            exec(client, FACE_IDENTITIES_PERSON_ID).await?;
        }
        exec(client, FACE_IDENTITIES_SPACES).await
    })
}

pub(super) fn reconcile_face_identity_index_overrides<'a>(client: &'a Client, _: &'a Context) -> BoxFuture<'a, Result> {
    Box::pin(async move {
        let person_id_index = !cluster_groups_applied(client).await?;
        exec(client, RECONCILE_INDEXES).await?;
        if person_id_index {
            exec(client, RECONCILE_PERSON_ID_INDEX).await?;
        }
        exec(client, RECONCILE_SPACE_INDEXES).await?;
        exec(client, RECONCILE_OVERRIDES).await?;
        if person_id_index {
            exec(client, RECONCILE_PERSON_ID_OVERRIDE).await?;
        }
        exec(client, RECONCILE_SPACE_OVERRIDES).await
    })
}

pub(super) fn add_face_repair_decline<'a>(client: &'a Client, _: &'a Context) -> BoxFuture<'a, Result> {
    Box::pin(async move {
        let sql = include_str!("gallery/1781000000000-AddFaceRepairDecline.sql");
        exec(client, &sql.replace("${personTable}", person_key_target(client).await?)).await
    })
}

pub(super) fn create_pet_search_table<'a>(client: &'a Client, context: &'a Context) -> BoxFuture<'a, Result> {
    Box::pin(async move {
        exec(
            client,
            r#"CREATE TABLE "pet_search" (
    "faceId" uuid NOT NULL,
    "embedding" vector(512) NOT NULL,
    CONSTRAINT "pet_search_pkey" PRIMARY KEY ("faceId"),
    CONSTRAINT "pet_search_faceId_fkey" FOREIGN KEY ("faceId") REFERENCES "asset_face" ("id") ON UPDATE NO ACTION ON DELETE CASCADE
  )"#,
        )
        .await?;
        // `vectorIndexQuery` for the extension gallery would pick.
        let index = if context.vector_extension == "vchord" {
            "
        CREATE INDEX IF NOT EXISTS pet_index ON pet_search USING vchordrq (embedding vector_cosine_ops) WITH (options = $$
        residual_quantization = false
        [build.internal]
        lists = [1]
        spherical_centroids = true
        build_threads = 4
        sampling_factor = 1024
        $$)"
        } else {
            "
        CREATE INDEX IF NOT EXISTS pet_index ON pet_search
        USING hnsw (embedding vector_cosine_ops)
        WITH (ef_construction = 300, m = 16)"
        };
        exec(client, index).await?;
        exec(
            client,
            r#"INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_pet_index', '{"sql":"CREATE INDEX \"pet_index\" ON \"pet_search\" USING hnsw (embedding vector_cosine_ops) WITH (ef_construction = 300, m = 16);","name":"pet_index","type":"index"}'::jsonb);"#,
        )
        .await
    })
}

pub(super) fn add_face_person_verdict<'a>(client: &'a Client, _: &'a Context) -> BoxFuture<'a, Result> {
    Box::pin(async move {
        let sql = include_str!("gallery/1787000000000-AddFacePersonVerdict.sql");
        exec(client, &sql.replace("${personTable}", person_key_target(client).await?)).await
    })
}

/// clears the way for upstream's `ClusterGroups`, which drops the `person_pkey` these keys depend on.
pub(super) fn drop_person_fks_before_cluster_groups<'a>(client: &'a Client, _: &'a Context) -> BoxFuture<'a, Result> {
    Box::pin(async move {
        if cluster_groups_applied(client).await? {
            return Ok(());
        }
        exec(client, PERSON_FKS).await
    })
}

pub(super) fn repoint_face_review_to_person_group<'a>(client: &'a Client, _: &'a Context) -> BoxFuture<'a, Result> {
    Box::pin(async move {
        let row = client
            .query_one(
                r#"SELECT count(*)::text AS count
    FROM (SELECT "personGroupId" FROM "person" GROUP BY "personGroupId" HAVING count(*) > 1) AS d;"#,
                &[],
            )
            .await?;
        let count: i64 = row.get::<_, String>(0).parse()?;
        if count > 0 {
            anyhow::bail!(
                "Cannot enforce one person per person_group: {count} group(s) hold multiple person rows. This instance has multi-user cluster groups, which Gallery does not support."
            );
        }
        exec(client, include_str!("gallery/1791000000000-RepointFaceReviewToPersonGroup.sql")).await
    })
}

const FACE_IDENTITIES: &str = r#"CREATE TABLE "face_identity" (
      "id" uuid NOT NULL DEFAULT immich_uuid_v7(),
      "type" character varying NOT NULL DEFAULT 'person',
      "representativeFaceId" uuid,
      "createdAt" timestamp with time zone NOT NULL DEFAULT now(),
      "updatedAt" timestamp with time zone NOT NULL DEFAULT now(),
      "updateId" uuid NOT NULL DEFAULT immich_uuid_v7(),
      CONSTRAINT "face_identity_pkey" PRIMARY KEY ("id"),
      CONSTRAINT "face_identity_type_chk" CHECK ("type" IN ('person', 'pet')),
      CONSTRAINT "face_identity_representativeFaceId_fkey" FOREIGN KEY ("representativeFaceId") REFERENCES "asset_face" ("id") ON DELETE SET NULL
    );

CREATE INDEX "face_identity_updateId_idx" ON "face_identity" ("updateId");

CREATE INDEX "face_identity_representativeFaceId_idx" ON "face_identity" ("representativeFaceId") WHERE "representativeFaceId" IS NOT NULL;

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_face_identity_representativeFaceId_idx', '{"type":"index","name":"face_identity_representativeFaceId_idx","sql":"CREATE INDEX \"face_identity_representativeFaceId_idx\" ON \"face_identity\" (\"representativeFaceId\") WHERE \"representativeFaceId\" IS NOT NULL;"}'::jsonb);

CREATE OR REPLACE TRIGGER "face_identity_updatedAt"
    BEFORE UPDATE ON "face_identity"
    FOR EACH ROW
    EXECUTE FUNCTION updated_at();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_face_identity_updatedAt', '{"type":"trigger","name":"face_identity_updatedAt","sql":"CREATE OR REPLACE TRIGGER \"face_identity_updatedAt\"\n  BEFORE UPDATE ON \"face_identity\"\n  FOR EACH ROW\n  EXECUTE FUNCTION updated_at();"}'::jsonb);

CREATE TABLE "face_identity_face" (
      "assetFaceId" uuid NOT NULL,
      "identityId" uuid NOT NULL,
      "source" character varying NOT NULL DEFAULT 'owner-person',
      "confidence" double precision,
      "createdAt" timestamp with time zone NOT NULL DEFAULT now(),
      "updatedAt" timestamp with time zone NOT NULL DEFAULT now(),
      "updateId" uuid NOT NULL DEFAULT immich_uuid_v7(),
      CONSTRAINT "face_identity_face_pkey" PRIMARY KEY ("assetFaceId"),
      CONSTRAINT "face_identity_face_assetFaceId_fkey" FOREIGN KEY ("assetFaceId") REFERENCES "asset_face" ("id") ON DELETE CASCADE,
      CONSTRAINT "face_identity_face_identityId_fkey" FOREIGN KEY ("identityId") REFERENCES "face_identity" ("id") ON DELETE CASCADE,
      CONSTRAINT "face_identity_face_source_chk" CHECK ("source" IN ('owner-person', 'ml', 'backfill', 'shared-space-evidence', 'manual', 'import'))
    );

CREATE INDEX "face_identity_face_identityId_assetFaceId_idx" ON "face_identity_face" ("identityId", "assetFaceId");

CREATE INDEX "face_identity_face_updateId_idx" ON "face_identity_face" ("updateId");

CREATE OR REPLACE TRIGGER "face_identity_face_updatedAt"
    BEFORE UPDATE ON "face_identity_face"
    FOR EACH ROW
    EXECUTE FUNCTION updated_at();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_face_identity_face_updatedAt', '{"type":"trigger","name":"face_identity_face_updatedAt","sql":"CREATE OR REPLACE TRIGGER \"face_identity_face_updatedAt\"\n  BEFORE UPDATE ON \"face_identity_face\"\n  FOR EACH ROW\n  EXECUTE FUNCTION updated_at();"}'::jsonb);

ALTER TABLE "person" ADD COLUMN "identityId" uuid REFERENCES "face_identity" ("id") ON DELETE SET NULL;

CREATE INDEX "person_identityId_idx" ON "person" ("identityId") WHERE "identityId" IS NOT NULL;

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_person_identityId_idx', '{"type":"index","name":"person_identityId_idx","sql":"CREATE INDEX \"person_identityId_idx\" ON \"person\" (\"identityId\") WHERE \"identityId\" IS NOT NULL;"}'::jsonb);

CREATE UNIQUE INDEX "person_ownerId_identityId_key" ON "person" ("ownerId", "identityId") WHERE "identityId" IS NOT NULL;

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_person_ownerId_identityId_key', '{"type":"index","name":"person_ownerId_identityId_key","sql":"CREATE UNIQUE INDEX \"person_ownerId_identityId_key\" ON \"person\" (\"ownerId\", \"identityId\") WHERE \"identityId\" IS NOT NULL;"}'::jsonb);"#;

const FACE_IDENTITIES_PERSON_ID: &str = r#"CREATE INDEX IF NOT EXISTS "asset_face_personId_idx" ON "asset_face" ("personId") WHERE "personId" IS NOT NULL;

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_asset_face_personId_idx', '{"type":"index","name":"asset_face_personId_idx","sql":"CREATE INDEX \"asset_face_personId_idx\" ON \"asset_face\" (\"personId\") WHERE \"personId\" IS NOT NULL;"}'::jsonb);"#;

const FACE_IDENTITIES_SPACES: &str = r#"ALTER TABLE "shared_space_person" ADD COLUMN "identityId" uuid REFERENCES "face_identity" ("id") ON DELETE SET NULL;

ALTER TABLE "shared_space_person" ADD COLUMN "nameSource" character varying NOT NULL DEFAULT 'none';

ALTER TABLE "shared_space_person" ADD COLUMN "nameSourceProfileType" character varying;

ALTER TABLE "shared_space_person" ADD COLUMN "nameSourceProfileId" uuid;

ALTER TABLE "shared_space_person" ADD COLUMN "nameSourceUpdatedAt" timestamp with time zone;

ALTER TABLE "shared_space_person" ADD COLUMN "birthDateSource" character varying NOT NULL DEFAULT 'none';

ALTER TABLE "shared_space_person" ADD COLUMN "birthDateSourceProfileType" character varying;

ALTER TABLE "shared_space_person" ADD COLUMN "birthDateSourceProfileId" uuid;

ALTER TABLE "shared_space_person" ADD COLUMN "birthDateSourceUpdatedAt" timestamp with time zone;

CREATE UNIQUE INDEX "shared_space_person_spaceId_identityId_key" ON "shared_space_person" ("spaceId", "identityId") WHERE "identityId" IS NOT NULL;

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_shared_space_person_spaceId_identityId_key', '{"type":"index","name":"shared_space_person_spaceId_identityId_key","sql":"CREATE UNIQUE INDEX \"shared_space_person_spaceId_identityId_key\" ON \"shared_space_person\" (\"spaceId\", \"identityId\") WHERE \"identityId\" IS NOT NULL;"}'::jsonb);

CREATE INDEX "shared_space_person_identityId_spaceId_idx" ON "shared_space_person" ("identityId", "spaceId") WHERE "identityId" IS NOT NULL;

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_shared_space_person_identityId_spaceId_idx', '{"type":"index","name":"shared_space_person_identityId_spaceId_idx","sql":"CREATE INDEX \"shared_space_person_identityId_spaceId_idx\" ON \"shared_space_person\" (\"identityId\", \"spaceId\") WHERE \"identityId\" IS NOT NULL;"}'::jsonb);

ALTER TABLE "shared_space_member" ADD COLUMN "sharePersonMetadata" boolean NOT NULL DEFAULT true;"#;

const RECONCILE_INDEXES: &str = r#"DROP INDEX "face_identity_representativeFaceId_idx";

CREATE INDEX "face_identity_representativeFaceId_idx" ON "face_identity" ("representativeFaceId") WHERE ("representativeFaceId" IS NOT NULL);

DROP INDEX "person_identityId_idx";

CREATE INDEX "person_identityId_idx" ON "person" ("identityId") WHERE ("identityId" IS NOT NULL);

DROP INDEX "person_ownerId_identityId_key";

CREATE UNIQUE INDEX "person_ownerId_identityId_key" ON "person" ("ownerId", "identityId") WHERE ("identityId" IS NOT NULL);"#;

const RECONCILE_PERSON_ID_INDEX: &str = r#"DROP INDEX "asset_face_personId_idx";

CREATE INDEX "asset_face_personId_idx" ON "asset_face" ("personId") WHERE ("personId" IS NOT NULL);"#;

const RECONCILE_SPACE_INDEXES: &str = r#"DROP INDEX "shared_space_person_identityId_spaceId_idx";

CREATE INDEX "shared_space_person_identityId_spaceId_idx" ON "shared_space_person" ("identityId", "spaceId") WHERE ("identityId" IS NOT NULL);

DROP INDEX "shared_space_person_spaceId_identityId_key";

CREATE UNIQUE INDEX "shared_space_person_spaceId_identityId_key" ON "shared_space_person" ("spaceId", "identityId") WHERE ("identityId" IS NOT NULL);"#;

const RECONCILE_OVERRIDES: &str = r#"UPDATE "migration_overrides" SET "value" = '{"type":"index","name":"face_identity_representativeFaceId_idx","sql":"CREATE INDEX \"face_identity_representativeFaceId_idx\" ON \"face_identity\" (\"representativeFaceId\") WHERE (\"representativeFaceId\" IS NOT NULL);"}'::jsonb WHERE "name" = 'index_face_identity_representativeFaceId_idx';

UPDATE "migration_overrides" SET "value" = '{"type":"index","name":"person_identityId_idx","sql":"CREATE INDEX \"person_identityId_idx\" ON \"person\" (\"identityId\") WHERE (\"identityId\" IS NOT NULL);"}'::jsonb WHERE "name" = 'index_person_identityId_idx';

UPDATE "migration_overrides" SET "value" = '{"type":"index","name":"person_ownerId_identityId_key","sql":"CREATE UNIQUE INDEX \"person_ownerId_identityId_key\" ON \"person\" (\"ownerId\", \"identityId\") WHERE (\"identityId\" IS NOT NULL);"}'::jsonb WHERE "name" = 'index_person_ownerId_identityId_key';"#;

const RECONCILE_PERSON_ID_OVERRIDE: &str = r#"UPDATE "migration_overrides" SET "value" = '{"type":"index","name":"asset_face_personId_idx","sql":"CREATE INDEX \"asset_face_personId_idx\" ON \"asset_face\" (\"personId\") WHERE (\"personId\" IS NOT NULL);"}'::jsonb WHERE "name" = 'index_asset_face_personId_idx';"#;

const RECONCILE_SPACE_OVERRIDES: &str = r#"UPDATE "migration_overrides" SET "value" = '{"type":"index","name":"shared_space_person_identityId_spaceId_idx","sql":"CREATE INDEX \"shared_space_person_identityId_spaceId_idx\" ON \"shared_space_person\" (\"identityId\", \"spaceId\") WHERE (\"identityId\" IS NOT NULL);"}'::jsonb WHERE "name" = 'index_shared_space_person_identityId_spaceId_idx';

UPDATE "migration_overrides" SET "value" = '{"type":"index","name":"shared_space_person_spaceId_identityId_key","sql":"CREATE UNIQUE INDEX \"shared_space_person_spaceId_identityId_key\" ON \"shared_space_person\" (\"spaceId\", \"identityId\") WHERE (\"identityId\" IS NOT NULL);"}'::jsonb WHERE "name" = 'index_shared_space_person_spaceId_identityId_key';"#;

const PERSON_FKS: &str = r#"ALTER TABLE "face_person_verdict" DROP CONSTRAINT "face_person_verdict_personId_fkey";

ALTER TABLE "face_repair_decline" DROP CONSTRAINT "face_repair_decline_personId_fkey";

ALTER TABLE "face_repair_decline" DROP CONSTRAINT "face_repair_decline_suspectedOwnerId_fkey";"#;
