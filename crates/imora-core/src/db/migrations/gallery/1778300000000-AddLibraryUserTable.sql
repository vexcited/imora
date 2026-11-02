CREATE TABLE "library_user" (
      "userId"    uuid NOT NULL REFERENCES "user"(id) ON UPDATE CASCADE ON DELETE CASCADE,
      "libraryId" uuid NOT NULL REFERENCES "library"(id) ON UPDATE CASCADE ON DELETE CASCADE,
      "createId"  uuid NOT NULL DEFAULT immich_uuid_v7(),
      "createdAt" timestamp with time zone NOT NULL DEFAULT now(),
      CONSTRAINT "library_user_pkey" PRIMARY KEY ("userId", "libraryId")
    );

CREATE INDEX "library_user_userId_createId_idx" ON "library_user" ("userId", "createId");

CREATE OR REPLACE FUNCTION library_after_insert()
  RETURNS TRIGGER
  LANGUAGE PLPGSQL
  AS $$
    BEGIN
      INSERT INTO library_user ("userId", "libraryId", "createId", "createdAt")
      SELECT "ownerId", "id", "createId", "createdAt"
      FROM inserted_rows
      WHERE "ownerId" IS NOT NULL AND "deletedAt" IS NULL
      ON CONFLICT DO NOTHING;
      RETURN NULL;
    END
  $$;

CREATE OR REPLACE TRIGGER "library_after_insert"
  AFTER INSERT ON "library"
  REFERENCING NEW TABLE AS "inserted_rows"
  FOR EACH STATEMENT
  EXECUTE FUNCTION library_after_insert();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('function_library_after_insert', '{"type":"function","name":"library_after_insert","sql":"CREATE OR REPLACE FUNCTION library_after_insert()\n  RETURNS TRIGGER\n  LANGUAGE PLPGSQL\n  AS $$\n    BEGIN\n      INSERT INTO library_user (\"userId\", \"libraryId\", \"createId\", \"createdAt\")\n      SELECT \"ownerId\", \"id\", \"createId\", \"createdAt\"\n      FROM inserted_rows\n      WHERE \"ownerId\" IS NOT NULL AND \"deletedAt\" IS NULL\n      ON CONFLICT DO NOTHING;\n      RETURN NULL;\n    END\n  $$;"}'::jsonb);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_library_after_insert', '{"type":"trigger","name":"library_after_insert","sql":"CREATE OR REPLACE TRIGGER \"library_after_insert\"\n  AFTER INSERT ON \"library\"\n  REFERENCING NEW TABLE AS \"inserted_rows\"\n  FOR EACH STATEMENT\n  EXECUTE FUNCTION library_after_insert();"}'::jsonb);

CREATE OR REPLACE FUNCTION shared_space_member_after_insert_library()
  RETURNS TRIGGER
  LANGUAGE PLPGSQL
  AS $$
    BEGIN
      INSERT INTO library_user ("userId", "libraryId")
      SELECT DISTINCT ir."userId", ssl."libraryId"
      FROM inserted_rows ir
      INNER JOIN shared_space_library ssl ON ssl."spaceId" = ir."spaceId"
      ON CONFLICT DO NOTHING;

      UPDATE library
      SET "updatedAt" = clock_timestamp(), "updateId" = immich_uuid_v7(clock_timestamp())
      WHERE "id" IN (
        SELECT DISTINCT ssl."libraryId"
        FROM inserted_rows ir
        INNER JOIN shared_space_library ssl ON ssl."spaceId" = ir."spaceId"
      );
      RETURN NULL;
    END
  $$;

CREATE OR REPLACE TRIGGER "shared_space_member_after_insert_library"
  AFTER INSERT ON "shared_space_member"
  REFERENCING NEW TABLE AS "inserted_rows"
  FOR EACH STATEMENT
  EXECUTE FUNCTION shared_space_member_after_insert_library();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('function_shared_space_member_after_insert_library', '{"type":"function","name":"shared_space_member_after_insert_library","sql":"CREATE OR REPLACE FUNCTION shared_space_member_after_insert_library()\n  RETURNS TRIGGER\n  LANGUAGE PLPGSQL\n  AS $$\n    BEGIN\n      INSERT INTO library_user (\"userId\", \"libraryId\")\n      SELECT DISTINCT ir.\"userId\", ssl.\"libraryId\"\n      FROM inserted_rows ir\n      INNER JOIN shared_space_library ssl ON ssl.\"spaceId\" = ir.\"spaceId\"\n      ON CONFLICT DO NOTHING;\n\n      UPDATE library\n      SET \"updatedAt\" = clock_timestamp(), \"updateId\" = immich_uuid_v7(clock_timestamp())\n      WHERE \"id\" IN (\n        SELECT DISTINCT ssl.\"libraryId\"\n        FROM inserted_rows ir\n        INNER JOIN shared_space_library ssl ON ssl.\"spaceId\" = ir.\"spaceId\"\n      );\n      RETURN NULL;\n    END\n  $$;"}'::jsonb);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_shared_space_member_after_insert_library', '{"type":"trigger","name":"shared_space_member_after_insert_library","sql":"CREATE OR REPLACE TRIGGER \"shared_space_member_after_insert_library\"\n  AFTER INSERT ON \"shared_space_member\"\n  REFERENCING NEW TABLE AS \"inserted_rows\"\n  FOR EACH STATEMENT\n  EXECUTE FUNCTION shared_space_member_after_insert_library();"}'::jsonb);

