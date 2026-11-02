CREATE OR REPLACE FUNCTION library_after_insert()
  RETURNS TRIGGER
  LANGUAGE PLPGSQL
  AS $$
    BEGIN
      INSERT INTO library_user ("userId", "libraryId", "createdAt")
      SELECT "ownerId", "id", "createdAt"
      FROM inserted_rows
      WHERE "ownerId" IS NOT NULL AND "deletedAt" IS NULL
      ON CONFLICT DO NOTHING;
      RETURN NULL;
    END
  $$;

UPDATE "migration_overrides"
  SET "value" = '{"type":"function","name":"library_after_insert","sql":"CREATE OR REPLACE FUNCTION library_after_insert()\n  RETURNS TRIGGER\n  LANGUAGE PLPGSQL\n  AS $$\n    BEGIN\n      INSERT INTO library_user (\"userId\", \"libraryId\", \"createdAt\")\n      SELECT \"ownerId\", \"id\", \"createdAt\"\n      FROM inserted_rows\n      WHERE \"ownerId\" IS NOT NULL AND \"deletedAt\" IS NULL\n      ON CONFLICT DO NOTHING;\n      RETURN NULL;\n    END\n  $$;"}'::jsonb
  WHERE "name" = 'function_library_after_insert';

DROP INDEX IF EXISTS "library_createId_idx";

ALTER TABLE "library" DROP COLUMN IF EXISTS "createId";
