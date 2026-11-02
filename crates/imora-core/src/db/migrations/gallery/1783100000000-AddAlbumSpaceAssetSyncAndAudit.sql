ALTER TABLE "album_space_asset" ADD COLUMN "updateId" uuid NOT NULL DEFAULT immich_uuid_v7();

ALTER TABLE "album_space_asset" ADD COLUMN "updatedAt" timestamp with time zone NOT NULL DEFAULT now();

CREATE INDEX "album_space_asset_updateId_idx" ON "album_space_asset" ("updateId");

CREATE OR REPLACE TRIGGER "album_space_asset_updatedAt"
  BEFORE UPDATE ON "album_space_asset"
  FOR EACH ROW
  EXECUTE FUNCTION updated_at();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_album_space_asset_updatedAt', '{"type":"trigger","name":"album_space_asset_updatedAt","sql":"CREATE OR REPLACE TRIGGER \"album_space_asset_updatedAt\"\n  BEFORE UPDATE ON \"album_space_asset\"\n  FOR EACH ROW\n  EXECUTE FUNCTION updated_at();"}'::jsonb);

CREATE TABLE "album_space_asset_audit" (
      "id"        uuid NOT NULL DEFAULT immich_uuid_v7() PRIMARY KEY,
      "albumId"   uuid NOT NULL,
      "assetId"   uuid NOT NULL,
      "deletedAt" timestamp with time zone NOT NULL DEFAULT clock_timestamp()
    );

CREATE INDEX "album_space_asset_audit_albumId_id_idx" ON "album_space_asset_audit" ("albumId", "id");

CREATE INDEX "album_space_asset_audit_albumId_idx" ON "album_space_asset_audit" ("albumId");

CREATE INDEX "album_space_asset_audit_assetId_idx" ON "album_space_asset_audit" ("assetId");

CREATE INDEX "album_space_asset_audit_deletedAt_idx" ON "album_space_asset_audit" ("deletedAt");

CREATE OR REPLACE FUNCTION album_space_asset_delete_audit()
  RETURNS TRIGGER
  LANGUAGE PLPGSQL
  AS $$
    BEGIN
      INSERT INTO album_space_asset_audit ("albumId", "assetId")
      SELECT "albumId", "assetId" FROM "old";
      RETURN NULL;
    END
  $$;

CREATE OR REPLACE TRIGGER "album_space_asset_delete_audit"
  AFTER DELETE ON "album_space_asset"
  REFERENCING OLD TABLE AS "old"
  FOR EACH STATEMENT
  EXECUTE FUNCTION album_space_asset_delete_audit();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('function_album_space_asset_delete_audit', '{"type":"function","name":"album_space_asset_delete_audit","sql":"CREATE OR REPLACE FUNCTION album_space_asset_delete_audit()\n  RETURNS TRIGGER\n  LANGUAGE PLPGSQL\n  AS $$\n    BEGIN\n      INSERT INTO album_space_asset_audit (\"albumId\", \"assetId\")\n      SELECT \"albumId\", \"assetId\" FROM \"old\";\n      RETURN NULL;\n    END\n  $$;"}'::jsonb);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_album_space_asset_delete_audit', '{"type":"trigger","name":"album_space_asset_delete_audit","sql":"CREATE OR REPLACE TRIGGER \"album_space_asset_delete_audit\"\n  AFTER DELETE ON \"album_space_asset\"\n  REFERENCING OLD TABLE AS \"old\"\n  FOR EACH STATEMENT\n  EXECUTE FUNCTION album_space_asset_delete_audit();"}'::jsonb);