CREATE OR REPLACE FUNCTION shared_space_library_after_insert_user()
  RETURNS TRIGGER
  LANGUAGE PLPGSQL
  AS $$
    BEGIN
      INSERT INTO library_user ("userId", "libraryId")
      SELECT DISTINCT ssm."userId", ir."libraryId"
      FROM inserted_rows ir
      INNER JOIN shared_space_member ssm ON ssm."spaceId" = ir."spaceId"
      ON CONFLICT DO NOTHING;

      UPDATE library
      SET "updatedAt" = clock_timestamp(), "updateId" = immich_uuid_v7(clock_timestamp())
      WHERE "id" IN (SELECT DISTINCT "libraryId" FROM inserted_rows);
      RETURN NULL;
    END
  $$;

CREATE OR REPLACE TRIGGER "shared_space_library_after_insert_user"
  AFTER INSERT ON "shared_space_library"
  REFERENCING NEW TABLE AS "inserted_rows"
  FOR EACH STATEMENT
  EXECUTE FUNCTION shared_space_library_after_insert_user();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('function_shared_space_library_after_insert_user', '{"type":"function","name":"shared_space_library_after_insert_user","sql":"CREATE OR REPLACE FUNCTION shared_space_library_after_insert_user()\n  RETURNS TRIGGER\n  LANGUAGE PLPGSQL\n  AS $$\n    BEGIN\n      INSERT INTO library_user (\"userId\", \"libraryId\")\n      SELECT DISTINCT ssm.\"userId\", ir.\"libraryId\"\n      FROM inserted_rows ir\n      INNER JOIN shared_space_member ssm ON ssm.\"spaceId\" = ir.\"spaceId\"\n      ON CONFLICT DO NOTHING;\n\n      UPDATE library\n      SET \"updatedAt\" = clock_timestamp(), \"updateId\" = immich_uuid_v7(clock_timestamp())\n      WHERE \"id\" IN (SELECT DISTINCT \"libraryId\" FROM inserted_rows);\n      RETURN NULL;\n    END\n  $$;"}'::jsonb);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_shared_space_library_after_insert_user', '{"type":"trigger","name":"shared_space_library_after_insert_user","sql":"CREATE OR REPLACE TRIGGER \"shared_space_library_after_insert_user\"\n  AFTER INSERT ON \"shared_space_library\"\n  REFERENCING NEW TABLE AS \"inserted_rows\"\n  FOR EACH STATEMENT\n  EXECUTE FUNCTION shared_space_library_after_insert_user();"}'::jsonb);

CREATE OR REPLACE FUNCTION library_user_delete_after_audit()
  RETURNS TRIGGER
  LANGUAGE PLPGSQL
  AS $$
    BEGIN
      DELETE FROM library_user lu
      USING inserted_rows ir
      WHERE lu."userId" = ir."userId"
        AND lu."libraryId" = ir."libraryId";
      RETURN NULL;
    END
  $$;

CREATE OR REPLACE TRIGGER "library_user_delete_after_audit"
  AFTER INSERT ON "library_audit"
  REFERENCING NEW TABLE AS "inserted_rows"
  FOR EACH STATEMENT
  EXECUTE FUNCTION library_user_delete_after_audit();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('function_library_user_delete_after_audit', '{"type":"function","name":"library_user_delete_after_audit","sql":"CREATE OR REPLACE FUNCTION library_user_delete_after_audit()\n  RETURNS TRIGGER\n  LANGUAGE PLPGSQL\n  AS $$\n    BEGIN\n      DELETE FROM library_user lu\n      USING inserted_rows ir\n      WHERE lu.\"userId\" = ir.\"userId\"\n        AND lu.\"libraryId\" = ir.\"libraryId\";\n      RETURN NULL;\n    END\n  $$;"}'::jsonb);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_library_user_delete_after_audit', '{"type":"trigger","name":"library_user_delete_after_audit","sql":"CREATE OR REPLACE TRIGGER \"library_user_delete_after_audit\"\n  AFTER INSERT ON \"library_audit\"\n  REFERENCING NEW TABLE AS \"inserted_rows\"\n  FOR EACH STATEMENT\n  EXECUTE FUNCTION library_user_delete_after_audit();"}'::jsonb);

INSERT INTO library_user ("userId", "libraryId", "createId", "createdAt")
    SELECT "ownerId", "id", "createId", "createdAt"
    FROM library
    WHERE "ownerId" IS NOT NULL AND "deletedAt" IS NULL
    ON CONFLICT ("userId", "libraryId") DO NOTHING;

INSERT INTO library_user ("userId", "libraryId")
    SELECT DISTINCT ssm."userId", ssl."libraryId"
    FROM shared_space_library ssl
    INNER JOIN shared_space_member ssm ON ssl."spaceId" = ssm."spaceId"
    ON CONFLICT ("userId", "libraryId") DO NOTHING;
