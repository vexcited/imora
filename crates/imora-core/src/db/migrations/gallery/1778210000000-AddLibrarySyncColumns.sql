ALTER TABLE "library" ADD COLUMN "createId" uuid NOT NULL DEFAULT immich_uuid_v7();

CREATE INDEX "library_createId_idx" ON "library" ("createId");

ALTER TABLE "shared_space_library" ADD COLUMN "createId" uuid NOT NULL DEFAULT immich_uuid_v7();

ALTER TABLE "shared_space_library" ADD COLUMN "updateId" uuid NOT NULL DEFAULT immich_uuid_v7();

ALTER TABLE "shared_space_library" ADD COLUMN "updatedAt" timestamp with time zone NOT NULL DEFAULT now();

CREATE INDEX "shared_space_library_createId_idx" ON "shared_space_library" ("createId");

CREATE INDEX "shared_space_library_updateId_idx" ON "shared_space_library" ("updateId");

CREATE OR REPLACE TRIGGER "shared_space_library_updatedAt"
  BEFORE UPDATE ON "shared_space_library"
  FOR EACH ROW
  EXECUTE FUNCTION updated_at();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_shared_space_library_updatedAt', '{"type":"trigger","name":"shared_space_library_updatedAt","sql":"CREATE OR REPLACE TRIGGER \"shared_space_library_updatedAt\"\n  BEFORE UPDATE ON \"shared_space_library\"\n  FOR EACH ROW\n  EXECUTE FUNCTION updated_at();"}'::jsonb);
