CREATE TABLE "storage_migration_log" (
      "id" uuid NOT NULL DEFAULT immich_uuid_v7(),
      "entityType" character varying NOT NULL,
      "entityId" uuid NOT NULL,
      "fileType" character varying,
      "oldPath" text NOT NULL,
      "newPath" text NOT NULL,
      "direction" character varying NOT NULL,
      "batchId" uuid NOT NULL,
      "migratedAt" timestamp with time zone NOT NULL DEFAULT clock_timestamp()
    );

ALTER TABLE "storage_migration_log" ADD CONSTRAINT "storage_migration_log_pkey" PRIMARY KEY ("id");

CREATE INDEX "IDX_storage_migration_log_batchId" ON "storage_migration_log" ("batchId");

CREATE INDEX "IDX_storage_migration_log_entityId" ON "storage_migration_log" ("entityId");
