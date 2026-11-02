CREATE TABLE "album_space_asset" (
      "albumId"   uuid NOT NULL REFERENCES "album"(id) ON UPDATE CASCADE ON DELETE CASCADE,
      "assetId"   uuid NOT NULL REFERENCES "asset"(id) ON UPDATE CASCADE ON DELETE CASCADE,
      "spaceId"   uuid NOT NULL REFERENCES "shared_space"(id) ON DELETE CASCADE,
      "addedById" uuid REFERENCES "user"(id) ON UPDATE CASCADE ON DELETE SET NULL,
      "addedAt"   timestamp with time zone NOT NULL DEFAULT now(),
      "createId"  uuid NOT NULL DEFAULT immich_uuid_v7(),
      "createdAt" timestamp with time zone NOT NULL DEFAULT now(),
      CONSTRAINT "album_space_asset_pkey" PRIMARY KEY ("albumId", "assetId")
    );

CREATE INDEX "album_space_asset_spaceId_idx" ON "album_space_asset" ("spaceId");

CREATE INDEX "album_space_asset_assetId_idx" ON "album_space_asset" ("assetId");

CREATE INDEX "album_space_asset_addedById_idx" ON "album_space_asset" ("addedById");

CREATE INDEX "album_space_asset_createId_idx" ON "album_space_asset" ("createId");
