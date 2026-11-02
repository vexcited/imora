alter table "shared_space" add column "faceRecognitionEnabled" boolean default true not null;

create table "shared_space_person" ("id" uuid default uuid_generate_v4() primary key, "spaceId" uuid not null references "shared_space" ("id") on delete cascade, "name" varchar default '' not null, "representativeFaceId" uuid references "asset_face" ("id") on delete set null, "thumbnailPath" varchar default '' not null, "isHidden" boolean default false not null, "birthDate" date, "createdAt" timestamptz default now() not null, "updatedAt" timestamptz default now() not null, "updateId" uuid default immich_uuid_v7() not null);

create index "shared_space_person_updateId_idx" on "shared_space_person" ("updateId");

create index "shared_space_person_spaceId_idx" on "shared_space_person" ("spaceId");

create index "shared_space_person_representativeFaceId_idx" on "shared_space_person" ("representativeFaceId");

CREATE TRIGGER "shared_space_person_updatedAt"
    BEFORE UPDATE ON "shared_space_person"
    FOR EACH ROW EXECUTE FUNCTION updated_at();

INSERT INTO "migration_overrides" ("name", "value") VALUES ('trigger_shared_space_person_updatedAt', '{"type":"trigger","name":"shared_space_person_updatedAt","sql":"CREATE OR REPLACE TRIGGER \"shared_space_person_updatedAt\"\n  BEFORE UPDATE ON \"shared_space_person\"\n  FOR EACH ROW\n  EXECUTE FUNCTION updated_at();"}'::jsonb);

create table "shared_space_person_face" ("personId" uuid not null references "shared_space_person" ("id") on delete cascade, "assetFaceId" uuid not null references "asset_face" ("id") on delete cascade, constraint "shared_space_person_face_pkey" primary key ("personId", "assetFaceId"));

create index "shared_space_person_face_assetFaceId_idx" on "shared_space_person_face" ("assetFaceId");

create table "shared_space_person_alias" ("personId" uuid not null references "shared_space_person" ("id") on delete cascade, "userId" uuid not null references "user" ("id") on delete cascade, "alias" varchar not null, constraint "shared_space_person_alias_pkey" primary key ("personId", "userId"));

create index "shared_space_person_alias_userId_idx" on "shared_space_person_alias" ("userId");
