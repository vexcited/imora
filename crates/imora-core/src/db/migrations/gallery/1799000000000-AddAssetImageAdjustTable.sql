CREATE TABLE "asset_image_adjust" (
  "assetId" uuid NOT NULL,
  "exposure" double precision NOT NULL DEFAULT 0,
  "contrast" double precision NOT NULL DEFAULT 0,
  "saturation" double precision NOT NULL DEFAULT 0,
  "invert" boolean NOT NULL DEFAULT false,
  CONSTRAINT "asset_image_adjust_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES "asset" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
  CONSTRAINT "asset_image_adjust_pkey" PRIMARY KEY ("assetId")
);

INSERT INTO "asset_image_adjust" ("assetId", "exposure", "contrast", "saturation", "invert")
    SELECT DISTINCT ON (e."assetId")
           e."assetId",
           coalesce((e."parameters"->>'exposure')::double precision, 0),
           coalesce((e."parameters"->>'contrast')::double precision, 0),
           coalesce((e."parameters"->>'saturation')::double precision, 0),
           coalesce((e."parameters"->>'invert')::boolean, false)
      FROM "asset_edit" e
     WHERE e."action" = 'adjust'
     ORDER BY e."assetId", e."sequence" DESC;

DELETE FROM "asset_edit" WHERE "action" = 'adjust';

UPDATE "asset" SET "isEdited" = true
      FROM "asset_image_adjust" a
     WHERE a."assetId" = "asset"."id" AND NOT "asset"."isEdited";
