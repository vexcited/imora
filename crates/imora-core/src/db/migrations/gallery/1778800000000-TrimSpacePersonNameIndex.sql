DROP INDEX IF EXISTS "shared_space_person_space_name_idx";

CREATE INDEX "shared_space_person_space_name_idx" ON "shared_space_person" ("spaceId", "isHidden", NULLIF(BTRIM("name"), ''), (CASE WHEN NULLIF(BTRIM("name"), '') IS NULL THEN "assetCount" END) DESC, "id");

DELETE FROM "migration_overrides" WHERE "name" = 'index_shared_space_person_space_name_idx';

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_shared_space_person_space_name_idx', '{"type":"index","name":"shared_space_person_space_name_idx","sql":"CREATE INDEX \"shared_space_person_space_name_idx\" ON \"shared_space_person\" (\"spaceId\", \"isHidden\", NULLIF(BTRIM(\"name\"), ''''), (CASE WHEN NULLIF(BTRIM(\"name\"), '''') IS NULL THEN \"assetCount\" END) DESC, \"id\");"}'::jsonb);
