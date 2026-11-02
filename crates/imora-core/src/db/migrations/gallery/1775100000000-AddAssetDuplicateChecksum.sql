CREATE TABLE "asset_duplicate_checksum" (
      "assetId" uuid NOT NULL REFERENCES "asset"("id") ON DELETE CASCADE ON UPDATE CASCADE,
      "ownerId" uuid NOT NULL REFERENCES "user"("id") ON DELETE CASCADE ON UPDATE CASCADE,
      "checksum" bytea NOT NULL,
      PRIMARY KEY ("ownerId", "checksum")
    );

CREATE INDEX "asset_duplicate_checksum_assetId_idx" ON "asset_duplicate_checksum" ("assetId");
