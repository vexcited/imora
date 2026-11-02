CREATE TABLE "shared_space_album_folder_audit" (
      "id"        uuid NOT NULL DEFAULT immich_uuid_v7() PRIMARY KEY,
      "spaceId"   uuid NOT NULL,
      "folderId"  uuid NOT NULL,
      "deletedAt" timestamp with time zone NOT NULL DEFAULT clock_timestamp()
    );

CREATE INDEX "shared_space_album_folder_audit_spaceId_idx" ON "shared_space_album_folder_audit" ("spaceId");

CREATE INDEX "shared_space_album_folder_audit_folderId_idx" ON "shared_space_album_folder_audit" ("folderId");

CREATE INDEX "shared_space_album_folder_audit_deletedAt_idx" ON "shared_space_album_folder_audit" ("deletedAt");

CREATE OR REPLACE FUNCTION shared_space_album_folder_delete_audit()
  RETURNS TRIGGER
  LANGUAGE PLPGSQL
  AS $$
    BEGIN
      INSERT INTO shared_space_album_folder_audit ("spaceId", "folderId")
      SELECT "spaceId", "id" FROM "old";
      RETURN NULL;
    END
  $$;

CREATE OR REPLACE TRIGGER "shared_space_album_folder_delete_audit"
  AFTER DELETE ON "shared_space_album_folder"
  REFERENCING OLD TABLE AS "old"
  FOR EACH STATEMENT
  EXECUTE FUNCTION shared_space_album_folder_delete_audit();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('function_shared_space_album_folder_delete_audit', '{"type":"function","name":"shared_space_album_folder_delete_audit","sql":"CREATE OR REPLACE FUNCTION shared_space_album_folder_delete_audit()\n  RETURNS TRIGGER\n  LANGUAGE PLPGSQL\n  AS $$\n    BEGIN\n      INSERT INTO shared_space_album_folder_audit (\"spaceId\", \"folderId\")\n      SELECT \"spaceId\", \"id\" FROM \"old\";\n      RETURN NULL;\n    END\n  $$;"}'::jsonb);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_shared_space_album_folder_delete_audit', '{"type":"trigger","name":"shared_space_album_folder_delete_audit","sql":"CREATE OR REPLACE TRIGGER \"shared_space_album_folder_delete_audit\"\n  AFTER DELETE ON \"shared_space_album_folder\"\n  REFERENCING OLD TABLE AS \"old\"\n  FOR EACH STATEMENT\n  EXECUTE FUNCTION shared_space_album_folder_delete_audit();"}'::jsonb);
