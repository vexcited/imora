ALTER TABLE "asset_quality" ADD "screenshotVersion" smallint;

UPDATE "asset_quality" SET "screenshotVersion" = "version";

ALTER TABLE "asset_quality" ALTER COLUMN "screenshotVersion" SET NOT NULL;
