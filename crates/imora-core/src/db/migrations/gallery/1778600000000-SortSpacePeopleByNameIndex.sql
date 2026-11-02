DROP INDEX IF EXISTS "shared_space_person_space_count_idx";

CREATE INDEX "shared_space_person_space_name_idx" ON "shared_space_person" ("spaceId", "isHidden", NULLIF("name", ''), (CASE WHEN "name" = '' THEN "assetCount" END) DESC, "id");

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_shared_space_person_space_name_idx', '{"type":"index","name":"shared_space_person_space_name_idx","sql":"CREATE INDEX \"shared_space_person_space_name_idx\" ON \"shared_space_person\" (\"spaceId\", \"isHidden\", NULLIF(\"name\", ''''), (CASE WHEN \"name\" = '''' THEN \"assetCount\" END) DESC, \"id\");"}'::jsonb);
