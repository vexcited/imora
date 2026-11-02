ALTER TABLE "shared_space" ADD "thumbnailAssetId" uuid;

ALTER TABLE "shared_space" ADD CONSTRAINT "shared_space_thumbnailAssetId_fkey" FOREIGN KEY ("thumbnailAssetId") REFERENCES "asset" ("id") ON DELETE SET NULL;

CREATE INDEX "shared_space_thumbnailAssetId_idx" ON "shared_space" ("thumbnailAssetId");
