DO $$
    BEGIN
      IF EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'face_person_verdict_identityId_fkey'
          AND confdeltype = 'c'
      ) THEN
        ALTER TABLE "face_person_verdict"
          DROP CONSTRAINT "face_person_verdict_identityId_fkey";
        ALTER TABLE "face_person_verdict"
          ADD CONSTRAINT "face_person_verdict_identityId_fkey"
          FOREIGN KEY ("identityId") REFERENCES "face_identity" ("id") ON DELETE SET NULL;
      END IF;
    END $$;

INSERT INTO "migration_overrides" ("name", "value")
    VALUES ('index_face_person_verdict_personId_assetFaceId_uq', '{"type":"index","name":"face_person_verdict_personId_assetFaceId_uq","sql":"CREATE UNIQUE INDEX \"face_person_verdict_personId_assetFaceId_uq\" ON \"face_person_verdict\" (\"personId\", \"assetFaceId\") WHERE (\"personId\" IS NOT NULL);"}'::jsonb)
    ON CONFLICT ("name") DO UPDATE SET "value" = EXCLUDED."value";

INSERT INTO "migration_overrides" ("name", "value")
    VALUES ('index_face_person_verdict_spacePersonId_assetFaceId_uq', '{"type":"index","name":"face_person_verdict_spacePersonId_assetFaceId_uq","sql":"CREATE UNIQUE INDEX \"face_person_verdict_spacePersonId_assetFaceId_uq\" ON \"face_person_verdict\" (\"spacePersonId\", \"assetFaceId\") WHERE (\"spacePersonId\" IS NOT NULL);"}'::jsonb)
    ON CONFLICT ("name") DO UPDATE SET "value" = EXCLUDED."value";

INSERT INTO "migration_overrides" ("name", "value")
    VALUES ('index_face_person_verdict_spacePersonId_status_distance_idx', '{"type":"index","name":"face_person_verdict_spacePersonId_status_distance_idx","sql":"CREATE INDEX \"face_person_verdict_spacePersonId_status_distance_idx\" ON \"face_person_verdict\" (\"spacePersonId\", \"status\", \"distance\") WHERE (\"spacePersonId\" IS NOT NULL);"}'::jsonb)
    ON CONFLICT ("name") DO UPDATE SET "value" = EXCLUDED."value";

INSERT INTO "migration_overrides" ("name", "value")
    VALUES ('index_face_person_verdict_identityId_assetFaceId_idx', '{"type":"index","name":"face_person_verdict_identityId_assetFaceId_idx","sql":"CREATE INDEX \"face_person_verdict_identityId_assetFaceId_idx\" ON \"face_person_verdict\" (\"identityId\", \"assetFaceId\") WHERE (\"identityId\" IS NOT NULL);"}'::jsonb)
    ON CONFLICT ("name") DO UPDATE SET "value" = EXCLUDED."value";
