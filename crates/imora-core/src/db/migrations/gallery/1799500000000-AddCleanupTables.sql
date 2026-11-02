CREATE INDEX "asset_localMonthDay_idx" ON "asset" ("ownerId", ((extract(month from ("localDateTime" at time zone 'UTC')) * 100 + extract(day from ("localDateTime" at time zone 'UTC')))::smallint), "localDateTime") WHERE ("deletedAt" IS NULL AND "visibility" IN ('timeline', 'archive') AND "isOffline" = false);

CREATE INDEX "asset_cleanup_localDateTime_idx" ON "asset" ("ownerId", "localDateTime", "id") WHERE ("deletedAt" IS NULL AND "visibility" IN ('timeline', 'archive') AND "isOffline" = false);

CREATE INDEX "asset_exif_fileSizeInByte_idx" ON "asset_exif" ("fileSizeInByte");

ALTER TABLE "asset_job_status_gallery" ADD "qualityAnalyzedAt" timestamp with time zone;

CREATE TABLE "asset_quality" (
  "assetId" uuid NOT NULL,
  "ownerId" uuid NOT NULL,
  "sharpness" real,
  "brightness" real,
  "clippedDark" real,
  "clippedBright" real,
  "isScreenshot" boolean NOT NULL DEFAULT false,
  "version" smallint NOT NULL,
  CONSTRAINT "asset_quality_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES "asset" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
  CONSTRAINT "asset_quality_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "user" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
  CONSTRAINT "asset_quality_pkey" PRIMARY KEY ("assetId")
);

CREATE INDEX "asset_quality_ownerId_screenshot_idx" ON "asset_quality" ("ownerId") WHERE ("isScreenshot" = true);

CREATE INDEX "asset_quality_ownerId_sharpness_idx" ON "asset_quality" ("ownerId", "sharpness");

CREATE TABLE "cleanup_day_review" (
  "userId" uuid NOT NULL,
  "monthDay" smallint NOT NULL,
  "reviewedAt" timestamp with time zone NOT NULL,
  CONSTRAINT "cleanup_day_review_userId_fkey" FOREIGN KEY ("userId") REFERENCES "user" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
  CONSTRAINT "cleanup_day_review_pkey" PRIMARY KEY ("userId", "monthDay")
);

CREATE TABLE "cleanup_decision" (
  "userId" uuid NOT NULL,
  "queue" character varying NOT NULL,
  "assetId" uuid NOT NULL,
  "decision" character varying NOT NULL DEFAULT 'keep',
  "createdAt" timestamp with time zone NOT NULL DEFAULT now(),
  CONSTRAINT "cleanup_decision_userId_fkey" FOREIGN KEY ("userId") REFERENCES "user" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
  CONSTRAINT "cleanup_decision_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES "asset" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
  CONSTRAINT "cleanup_decision_pkey" PRIMARY KEY ("userId", "queue", "assetId")
);

CREATE INDEX "cleanup_decision_assetId_idx" ON "cleanup_decision" ("assetId");

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_asset_localMonthDay_idx', '{"type":"index","name":"asset_localMonthDay_idx","sql":"CREATE INDEX \"asset_localMonthDay_idx\" ON \"asset\" (\"ownerId\", ((extract(month from (\"localDateTime\" at time zone ''UTC'')) * 100 + extract(day from (\"localDateTime\" at time zone ''UTC'')))::smallint), \"localDateTime\") WHERE (\"deletedAt\" IS NULL AND \"visibility\" IN (''timeline'', ''archive'') AND \"isOffline\" = false);"}'::jsonb);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_asset_cleanup_localDateTime_idx', '{"type":"index","name":"asset_cleanup_localDateTime_idx","sql":"CREATE INDEX \"asset_cleanup_localDateTime_idx\" ON \"asset\" (\"ownerId\", \"localDateTime\", \"id\") WHERE (\"deletedAt\" IS NULL AND \"visibility\" IN (''timeline'', ''archive'') AND \"isOffline\" = false);"}'::jsonb);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_asset_quality_ownerId_screenshot_idx', '{"type":"index","name":"asset_quality_ownerId_screenshot_idx","sql":"CREATE INDEX \"asset_quality_ownerId_screenshot_idx\" ON \"asset_quality\" (\"ownerId\") WHERE (\"isScreenshot\" = true);"}'::jsonb);
