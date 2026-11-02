CREATE OR REPLACE FUNCTION shared_space_album_after_insert_user()
  RETURNS TRIGGER
  LANGUAGE PLPGSQL
  AS $$
    BEGIN
      INSERT INTO shared_space_album_user ("userId", "albumId")
      SELECT DISTINCT ssm."userId", ir."albumId"
      FROM inserted_rows ir
      INNER JOIN shared_space_member ssm ON ssm."spaceId" = ir."spaceId"
      ON CONFLICT ("userId", "albumId")
      DO UPDATE SET "createId" = immich_uuid_v7(), "createdAt" = now();

      UPDATE album
      SET "updatedAt" = clock_timestamp(), "updateId" = immich_uuid_v7(clock_timestamp())
      WHERE "id" IN (SELECT DISTINCT "albumId" FROM inserted_rows);
      RETURN NULL;
    END
  $$;

UPDATE "migration_overrides"
  SET "value" = '{"type":"function","name":"shared_space_album_after_insert_user","sql":"CREATE OR REPLACE FUNCTION shared_space_album_after_insert_user()\n  RETURNS TRIGGER\n  LANGUAGE PLPGSQL\n  AS $$\n    BEGIN\n      INSERT INTO shared_space_album_user (\"userId\", \"albumId\")\n      SELECT DISTINCT ssm.\"userId\", ir.\"albumId\"\n      FROM inserted_rows ir\n      INNER JOIN shared_space_member ssm ON ssm.\"spaceId\" = ir.\"spaceId\"\n      ON CONFLICT (\"userId\", \"albumId\")\n      DO UPDATE SET \"createId\" = immich_uuid_v7(), \"createdAt\" = now();\n\n      UPDATE album\n      SET \"updatedAt\" = clock_timestamp(), \"updateId\" = immich_uuid_v7(clock_timestamp())\n      WHERE \"id\" IN (SELECT DISTINCT \"albumId\" FROM inserted_rows);\n      RETURN NULL;\n    END\n  $$;"}'::jsonb
  WHERE "name" = 'function_shared_space_album_after_insert_user';
