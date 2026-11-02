CREATE TABLE "asset_job_status_gallery" (
      "assetId" uuid NOT NULL,
      "petsDetectedAt" timestamp with time zone,
      "classifiedAt" timestamp with time zone,
      CONSTRAINT "asset_job_status_gallery_pkey" PRIMARY KEY ("assetId"),
      CONSTRAINT "asset_job_status_gallery_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES "asset" ("id") ON UPDATE CASCADE ON DELETE CASCADE
    );

INSERT INTO "asset_job_status_gallery" ("assetId", "petsDetectedAt", "classifiedAt")
    SELECT "assetId", "petsDetectedAt", "classifiedAt"
    FROM "asset_job_status"
    WHERE "petsDetectedAt" IS NOT NULL OR "classifiedAt" IS NOT NULL;

ALTER TABLE "asset_job_status" DROP COLUMN "petsDetectedAt";

ALTER TABLE "asset_job_status" DROP COLUMN "classifiedAt";
