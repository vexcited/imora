ALTER TABLE "face_person_verdict" RENAME COLUMN "personId" TO "personGroupId";

ALTER TABLE "face_repair_decline" RENAME COLUMN "personId" TO "personGroupId";

ALTER TABLE "face_repair_scan_flagged_face" RENAME COLUMN "personId" TO "personGroupId";

ALTER INDEX "face_person_verdict_personId_status_distance_idx" RENAME TO "face_person_verdict_personGroupId_status_distance_idx";

DROP INDEX "face_person_verdict_personId_assetFaceId_uq";

CREATE UNIQUE INDEX "face_person_verdict_personGroupId_assetFaceId_uq" ON "face_person_verdict" ("personGroupId", "assetFaceId") WHERE ("personGroupId" IS NOT NULL);

ALTER INDEX "face_repair_decline_personId_idx" RENAME TO "face_repair_decline_personGroupId_idx";

ALTER INDEX "face_repair_scan_flagged_face_scanId_personId_idx" RENAME TO "face_repair_scan_flagged_face_scanId_personGroupId_idx";

ALTER TABLE "face_person_verdict" DROP CONSTRAINT IF EXISTS "face_person_verdict_personId_fkey";

ALTER TABLE "face_repair_decline" DROP CONSTRAINT IF EXISTS "face_repair_decline_personId_fkey";

ALTER TABLE "face_repair_decline" DROP CONSTRAINT IF EXISTS "face_repair_decline_suspectedOwnerId_fkey";

ALTER TABLE "face_person_verdict" ADD CONSTRAINT "face_person_verdict_personGroupId_fkey" FOREIGN KEY ("personGroupId") REFERENCES "person_group" ("id") ON DELETE SET NULL;

ALTER TABLE "face_repair_decline" ADD CONSTRAINT "face_repair_decline_personGroupId_fkey" FOREIGN KEY ("personGroupId") REFERENCES "person_group" ("id") ON DELETE CASCADE;

ALTER TABLE "face_repair_decline" ADD CONSTRAINT "face_repair_decline_suspectedOwnerId_fkey" FOREIGN KEY ("suspectedOwnerId") REFERENCES "person_group" ("id") ON DELETE CASCADE;

CREATE UNIQUE INDEX "person_personGroupId_key" ON "person" ("personGroupId");

DROP INDEX IF EXISTS "asset_face_personId_idx";

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_face_person_verdict_personGroupId_assetFaceId_uq', '{"type":"index","name":"face_person_verdict_personGroupId_assetFaceId_uq","sql":"CREATE UNIQUE INDEX \"face_person_verdict_personGroupId_assetFaceId_uq\" ON \"face_person_verdict\" (\"personGroupId\", \"assetFaceId\") WHERE (\"personGroupId\" IS NOT NULL);"}'::jsonb);

DELETE FROM "migration_overrides" WHERE "name" = 'index_asset_face_personId_idx';

DELETE FROM "migration_overrides" WHERE "name" = 'index_face_person_verdict_personId_assetFaceId_uq';
