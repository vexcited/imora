// fills the local dev database with timeline fixtures, run after `dev/db.sh reset`.
// usage: bun dev/seed.ts [asset count]

import { SQL } from "bun";
import { join } from "node:path";

import { seedAssets } from "./fixtures";

const sql = new SQL(process.env.DB_URL ?? "postgresql://postgres@localhost:5433/immich");
const users = await sql`select id from "user" order by email`;
const count = Number(process.argv[2] ?? 1500);
const seeded = await seedAssets(sql, {
  owners: users.map((u: { id: string }) => u.id),
  mediaDir: join(import.meta.dir, "..", ".dev", "media", "fixtures"),
  count,
});
console.log(`seeded ${seeded.assetIds.length} assets`);
await sql.end();
