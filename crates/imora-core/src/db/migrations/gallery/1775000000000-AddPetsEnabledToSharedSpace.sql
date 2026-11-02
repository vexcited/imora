ALTER TABLE "shared_space" ADD "petsEnabled" boolean NOT NULL DEFAULT true;

ALTER TABLE "shared_space_person" ADD "type" character varying NOT NULL DEFAULT 'person';
