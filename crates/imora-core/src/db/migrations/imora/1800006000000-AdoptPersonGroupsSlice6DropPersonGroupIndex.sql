DROP INDEX IF EXISTS "person_personGroupId_key";

CREATE TABLE IF NOT EXISTS "imora_person_group_unjoined" (
      "splitGroupId" uuid NOT NULL,
      "originalGroupId" uuid NOT NULL,
      "ownerId" uuid NOT NULL,
      CONSTRAINT "imora_person_group_unjoined_pkey" PRIMARY KEY ("splitGroupId"),
      CONSTRAINT "imora_person_group_unjoined_splitGroupId_fkey" FOREIGN KEY ("splitGroupId") REFERENCES "person_group" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
      CONSTRAINT "imora_person_group_unjoined_originalGroupId_fkey" FOREIGN KEY ("originalGroupId") REFERENCES "person_group" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
      CONSTRAINT "imora_person_group_unjoined_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "user" ("id") ON UPDATE CASCADE ON DELETE CASCADE
    );

-- a split group on another identity than its original rejoins with the identities merged, unless a space person
-- holds either identity: re-keying it would change a space nobody chose to change, so it stays apart.
INSERT INTO "imora_person_group_unjoined" ("splitGroupId", "originalGroupId", "ownerId")
  SELECT "split"."splitGroupId", "split"."originalGroupId", "split"."ownerId"
  FROM "person_group_split" AS "split"
  INNER JOIN "person_identity" AS "moved" ON "moved"."personGroupId" = "split"."splitGroupId"
  INNER JOIN "person_identity" AS "kept" ON "kept"."personGroupId" = "split"."originalGroupId"
  WHERE "moved"."identityId" <> "kept"."identityId"
    AND EXISTS (SELECT FROM "shared_space_person" WHERE "shared_space_person"."identityId" IN ("moved"."identityId", "kept"."identityId"))
  ON CONFLICT DO NOTHING;

DELETE FROM "person_group_split" USING "imora_person_group_unjoined" AS "unjoined"
  WHERE "person_group_split"."splitGroupId" = "unjoined"."splitGroupId";

CREATE TEMPORARY TABLE "imora_identity_rejoin" ON COMMIT DROP AS
  SELECT DISTINCT ON ("moved"."identityId") "moved"."identityId" AS "fromId", "kept"."identityId" AS "toId"
  FROM "person_group_split" AS "split"
  INNER JOIN "person_identity" AS "moved" ON "moved"."personGroupId" = "split"."splitGroupId"
  INNER JOIN "person_identity" AS "kept" ON "kept"."personGroupId" = "split"."originalGroupId"
  WHERE "moved"."identityId" <> "kept"."identityId"
  ORDER BY "moved"."identityId", "split"."originalGroupId";

DELETE FROM "imora_identity_rejoin" WHERE "fromId" IN (SELECT "toId" FROM "imora_identity_rejoin");

UPDATE "person_identity" SET "identityId" = "rejoin"."toId"
  FROM "imora_identity_rejoin" AS "rejoin" WHERE "person_identity"."identityId" = "rejoin"."fromId";

UPDATE "face_identity_face" SET "identityId" = "rejoin"."toId"
  FROM "imora_identity_rejoin" AS "rejoin" WHERE "face_identity_face"."identityId" = "rejoin"."fromId";

UPDATE "face_person_verdict" SET "identityId" = "rejoin"."toId"
  FROM "imora_identity_rejoin" AS "rejoin" WHERE "face_person_verdict"."identityId" = "rejoin"."fromId";

DELETE FROM "face_identity" USING "imora_identity_rejoin" AS "rejoin"
  WHERE "face_identity"."id" = "rejoin"."fromId"
    AND NOT EXISTS (SELECT FROM "shared_space_person" WHERE "shared_space_person"."identityId" = "face_identity"."id");

INSERT INTO "person_pet" ("personGroupId", "species")
  SELECT DISTINCT ON ("split"."originalGroupId") "split"."originalGroupId", "person_pet"."species"
  FROM "person_group_split" AS "split"
  INNER JOIN "person_pet" ON "person_pet"."personGroupId" = "split"."splitGroupId"
  ORDER BY "split"."originalGroupId", "person_pet"."species" IS NULL
  ON CONFLICT ("personGroupId") DO UPDATE SET "species" = COALESCE("person_pet"."species", "excluded"."species");

DELETE FROM "face_person_verdict" AS "moved"
  USING "person_group_split" AS "split"
  WHERE "moved"."personGroupId" = "split"."splitGroupId"
    AND EXISTS (
      SELECT FROM "face_person_verdict" AS "kept"
      WHERE "kept"."personGroupId" = "split"."originalGroupId" AND "kept"."assetFaceId" = "moved"."assetFaceId"
    );

UPDATE "face_person_verdict" SET "personGroupId" = "split"."originalGroupId"
  FROM "person_group_split" AS "split" WHERE "face_person_verdict"."personGroupId" = "split"."splitGroupId";

