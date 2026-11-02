CREATE TABLE "shared_link_space" (
      "sharedLinkId" uuid NOT NULL REFERENCES "shared_link" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
      "spaceId"      uuid NOT NULL REFERENCES "shared_space" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
      CONSTRAINT "shared_link_space_pkey" PRIMARY KEY ("sharedLinkId")
    );

CREATE INDEX "shared_link_space_spaceId_idx" ON "shared_link_space" ("spaceId");

INSERT INTO "shared_link_space" ("sharedLinkId", "spaceId")
    SELECT "id", "spaceId" FROM "shared_link" WHERE "spaceId" IS NOT NULL;

DROP INDEX IF EXISTS "shared_link_spaceId_idx";

ALTER TABLE "shared_link" DROP COLUMN IF EXISTS "spaceId";
