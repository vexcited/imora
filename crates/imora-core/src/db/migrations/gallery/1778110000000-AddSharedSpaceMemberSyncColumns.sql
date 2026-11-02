ALTER TABLE "shared_space_member" ADD COLUMN "createId" uuid NOT NULL DEFAULT immich_uuid_v7();

ALTER TABLE "shared_space_member" ADD COLUMN "createdAt" timestamp with time zone NOT NULL DEFAULT now();

ALTER TABLE "shared_space_member" ADD COLUMN "updateId" uuid NOT NULL DEFAULT immich_uuid_v7();

ALTER TABLE "shared_space_member" ADD COLUMN "updatedAt" timestamp with time zone NOT NULL DEFAULT now();

CREATE INDEX "shared_space_member_createId_idx" ON "shared_space_member" ("createId");

CREATE INDEX "shared_space_member_updateId_idx" ON "shared_space_member" ("updateId");

UPDATE "shared_space_member" SET "createdAt" = "joinedAt";

CREATE OR REPLACE FUNCTION shared_space_member_after_insert()
  RETURNS TRIGGER
  LANGUAGE PLPGSQL
  AS $$
    BEGIN
      UPDATE shared_space SET "updatedAt" = clock_timestamp(), "updateId" = immich_uuid_v7(clock_timestamp())
      WHERE "id" IN (SELECT DISTINCT "spaceId" FROM inserted_rows);
      RETURN NULL;
    END
  $$;

CREATE OR REPLACE TRIGGER "shared_space_member_updatedAt"
  BEFORE UPDATE ON "shared_space_member"
  FOR EACH ROW
  EXECUTE FUNCTION updated_at();

CREATE OR REPLACE TRIGGER "shared_space_member_after_insert"
  AFTER INSERT ON "shared_space_member"
  REFERENCING NEW TABLE AS "inserted_rows"
  FOR EACH STATEMENT
  EXECUTE FUNCTION shared_space_member_after_insert();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('function_shared_space_member_after_insert', '{"type":"function","name":"shared_space_member_after_insert","sql":"CREATE OR REPLACE FUNCTION shared_space_member_after_insert()\n  RETURNS TRIGGER\n  LANGUAGE PLPGSQL\n  AS $$\n    BEGIN\n      UPDATE shared_space SET \"updatedAt\" = clock_timestamp(), \"updateId\" = immich_uuid_v7(clock_timestamp())\n      WHERE \"id\" IN (SELECT DISTINCT \"spaceId\" FROM inserted_rows);\n      RETURN NULL;\n    END\n  $$;"}'::jsonb);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_shared_space_member_updatedAt', '{"type":"trigger","name":"shared_space_member_updatedAt","sql":"CREATE OR REPLACE TRIGGER \"shared_space_member_updatedAt\"\n  BEFORE UPDATE ON \"shared_space_member\"\n  FOR EACH ROW\n  EXECUTE FUNCTION updated_at();"}'::jsonb);

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_shared_space_member_after_insert', '{"type":"trigger","name":"shared_space_member_after_insert","sql":"CREATE OR REPLACE TRIGGER \"shared_space_member_after_insert\"\n  AFTER INSERT ON \"shared_space_member\"\n  REFERENCING NEW TABLE AS \"inserted_rows\"\n  FOR EACH STATEMENT\n  EXECUTE FUNCTION shared_space_member_after_insert();"}'::jsonb);
