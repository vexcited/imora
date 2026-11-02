CREATE TABLE "asset_face_creator" (
      "assetFaceId" uuid NOT NULL REFERENCES "asset_face" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
      "userId"      uuid NOT NULL REFERENCES "user" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
      CONSTRAINT "asset_face_creator_pkey" PRIMARY KEY ("assetFaceId")
    );

CREATE INDEX "asset_face_creator_userId_idx" ON "asset_face_creator" ("userId");

INSERT INTO "asset_face_creator" ("assetFaceId", "userId")
    SELECT "id", "createdBy" FROM "asset_face" WHERE "createdBy" IS NOT NULL;

DROP INDEX IF EXISTS "asset_face_createdBy_idx";

ALTER TABLE "asset_face" DROP COLUMN IF EXISTS "createdBy";
