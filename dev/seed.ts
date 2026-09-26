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

// gallery imports geonames into `geodata_places`, a few rows are enough to search places locally.
const [{ count: places }] = await sql`select count(*)::int as count from geodata_places`;
if (!places) {
  const place = (id: number, name: string, latitude: number, longitude: number, countryCode: string, admin1Name: string | null, admin2Name: string | null, alternateNames: string | null) =>
    ({ id, name, latitude, longitude, countryCode, admin1Name, admin2Name, alternateNames, modificationDate: "2024-01-01" });
  await sql`insert into geodata_places ${sql([
    place(1, "Paris", 48.85341, 2.3488, "FR", "Île-de-France", "Paris", "Lutèce,Parigi"),
    place(2, "Paris", 33.66094, -95.55551, "US", "Texas", "Lamar County", null),
    place(3, "Limoges", 45.83153, 1.2578, "FR", "Nouvelle-Aquitaine", "Haute-Vienne", "Lemòtges"),
    place(4, "Kyoto", 35.02107, 135.75385, "JP", "Kyoto", null, "Kyōto,京都市"),
    place(5, "Reykjavík", 64.13548, -21.89541, "IS", "Capital Region", "Reykjavíkurborg", "Reykjavik"),
    place(6, "Parignargues", 43.87306, 4.2125, "FR", "Occitanie", "Gard", null),
  ])}`;
}
await sql.end();
