DELETE FROM "person_identity"
  WHERE NOT EXISTS (SELECT FROM "person" WHERE "person"."personGroupId" = "person_identity"."personGroupId");

ALTER TABLE "person_identity" ADD COLUMN "ownerId" uuid;

UPDATE "person_identity" SET "ownerId" = "person"."ownerId"
  FROM "person" WHERE "person"."personGroupId" = "person_identity"."personGroupId";

CREATE TABLE IF NOT EXISTS "imora_person_identity_parked" (
      "personGroupId" uuid NOT NULL,
      "identityId" uuid NOT NULL,
      CONSTRAINT "imora_person_identity_parked_pkey" PRIMARY KEY ("personGroupId")
    );

INSERT INTO "imora_person_identity_parked" ("personGroupId", "identityId")
  SELECT "ranked"."personGroupId", "ranked"."identityId"
  FROM (
    SELECT "person_identity"."personGroupId", "person_identity"."identityId",
      row_number() OVER (PARTITION BY "person_identity"."ownerId", "person_identity"."identityId"
        ORDER BY "person"."createdAt", "person"."personGroupId") AS "rank"
    FROM "person_identity"
    INNER JOIN "person" ON "person"."personGroupId" = "person_identity"."personGroupId"
  ) AS "ranked"
  WHERE "ranked"."rank" > 1
  ON CONFLICT DO NOTHING;

DELETE FROM "person_identity" USING "imora_person_identity_parked" AS "parked"
  WHERE "person_identity"."personGroupId" = "parked"."personGroupId";

ALTER TABLE "person_identity" ALTER COLUMN "ownerId" SET NOT NULL;

ALTER TABLE "person_identity" ADD CONSTRAINT "person_identity_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "user" ("id") ON UPDATE CASCADE ON DELETE CASCADE;

CREATE UNIQUE INDEX "person_identity_ownerId_identityId_key" ON "person_identity" ("ownerId", "identityId");
