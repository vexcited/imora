create table "shared_space_activity" ("id" uuid default uuid_generate_v4() primary key, "spaceId" uuid not null references "shared_space" ("id") on delete cascade, "userId" uuid references "user" ("id") on delete set null, "type" varchar(30) not null, "data" jsonb not null, "createdAt" timestamptz default now() not null);

create index "shared_space_activity_spaceId_createdAt_idx" on "shared_space_activity" ("spaceId", "createdAt");

create index "shared_space_activity_userId_idx" on "shared_space_activity" ("userId");
