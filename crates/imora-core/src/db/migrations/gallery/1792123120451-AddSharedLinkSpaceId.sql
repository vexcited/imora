ALTER TABLE "shared_link"
    ADD COLUMN "spaceId" uuid REFERENCES "shared_space" ("id") ON UPDATE CASCADE ON DELETE SET NULL;

CREATE INDEX "shared_link_spaceId_idx" ON "shared_link" ("spaceId");
