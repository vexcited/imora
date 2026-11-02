CREATE TABLE "shared_space_library_asset_audit" (
      "id" uuid NOT NULL DEFAULT immich_uuid_v7(),
      "libraryId" uuid NOT NULL,
      "assetId" uuid NOT NULL,
      "deletedAt" timestamp with time zone NOT NULL DEFAULT clock_timestamp(),
      CONSTRAINT "shared_space_library_asset_audit_pkey" PRIMARY KEY ("id")
    );

CREATE INDEX "shared_space_library_asset_audit_libraryId_idx" ON "shared_space_library_asset_audit" ("libraryId");

CREATE INDEX "shared_space_library_asset_audit_assetId_idx" ON "shared_space_library_asset_audit" ("assetId");

CREATE INDEX "shared_space_library_asset_audit_deletedAt_idx" ON "shared_space_library_asset_audit" ("deletedAt");
