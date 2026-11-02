CREATE TABLE "asset_favorite" (
      "userId"    uuid NOT NULL REFERENCES "user"(id) ON UPDATE CASCADE ON DELETE CASCADE,
      "assetId"   uuid NOT NULL REFERENCES "asset"(id) ON UPDATE CASCADE ON DELETE CASCADE,
      "createdAt" timestamp with time zone NOT NULL DEFAULT now(),
      "createId"  uuid NOT NULL DEFAULT immich_uuid_v7(),
      "updateId"  uuid NOT NULL DEFAULT immich_uuid_v7(),
      CONSTRAINT "asset_favorite_pkey" PRIMARY KEY ("userId", "assetId")
    );

CREATE INDEX "asset_favorite_assetId_idx" ON "asset_favorite" ("assetId");

CREATE INDEX "asset_favorite_createId_idx" ON "asset_favorite" ("createId");

CREATE INDEX "asset_favorite_updateId_idx" ON "asset_favorite" ("updateId");

CREATE TABLE "asset_favorite_audit" (
      "id"        uuid NOT NULL DEFAULT immich_uuid_v7() PRIMARY KEY,
      "userId"    uuid NOT NULL,
      "assetId"   uuid NOT NULL,
      "deletedAt" timestamp with time zone NOT NULL DEFAULT clock_timestamp()
    );

CREATE INDEX "asset_favorite_audit_userId_id_idx" ON "asset_favorite_audit" ("userId", "id");

CREATE INDEX "asset_favorite_audit_userId_idx" ON "asset_favorite_audit" ("userId");

CREATE INDEX "asset_favorite_audit_assetId_idx" ON "asset_favorite_audit" ("assetId");

CREATE INDEX "asset_favorite_audit_deletedAt_idx" ON "asset_favorite_audit" ("deletedAt");

CREATE OR REPLACE FUNCTION asset_favorite_delete_audit()
  RETURNS TRIGGER
  LANGUAGE PLPGSQL
  AS $$
    BEGIN
      INSERT INTO asset_favorite_audit ("userId", "assetId")
      SELECT "userId", "assetId" FROM "old";
      RETURN NULL;
    END
  $$;

CREATE OR REPLACE TRIGGER "asset_favorite_delete_audit"
  AFTER DELETE ON "asset_favorite"
  REFERENCING OLD TABLE AS "old"
  FOR EACH STATEMENT
  EXECUTE FUNCTION asset_favorite_delete_audit();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('function_asset_favorite_delete_audit', '{"type":"function","name":"asset_favorite_delete_audit","sql":"CREATE OR REPLACE FUNCTION asset_favorite_delete_audit()\n  RETURNS TRIGGER\n  LANGUAGE PLPGSQL\n  AS $$\n    BEGIN\n      INSERT INTO asset_favorite_audit (\"userId\", \"assetId\")\n      SELECT \"userId\", \"assetId\" FROM \"old\";\n      RETURN NULL;\n    END\n  $$;"}'::jsonb);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_asset_favorite_delete_audit', '{"type":"trigger","name":"asset_favorite_delete_audit","sql":"CREATE OR REPLACE TRIGGER \"asset_favorite_delete_audit\"\n  AFTER DELETE ON \"asset_favorite\"\n  REFERENCING OLD TABLE AS \"old\"\n  FOR EACH STATEMENT\n  EXECUTE FUNCTION asset_favorite_delete_audit();"}'::jsonb);

INSERT INTO "asset_favorite" ("userId", "assetId")
    SELECT "ownerId", "id" FROM "asset" WHERE "isFavorite" = true
    ON CONFLICT DO NOTHING;
