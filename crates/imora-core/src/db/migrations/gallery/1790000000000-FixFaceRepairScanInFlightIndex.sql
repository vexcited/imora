UPDATE "face_repair_scan"
       SET "status" = 'failed', "error" = 'superseded by in-flight uniqueness repair'
     WHERE "status" IN ('pending', 'running')
       AND "id" <> (
         SELECT "id" FROM "face_repair_scan" WHERE "status" IN ('pending', 'running') ORDER BY "createdAt" DESC LIMIT 1
       );

DROP INDEX IF EXISTS "face_repair_scan_in_flight_uq";

CREATE UNIQUE INDEX "face_repair_scan_in_flight_uq" ON "face_repair_scan" ((true)) WHERE "status" IN ('pending', 'running');

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_face_repair_scan_in_flight_uq', '{"type":"index","name":"face_repair_scan_in_flight_uq","sql":"CREATE UNIQUE INDEX \"face_repair_scan_in_flight_uq\" ON \"face_repair_scan\" ((true)) WHERE (\"status\" IN (''pending'', ''running''));"}'::jsonb) ON CONFLICT ("name") DO UPDATE SET "value" = EXCLUDED."value";
