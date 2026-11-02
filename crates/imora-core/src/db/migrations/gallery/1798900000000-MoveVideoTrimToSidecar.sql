CREATE TABLE "asset_video_trim" (
  "assetId" uuid NOT NULL,
  "startTime" double precision NOT NULL,
  "endTime" double precision NOT NULL,
  "duration" integer,
  CONSTRAINT "asset_video_trim_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES "asset" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
  CONSTRAINT "asset_video_trim_pkey" PRIMARY KEY ("assetId")
);

INSERT INTO "asset_video_trim" ("assetId", "startTime", "endTime", "duration")
    SELECT e."assetId",
           (e."parameters"->>'startTime')::double precision,
           (e."parameters"->>'endTime')::double precision,
           CASE
             WHEN a."duration" IS DISTINCT FROM round((e."parameters"->>'originalDuration')::double precision * 1000)
             THEN a."duration"
           END
      FROM "asset_edit" e
      JOIN "asset" a ON a."id" = e."assetId"
     WHERE e."action" = 'trim'
     ORDER BY e."sequence"
        ON CONFLICT ("assetId") DO NOTHING;

UPDATE "asset"
       SET "duration" = round((e."parameters"->>'originalDuration')::double precision * 1000)::integer
      FROM "asset_edit" e
     WHERE e."assetId" = "asset"."id"
       AND e."action" = 'trim'
       AND e."parameters" ? 'originalDuration'
       AND "asset"."duration" IS DISTINCT FROM round((e."parameters"->>'originalDuration')::double precision * 1000);

DELETE FROM "asset_edit" WHERE "action" = 'trim';

UPDATE "asset" SET "isEdited" = true
      FROM "asset_video_trim" t
     WHERE t."assetId" = "asset"."id" AND NOT "asset"."isEdited";
