INSERT INTO "person_identity" ("personGroupId", "identityId")
  SELECT "split"."splitGroupId", "kept"."identityId"
  FROM "person_group_split" AS "split"
  INNER JOIN "person_identity" AS "kept" ON "kept"."personGroupId" = "split"."originalGroupId"
  ON CONFLICT ("personGroupId") DO UPDATE SET "identityId" = "excluded"."identityId";

INSERT INTO "person_pet" ("personGroupId", "species")
  SELECT "split"."splitGroupId", "person_pet"."species"
  FROM "person_group_split" AS "split"
  INNER JOIN "person_pet" ON "person_pet"."personGroupId" = "split"."originalGroupId"
  ON CONFLICT DO NOTHING;

CREATE UNIQUE INDEX "person_personGroupId_key" ON "person" ("personGroupId");
