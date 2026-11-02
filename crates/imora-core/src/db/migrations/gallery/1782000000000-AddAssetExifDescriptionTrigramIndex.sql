CREATE INDEX IF NOT EXISTS "idx_asset_exif_description_trigram" ON "asset_exif" USING gin (f_unaccent("description") gin_trgm_ops);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('index_idx_asset_exif_description_trigram', '{"type":"index","name":"idx_asset_exif_description_trigram","sql":"CREATE INDEX \"idx_asset_exif_description_trigram\" ON \"asset_exif\" USING gin (f_unaccent(\"description\") gin_trgm_ops);"}'::jsonb) ON CONFLICT ("name") DO NOTHING;
