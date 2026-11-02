CREATE TABLE "shared_space_album_folder" (
  "id" uuid NOT NULL DEFAULT uuid_generate_v4(),
  "spaceId" uuid NOT NULL,
  "parentId" uuid,
  "name" character varying NOT NULL,
  "createdById" uuid,
  "createdAt" timestamp with time zone NOT NULL DEFAULT now(),
  "updatedAt" timestamp with time zone NOT NULL DEFAULT now(),
  "createId" uuid NOT NULL DEFAULT immich_uuid_v7(),
  "updateId" uuid NOT NULL DEFAULT immich_uuid_v7(),
  CONSTRAINT "shared_space_album_folder_spaceId_fkey" FOREIGN KEY ("spaceId") REFERENCES "shared_space" ("id") ON UPDATE NO ACTION ON DELETE CASCADE,
  CONSTRAINT "shared_space_album_folder_parentId_fkey" FOREIGN KEY ("parentId") REFERENCES "shared_space_album_folder" ("id") ON UPDATE NO ACTION ON DELETE CASCADE,
  CONSTRAINT "shared_space_album_folder_createdById_fkey" FOREIGN KEY ("createdById") REFERENCES "user" ("id") ON UPDATE NO ACTION ON DELETE SET NULL,
  CONSTRAINT "shared_space_album_folder_pkey" PRIMARY KEY ("id")
);

CREATE INDEX "shared_space_album_folder_spaceId_idx" ON "shared_space_album_folder" ("spaceId");

CREATE INDEX "shared_space_album_folder_parentId_idx" ON "shared_space_album_folder" ("parentId") WHERE ("parentId" IS NOT NULL);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_shared_space_album_folder_parentId_idx', '{"type":"index","name":"shared_space_album_folder_parentId_idx","sql":"CREATE INDEX \"shared_space_album_folder_parentId_idx\" ON \"shared_space_album_folder\" (\"parentId\") WHERE (\"parentId\" IS NOT NULL);"}'::jsonb);

CREATE INDEX "shared_space_album_folder_createdById_idx" ON "shared_space_album_folder" ("createdById");

CREATE INDEX "shared_space_album_folder_createId_idx" ON "shared_space_album_folder" ("createId");

CREATE INDEX "shared_space_album_folder_updateId_idx" ON "shared_space_album_folder" ("updateId");

CREATE UNIQUE INDEX "shared_space_album_folder_nested_name_key" ON "shared_space_album_folder" ("spaceId", "parentId", LOWER(BTRIM("name"))) WHERE ("parentId" IS NOT NULL);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_shared_space_album_folder_nested_name_key', '{"type":"index","name":"shared_space_album_folder_nested_name_key","sql":"CREATE UNIQUE INDEX \"shared_space_album_folder_nested_name_key\" ON \"shared_space_album_folder\" (\"spaceId\", \"parentId\", LOWER(BTRIM(\"name\"))) WHERE (\"parentId\" IS NOT NULL);"}'::jsonb);

CREATE UNIQUE INDEX "shared_space_album_folder_root_name_key" ON "shared_space_album_folder" ("spaceId", LOWER(BTRIM("name"))) WHERE ("parentId" IS NULL);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_shared_space_album_folder_root_name_key', '{"type":"index","name":"shared_space_album_folder_root_name_key","sql":"CREATE UNIQUE INDEX \"shared_space_album_folder_root_name_key\" ON \"shared_space_album_folder\" (\"spaceId\", LOWER(BTRIM(\"name\"))) WHERE (\"parentId\" IS NULL);"}'::jsonb);

CREATE OR REPLACE TRIGGER "shared_space_album_folder_updatedAt"
  BEFORE UPDATE ON "shared_space_album_folder"
  FOR EACH ROW
  EXECUTE FUNCTION updated_at();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_shared_space_album_folder_updatedAt', '{"type":"trigger","name":"shared_space_album_folder_updatedAt","sql":"CREATE OR REPLACE TRIGGER \"shared_space_album_folder_updatedAt\"\n  BEFORE UPDATE ON \"shared_space_album_folder\"\n  FOR EACH ROW\n  EXECUTE FUNCTION updated_at();"}'::jsonb);

ALTER TABLE "shared_space_album" ADD "folderId" uuid;

ALTER TABLE "shared_space_album" ADD CONSTRAINT "shared_space_album_folderId_fkey" FOREIGN KEY ("folderId") REFERENCES "shared_space_album_folder" ("id") ON UPDATE NO ACTION ON DELETE SET NULL;

CREATE INDEX "shared_space_album_folderId_idx" ON "shared_space_album" ("folderId");
