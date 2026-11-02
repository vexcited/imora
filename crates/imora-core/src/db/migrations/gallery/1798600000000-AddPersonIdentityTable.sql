CREATE TABLE "person_identity" (
      "personGroupId" uuid NOT NULL,
      "ownerId" uuid NOT NULL,
      "identityId" uuid NOT NULL,
      CONSTRAINT "person_identity_pkey" PRIMARY KEY ("personGroupId"),
      CONSTRAINT "person_identity_personGroupId_fkey" FOREIGN KEY ("personGroupId") REFERENCES "person_group" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
      CONSTRAINT "person_identity_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "user" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
      CONSTRAINT "person_identity_identityId_fkey" FOREIGN KEY ("identityId") REFERENCES "face_identity" ("id") ON UPDATE CASCADE ON DELETE CASCADE
    );

CREATE UNIQUE INDEX "person_identity_ownerId_identityId_key" ON "person_identity" ("ownerId", "identityId");

CREATE INDEX "person_identity_identityId_idx" ON "person_identity" ("identityId");

INSERT INTO "person_identity" ("personGroupId", "ownerId", "identityId")
    SELECT "personGroupId", "ownerId", "identityId" FROM "person" WHERE "identityId" IS NOT NULL;

DROP INDEX "person_ownerId_identityId_key";

DROP INDEX "person_identityId_idx";

ALTER TABLE "person" DROP COLUMN "identityId";

DELETE FROM "migration_overrides" WHERE "name" IN ('index_person_identityId_idx', 'index_person_ownerId_identityId_key');
