CREATE OR REPLACE FUNCTION shared_space_member_after_insert_album()
  RETURNS TRIGGER
  LANGUAGE PLPGSQL
  AS $$
    BEGIN
      INSERT INTO shared_space_album_user ("userId", "albumId")
      SELECT DISTINCT ir."userId", ssa."albumId"
      FROM inserted_rows ir
      INNER JOIN shared_space_album ssa ON ssa."spaceId" = ir."spaceId"
      ON CONFLICT ("userId", "albumId")
      DO UPDATE SET "createId" = immich_uuid_v7(), "createdAt" = now();

      UPDATE album
      SET "updatedAt" = clock_timestamp(), "updateId" = immich_uuid_v7(clock_timestamp())
      WHERE "id" IN (
        SELECT DISTINCT ssa."albumId"
        FROM inserted_rows ir
        INNER JOIN shared_space_album ssa ON ssa."spaceId" = ir."spaceId"
      );
      RETURN NULL;
    END
  $$;

INSERT INTO "migration_overrides" ("name", "value") VALUES ('function_shared_space_member_after_insert_album', '{"type":"function","name":"shared_space_member_after_insert_album","sql":"CREATE OR REPLACE FUNCTION shared_space_member_after_insert_album()\n  RETURNS TRIGGER\n  LANGUAGE PLPGSQL\n  AS $$\n    BEGIN\n      INSERT INTO shared_space_album_user (\"userId\", \"albumId\")\n      SELECT DISTINCT ir.\"userId\", ssa.\"albumId\"\n      FROM inserted_rows ir\n      INNER JOIN shared_space_album ssa ON ssa.\"spaceId\" = ir.\"spaceId\"\n      ON CONFLICT (\"userId\", \"albumId\")\n      DO UPDATE SET \"createId\" = immich_uuid_v7(), \"createdAt\" = now();\n\n      UPDATE album\n      SET \"updatedAt\" = clock_timestamp(), \"updateId\" = immich_uuid_v7(clock_timestamp())\n      WHERE \"id\" IN (\n        SELECT DISTINCT ssa.\"albumId\"\n        FROM inserted_rows ir\n        INNER JOIN shared_space_album ssa ON ssa.\"spaceId\" = ir.\"spaceId\"\n      );\n      RETURN NULL;\n    END\n  $$;"}'::jsonb)
  ON CONFLICT ("name") DO UPDATE SET "value" = EXCLUDED."value";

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

INSERT INTO "migration_overrides" ("name", "value") VALUES ('function_album_space_asset_delete_audit', '{"type":"function","name":"album_space_asset_delete_audit","sql":"CREATE OR REPLACE FUNCTION album_space_asset_delete_audit()\n  RETURNS TRIGGER\n  LANGUAGE PLPGSQL\n  AS $$\n    BEGIN\n      INSERT INTO album_space_asset_audit (\"albumId\", \"assetId\")\n      SELECT \"albumId\", \"assetId\" FROM \"old\";\n      RETURN NULL;\n    END\n  $$;"}'::jsonb)
  ON CONFLICT ("name") DO UPDATE SET "value" = EXCLUDED."value";

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_album_space_asset_delete_audit', '{"type":"trigger","name":"album_space_asset_delete_audit","sql":"CREATE OR REPLACE TRIGGER \"album_space_asset_delete_audit\"\n  AFTER DELETE ON \"album_space_asset\"\n  REFERENCING OLD TABLE AS \"old\"\n  FOR EACH STATEMENT\n  EXECUTE FUNCTION album_space_asset_delete_audit();"}'::jsonb)
  ON CONFLICT ("name") DO UPDATE SET "value" = EXCLUDED."value";