DELETE FROM "face_repair_decline" AS "moved"
  USING "person_group_split" AS "split"
  WHERE "moved"."suspectedOwnerId" = "split"."splitGroupId"
    AND EXISTS (
      SELECT FROM "face_repair_decline" AS "kept"
      WHERE "kept"."suspectedOwnerId" = "split"."originalGroupId" AND "kept"."assetFaceId" IS NOT DISTINCT FROM "moved"."assetFaceId"
    );

UPDATE "face_repair_decline" SET "suspectedOwnerId" = "split"."originalGroupId"
  FROM "person_group_split" AS "split" WHERE "face_repair_decline"."suspectedOwnerId" = "split"."splitGroupId";

DELETE FROM "face_repair_decline" AS "moved"
  USING "person_group_split" AS "split"
  WHERE "moved"."type" = 'person' AND "moved"."personGroupId" = "split"."splitGroupId"
    AND EXISTS (
      SELECT FROM "face_repair_decline" AS "kept"
      WHERE "kept"."type" = 'person' AND "kept"."personGroupId" = "split"."originalGroupId"
    );

UPDATE "face_repair_decline" SET "personGroupId" = "split"."originalGroupId"
  FROM "person_group_split" AS "split" WHERE "face_repair_decline"."personGroupId" = "split"."splitGroupId";

UPDATE "face_repair_scan_flagged_face" SET "personGroupId" = "split"."originalGroupId"
  FROM "person_group_split" AS "split" WHERE "face_repair_scan_flagged_face"."personGroupId" = "split"."splitGroupId";

UPDATE "face_repair_scan_flagged_face" SET "suspectedOwnerId" = "split"."originalGroupId"
  FROM "person_group_split" AS "split" WHERE "face_repair_scan_flagged_face"."suspectedOwnerId" = "split"."splitGroupId";

WITH "pending" AS MATERIALIZED (
    SELECT "split"."splitGroupId", "split"."originalGroupId", "split"."ownerId"
    FROM "person_group_split" AS "split"
    WHERE EXISTS (
      SELECT FROM "person" WHERE "person"."personGroupId" = "split"."splitGroupId" AND "person"."ownerId" = "split"."ownerId"
    )
    AND NOT EXISTS (
      SELECT FROM "person" WHERE "person"."personGroupId" = "split"."originalGroupId" AND "person"."ownerId" = "split"."ownerId"
    )
  ),
  "people" AS (
    UPDATE "person" SET "personGroupId" = "pending"."originalGroupId"
    FROM "pending"
    WHERE "person"."personGroupId" = "pending"."splitGroupId" AND "person"."ownerId" = "pending"."ownerId"
  ),
  "faces" AS (
    UPDATE "asset_face" SET "personGroupId" = "pending"."originalGroupId"
    FROM "pending"
    WHERE "asset_face"."personGroupId" = "pending"."splitGroupId"
  )
  INSERT INTO "person_audit" ("personGroupId", "ownerId")
  SELECT "splitGroupId", "ownerId" FROM "pending";

DELETE FROM "person_group"
  USING "person_group_split"
  WHERE "person_group"."id" = "person_group_split"."splitGroupId"
    AND NOT EXISTS (SELECT FROM "person" WHERE "person"."personGroupId" = "person_group"."id")
    AND NOT EXISTS (SELECT FROM "asset_face" WHERE "asset_face"."personGroupId" = "person_group"."id");

INSERT INTO "person" ("ownerId", "personGroupId", "createdAt", "name", "thumbnailPath", "isHidden", "birthDate", "faceAssetId", "isFavorite", "color")
  SELECT "parked"."ownerId", "parked"."personGroupId", "parked"."createdAt", "parked"."name", "parked"."thumbnailPath", "parked"."isHidden", "parked"."birthDate",
    (SELECT "asset_face"."id" FROM "asset_face" WHERE "asset_face"."id" = "parked"."faceAssetId"), "parked"."isFavorite", "parked"."color"
  FROM "person_group_split_person" AS "parked"
  ON CONFLICT DO NOTHING;

-- a share whose recipient has no person in the group any more, left behind by upstream when they left the cluster
-- group, comes back too. the insert trigger stays off so no recipient person is made for it.
ALTER TABLE "person_user" DISABLE TRIGGER "person_user_after_insert";

INSERT INTO "person_user" ("personGroupId", "sharedById", "sharedWithId", "role", "createdAt", "updatedAt", "updateId")
  SELECT "share"."personGroupId", "share"."sharedById", "share"."sharedWithId", "share"."role", "share"."createdAt", "share"."updatedAt", "share"."updateId"
  FROM "person_group_split_share" AS "share"
  WHERE EXISTS (
    SELECT FROM "person" WHERE "person"."personGroupId" = "share"."personGroupId" AND "person"."ownerId" = "share"."sharedById"
  )
  AND EXISTS (SELECT FROM "user" WHERE "user"."id" = "share"."sharedWithId")
  ON CONFLICT DO NOTHING;

ALTER TABLE "person_user" ENABLE TRIGGER "person_user_after_insert";

DROP TABLE "person_group_split_share";

DROP TABLE "person_group_split_person";

DROP TABLE "person_group_split";
