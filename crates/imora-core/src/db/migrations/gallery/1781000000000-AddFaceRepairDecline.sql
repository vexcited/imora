CREATE TABLE "face_repair_decline" (
      "id" uuid NOT NULL DEFAULT immich_uuid_v7(),
      "type" character varying NOT NULL,
      "assetFaceId" uuid,
      "suspectedOwnerId" uuid,
      "personId" uuid,
      "suspectedOwnerIds" jsonb,
      "declinedBy" uuid,
      "createdAt" timestamp with time zone NOT NULL DEFAULT now(),
      CONSTRAINT "face_repair_decline_pkey" PRIMARY KEY ("id"),
      CONSTRAINT "face_repair_decline_assetFaceId_fkey" FOREIGN KEY ("assetFaceId") REFERENCES "asset_face" ("id") ON DELETE CASCADE,
      CONSTRAINT "face_repair_decline_suspectedOwnerId_fkey" FOREIGN KEY ("suspectedOwnerId") REFERENCES ${personTable} ("id") ON DELETE CASCADE,
      CONSTRAINT "face_repair_decline_personId_fkey" FOREIGN KEY ("personId") REFERENCES ${personTable} ("id") ON DELETE CASCADE,
      CONSTRAINT "face_repair_decline_declinedBy_fkey" FOREIGN KEY ("declinedBy") REFERENCES "user" ("id") ON DELETE SET NULL
    );

CREATE INDEX "face_repair_decline_assetFaceId_idx" ON "face_repair_decline" ("assetFaceId");

CREATE INDEX "face_repair_decline_personId_idx" ON "face_repair_decline" ("personId");

CREATE UNIQUE INDEX "face_repair_decline_face_owner_uq" ON "face_repair_decline" ("assetFaceId", "suspectedOwnerId");
