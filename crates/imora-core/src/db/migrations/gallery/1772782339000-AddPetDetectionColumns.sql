ALTER TABLE "person" ADD "type" character varying NOT NULL DEFAULT 'person';

ALTER TABLE "person" ADD "species" character varying;

ALTER TABLE "asset_job_status" ADD "petsDetectedAt" timestamp with time zone;
