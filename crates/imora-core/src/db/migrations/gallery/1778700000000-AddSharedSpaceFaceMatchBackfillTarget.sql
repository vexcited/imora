CREATE TABLE "shared_space_face_match_backfill_target" (
      "spaceId" uuid NOT NULL,
      "assetId" uuid NOT NULL,
      "createdAt" timestamp with time zone NOT NULL DEFAULT now(),
      "updatedAt" timestamp with time zone NOT NULL DEFAULT now(),
      "updateId" uuid NOT NULL DEFAULT immich_uuid_v7(),
      CONSTRAINT "shared_space_face_match_backfill_target_pkey" PRIMARY KEY ("spaceId", "assetId"),
      CONSTRAINT "shared_space_face_match_backfill_target_spaceId_fkey" FOREIGN KEY ("spaceId") REFERENCES "shared_space" ("id") ON DELETE CASCADE,
      CONSTRAINT "shared_space_face_match_backfill_target_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES "asset" ("id") ON DELETE CASCADE
    );

CREATE INDEX "shared_space_face_match_backfill_target_assetId_idx"
    ON "shared_space_face_match_backfill_target" ("assetId");

CREATE INDEX "shared_space_face_match_backfill_target_updateId_idx"
    ON "shared_space_face_match_backfill_target" ("updateId");

CREATE OR REPLACE TRIGGER "shared_space_face_match_backfill_target_updatedAt"
    BEFORE UPDATE ON "shared_space_face_match_backfill_target"
    FOR EACH ROW
    EXECUTE FUNCTION updated_at();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_shared_space_face_match_backfill_target_updatedAt', '{"type":"trigger","name":"shared_space_face_match_backfill_target_updatedAt","sql":"CREATE OR REPLACE TRIGGER \"shared_space_face_match_backfill_target_updatedAt\"\n  BEFORE UPDATE ON \"shared_space_face_match_backfill_target\"\n  FOR EACH ROW\n  EXECUTE FUNCTION updated_at();"}'::jsonb);
