ALTER TABLE "asset_face" ADD COLUMN "createdBy" uuid REFERENCES "user" ("id") ON DELETE SET NULL;

CREATE INDEX "asset_face_createdBy_idx" ON "asset_face" ("createdBy");
