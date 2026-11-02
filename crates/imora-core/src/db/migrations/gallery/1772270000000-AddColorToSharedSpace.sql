ALTER TABLE "shared_space" ADD "color" character varying(20);

UPDATE "shared_space" SET "color" = 'primary' WHERE "color" IS NULL;
