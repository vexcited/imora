CREATE TABLE IF NOT EXISTS "person_group_split" (
      "splitGroupId" uuid NOT NULL,
      "originalGroupId" uuid NOT NULL,
      "ownerId" uuid NOT NULL,
      CONSTRAINT "person_group_split_pkey" PRIMARY KEY ("splitGroupId"),
      CONSTRAINT "person_group_split_splitGroupId_fkey" FOREIGN KEY ("splitGroupId") REFERENCES "person_group" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
      CONSTRAINT "person_group_split_originalGroupId_fkey" FOREIGN KEY ("originalGroupId") REFERENCES "person_group" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
      CONSTRAINT "person_group_split_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "user" ("id") ON UPDATE CASCADE ON DELETE CASCADE
    );

CREATE INDEX IF NOT EXISTS "person_group_split_originalGroupId_idx" ON "person_group_split" ("originalGroupId");

CREATE INDEX IF NOT EXISTS "person_group_split_ownerId_idx" ON "person_group_split" ("ownerId");

CREATE TABLE IF NOT EXISTS "person_group_split_share" (
      "personGroupId" uuid NOT NULL,
      "sharedById" uuid NOT NULL,
      "sharedWithId" uuid NOT NULL,
      "role" person_user_role_enum NOT NULL,
      "createdAt" timestamp with time zone NOT NULL,
      "updatedAt" timestamp with time zone NOT NULL,
      "updateId" uuid NOT NULL,
      CONSTRAINT "person_group_split_share_pkey" PRIMARY KEY ("personGroupId", "sharedById", "sharedWithId"),
      CONSTRAINT "person_group_split_share_sharedById_fkey" FOREIGN KEY ("sharedById") REFERENCES "user" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
      CONSTRAINT "person_group_split_share_sharedWithId_fkey" FOREIGN KEY ("sharedWithId") REFERENCES "user" ("id") ON UPDATE CASCADE ON DELETE CASCADE
    );

CREATE INDEX IF NOT EXISTS "person_group_split_share_sharedById_idx" ON "person_group_split_share" ("sharedById");

CREATE INDEX IF NOT EXISTS "person_group_split_share_sharedWithId_idx" ON "person_group_split_share" ("sharedWithId");

CREATE TABLE IF NOT EXISTS "person_group_split_person" (
      "ownerId" uuid NOT NULL,
      "personGroupId" uuid NOT NULL,
      "createdAt" timestamp with time zone NOT NULL,
      "name" character varying NOT NULL,
      "thumbnailPath" character varying NOT NULL,
      "isHidden" boolean NOT NULL,
      "birthDate" date,
      "faceAssetId" uuid,
      "isFavorite" boolean NOT NULL,
      "color" character varying,
      CONSTRAINT "person_group_split_person_pkey" PRIMARY KEY ("ownerId", "personGroupId"),
      CONSTRAINT "person_group_split_person_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "user" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
      CONSTRAINT "person_group_split_person_personGroupId_fkey" FOREIGN KEY ("personGroupId") REFERENCES "person_group" ("id") ON UPDATE CASCADE ON DELETE CASCADE
    );

CREATE INDEX IF NOT EXISTS "person_group_split_person_ownerId_idx" ON "person_group_split_person" ("ownerId");

CREATE INDEX IF NOT EXISTS "person_group_split_person_personGroupId_idx" ON "person_group_split_person" ("personGroupId");

INSERT INTO "person_group_split_share" ("personGroupId", "sharedById", "sharedWithId", "role", "createdAt", "updatedAt", "updateId")
  SELECT "personGroupId", "sharedById", "sharedWithId", "role", "createdAt", "updatedAt", "updateId" FROM "person_user"
  ON CONFLICT DO NOTHING;

DELETE FROM "person_user";

INSERT INTO "person_group_split_person" ("ownerId", "personGroupId", "createdAt", "name", "thumbnailPath", "isHidden", "birthDate", "faceAssetId", "isFavorite", "color")
  SELECT "person"."ownerId", "person"."personGroupId", "person"."createdAt", "person"."name", "person"."thumbnailPath", "person"."isHidden", "person"."birthDate", "person"."faceAssetId", "person"."isFavorite", "person"."color"
  FROM "person"
  INNER JOIN (
    SELECT "own"."ownerId", "own"."personGroupId", "own"."hasFaces",
      row_number() OVER (PARTITION BY "own"."personGroupId" ORDER BY "own"."hasFaces" DESC, "own"."createdAt", "own"."ownerId") AS "rank"
    FROM (
      SELECT "candidate"."ownerId", "candidate"."personGroupId", "candidate"."createdAt",
        EXISTS (
          SELECT FROM "asset_face" INNER JOIN "asset" ON "asset"."id" = "asset_face"."assetId"
          WHERE "asset_face"."personGroupId" = "candidate"."personGroupId" AND "asset"."ownerId" = "candidate"."ownerId"
            AND "asset_face"."deletedAt" IS NULL AND ("asset_face"."isVisible" IS NULL OR "asset_face"."isVisible")
        ) AS "hasFaces"
      FROM "person" AS "candidate"
      WHERE "candidate"."personGroupId" IN (SELECT "personGroupId" FROM "person" GROUP BY "personGroupId" HAVING count(*) > 1)
    ) AS "own"
  ) AS "ranked" ON "ranked"."ownerId" = "person"."ownerId" AND "ranked"."personGroupId" = "person"."personGroupId"
  WHERE "ranked"."rank" > 1 AND NOT "ranked"."hasFaces"
  ON CONFLICT DO NOTHING;

DELETE FROM "person"
  USING "person_group_split_person" AS "parked"
  WHERE "person"."ownerId" = "parked"."ownerId" AND "person"."personGroupId" = "parked"."personGroupId";

WITH "moved" AS MATERIALIZED (
    SELECT "ranked"."ownerId", "ranked"."personGroupId" AS "originalGroupId", uuid_generate_v4() AS "splitGroupId"
    FROM (
      SELECT "ownerId", "personGroupId", row_number() OVER (PARTITION BY "personGroupId" ORDER BY "createdAt", "ownerId") AS "rank"
      FROM "person"
    ) AS "ranked"
    WHERE "ranked"."rank" > 1
  ),
  "groups" AS (
    INSERT INTO "person_group" ("id", "clusterGroupId")
    SELECT "moved"."splitGroupId", "person_group"."clusterGroupId"
    FROM "moved" INNER JOIN "person_group" ON "person_group"."id" = "moved"."originalGroupId"
  ),
  "people" AS (
    UPDATE "person" SET "personGroupId" = "moved"."splitGroupId"
    FROM "moved"
    WHERE "person"."ownerId" = "moved"."ownerId" AND "person"."personGroupId" = "moved"."originalGroupId"
  ),
  "faces" AS (
    UPDATE "asset_face" SET "personGroupId" = "moved"."splitGroupId"
    FROM "moved", "asset"
    WHERE "asset_face"."personGroupId" = "moved"."originalGroupId"
      AND "asset"."id" = "asset_face"."assetId"
      AND "asset"."ownerId" = "moved"."ownerId"
  ),
  "audit" AS (
    INSERT INTO "person_audit" ("personGroupId", "ownerId")
    SELECT "originalGroupId", "ownerId" FROM "moved"
  )
  INSERT INTO "person_group_split" ("splitGroupId", "originalGroupId", "ownerId")
  SELECT "splitGroupId", "originalGroupId", "ownerId" FROM "moved";
