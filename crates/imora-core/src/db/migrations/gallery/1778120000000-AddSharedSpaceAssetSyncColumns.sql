ALTER TABLE "shared_space_asset" ADD COLUMN "createId" uuid NOT NULL DEFAULT immich_uuid_v7();

ALTER TABLE "shared_space_asset" ADD COLUMN "createdAt" timestamp with time zone NOT NULL DEFAULT now();

ALTER TABLE "shared_space_asset" ADD COLUMN "updateId" uuid NOT NULL DEFAULT immich_uuid_v7();

ALTER TABLE "shared_space_asset" ADD COLUMN "updatedAt" timestamp with time zone NOT NULL DEFAULT now();

CREATE INDEX "shared_space_asset_createId_idx" ON "shared_space_asset" ("createId");

CREATE INDEX "shared_space_asset_updateId_idx" ON "shared_space_asset" ("updateId");

UPDATE "shared_space_asset" SET "createdAt" = "addedAt";

CREATE OR REPLACE TRIGGER "shared_space_asset_updatedAt"
  BEFORE UPDATE ON "shared_space_asset"
  FOR EACH ROW
  EXECUTE FUNCTION updated_at();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_shared_space_asset_updatedAt', '{"type":"trigger","name":"shared_space_asset_updatedAt","sql":"CREATE OR REPLACE TRIGGER \"shared_space_asset_updatedAt\"\n  BEFORE UPDATE ON \"shared_space_asset\"\n  FOR EACH ROW\n  EXECUTE FUNCTION updated_at();"}'::jsonb);
