alter table "shared_space_person" add column "representativeFaceSource" varchar default 'auto' not null;

ALTER TABLE "shared_space_person"
    ADD CONSTRAINT "shared_space_person_representativeFaceSource_chk"
    CHECK ("representativeFaceSource" IN ('auto', 'manual'));
