ALTER TABLE "person_identity" DROP CONSTRAINT IF EXISTS "person_identity_ownerId_fkey";

DROP INDEX IF EXISTS "person_identity_ownerId_identityId_key";

ALTER TABLE "person_identity" DROP COLUMN IF EXISTS "ownerId";

DO $$
  BEGIN
    IF to_regclass('public.imora_person_identity_parked') IS NOT NULL THEN
      INSERT INTO "person_identity" ("personGroupId", "identityId")
      SELECT "parked"."personGroupId", "parked"."identityId" FROM "imora_person_identity_parked" AS "parked"
      WHERE EXISTS (SELECT FROM "person_group" WHERE "person_group"."id" = "parked"."personGroupId")
        AND EXISTS (SELECT FROM "face_identity" WHERE "face_identity"."id" = "parked"."identityId")
      ON CONFLICT ("personGroupId") DO NOTHING;
      DROP TABLE "imora_person_identity_parked";
    END IF;
  END
$$;
