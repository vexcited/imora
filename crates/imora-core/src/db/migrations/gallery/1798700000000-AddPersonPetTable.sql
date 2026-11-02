CREATE TABLE "person_pet" (
      "personGroupId" uuid NOT NULL,
      "species" character varying,
      CONSTRAINT "person_pet_pkey" PRIMARY KEY ("personGroupId"),
      CONSTRAINT "person_pet_personGroupId_fkey" FOREIGN KEY ("personGroupId") REFERENCES "person_group" ("id") ON UPDATE CASCADE ON DELETE CASCADE
    );

INSERT INTO "person_pet" ("personGroupId", "species")
    SELECT "personGroupId", "species" FROM "person" WHERE "type" = 'pet';

ALTER TABLE "person" DROP COLUMN "species";

ALTER TABLE "person" DROP COLUMN "type";
