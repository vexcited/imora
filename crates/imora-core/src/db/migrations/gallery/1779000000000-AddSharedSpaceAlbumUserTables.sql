CREATE TABLE "shared_space_album_user" (
      "userId"   uuid NOT NULL REFERENCES "user"(id) ON UPDATE CASCADE ON DELETE CASCADE,
      "albumId"  uuid NOT NULL REFERENCES "album"(id) ON UPDATE CASCADE ON DELETE CASCADE,
      "createId" uuid NOT NULL DEFAULT immich_uuid_v7(),
      "createdAt" timestamp with time zone NOT NULL DEFAULT now(),
      CONSTRAINT "shared_space_album_user_pkey" PRIMARY KEY ("userId", "albumId")
    );

CREATE INDEX "shared_space_album_user_userId_createId_idx" ON "shared_space_album_user" ("userId", "createId");

CREATE TABLE "shared_space_album_audit" (
      "id"        uuid NOT NULL DEFAULT immich_uuid_v7(),
      "spaceId"   uuid NOT NULL,
      "albumId"   uuid NOT NULL,
      "deletedAt" timestamp with time zone NOT NULL DEFAULT clock_timestamp(),
      CONSTRAINT "shared_space_album_audit_pkey" PRIMARY KEY ("id")
    );

CREATE INDEX "shared_space_album_audit_spaceId_idx" ON "shared_space_album_audit" ("spaceId");

CREATE INDEX "shared_space_album_audit_albumId_idx" ON "shared_space_album_audit" ("albumId");

CREATE INDEX "shared_space_album_audit_deletedAt_idx" ON "shared_space_album_audit" ("deletedAt");

CREATE TABLE "shared_space_album_user_audit" (
      "id"        uuid NOT NULL DEFAULT immich_uuid_v7(),
      "albumId"   uuid NOT NULL,
      "userId"    uuid NOT NULL,
      "deletedAt" timestamp with time zone NOT NULL DEFAULT clock_timestamp(),
      CONSTRAINT "shared_space_album_user_audit_pkey" PRIMARY KEY ("id")
    );

CREATE INDEX "shared_space_album_user_audit_albumId_idx" ON "shared_space_album_user_audit" ("albumId");

CREATE INDEX "shared_space_album_user_audit_userId_idx" ON "shared_space_album_user_audit" ("userId");

CREATE INDEX "shared_space_album_user_audit_deletedAt_idx" ON "shared_space_album_user_audit" ("deletedAt");
