CREATE UNIQUE INDEX "face_repair_scan_in_flight_uq" ON "face_repair_scan" ("status") WHERE "status" IN ('pending', 'running');

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_face_repair_scan_in_flight_uq', '{"type":"index","name":"face_repair_scan_in_flight_uq","sql":"CREATE UNIQUE INDEX \"face_repair_scan_in_flight_uq\" ON \"face_repair_scan\" (\"status\") WHERE \"status\" IN (''pending'', ''running'');"}'::jsonb) ON CONFLICT ("name") DO NOTHING;
