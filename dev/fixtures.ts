// deterministic timeline fixtures: assets spread over years with exif rows,
// thumbnails on disk, stacks, live photos, albums, tags, faces and partners.
// used by `bun dev/seed.ts` locally and by the parity flows on the container.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { deflateSync } from "node:zlib";
import type { SQL } from "bun";
import { rgbaToThumbHash } from "thumbhash";

import { photoEmbedding } from "./clip";

// mulberry32, so every run produces the same library.
function random(seed: number) {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function uuid(next: () => number) {
  const hex = Array.from({ length: 32 }, () => Math.floor(next() * 16).toString(16));
  hex[12] = "4";
  hex[16] = "89ab"[Math.floor(next() * 4)];
  const s = hex.join("");
  return `${s.slice(0, 8)}-${s.slice(8, 12)}-${s.slice(12, 16)}-${s.slice(16, 20)}-${s.slice(20)}`;
}

const crcTable = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function crc32(bytes: Uint8Array) {
  let c = 0xffffffff;
  for (const byte of bytes) c = crcTable[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

// a png with a diagonal gradient between two colors.
function png(width: number, height: number, from: number[], to: number[]) {
  const raw = new Uint8Array((width * 3 + 1) * height);
  for (let y = 0; y < height; y++) {
    raw[y * (width * 3 + 1)] = 0;
    for (let x = 0; x < width; x++) {
      const t = (x / width + y / height) / 2;
      for (let c = 0; c < 3; c++) raw[y * (width * 3 + 1) + 1 + x * 3 + c] = Math.round(from[c] + (to[c] - from[c]) * t);
    }
  }
  const chunk = (type: string, data: Uint8Array) => {
    const body = new Uint8Array(4 + data.length);
    body.set(new TextEncoder().encode(type));
    body.set(data, 4);
    const out = new Uint8Array(12 + data.length);
    const view = new DataView(out.buffer);
    view.setUint32(0, data.length);
    out.set(body, 4);
    view.setUint32(8 + data.length, crc32(body));
    return out;
  };
  const header = new Uint8Array(13);
  const view = new DataView(header.buffer);
  view.setUint32(0, width);
  view.setUint32(4, height);
  header.set([8, 2, 0, 0, 0], 8);
  const parts = [
    new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(raw)),
    chunk("IEND", new Uint8Array()),
  ];
  return Buffer.concat(parts);
}

function thumbhash(from: number[], to: number[], ratio: number) {
  const width = ratio >= 1 ? 32 : Math.max(1, Math.round(32 * ratio));
  const height = ratio >= 1 ? Math.max(1, Math.round(32 / ratio)) : 32;
  const rgba = new Uint8Array(width * height * 4);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const t = (x / width + y / height) / 2;
      for (let c = 0; c < 3; c++) rgba[(y * width + x) * 4 + c] = Math.round(from[c] + (to[c] - from[c]) * t);
      rgba[(y * width + x) * 4 + 3] = 255;
    }
  }
  return Buffer.from(rgbaToThumbHash(width, height, rgba));
}

const cities = [
  ["Limoges", "Nouvelle-Aquitaine", "France", 45.83, 1.26],
  ["Paris", "Île-de-France", "France", 48.85, 2.35],
  ["Kyoto", "Kyoto", "Japan", 35.01, 135.77],
  ["Reykjavík", "Capital Region", "Iceland", 64.14, -21.94],
  [null, null, null, null, null],
] as const;
const cameras = [
  ["Apple", "iPhone 16 Pro", "iPhone 16 Pro back triple camera 6.765mm f/1.78"],
  ["FUJIFILM", "X-T5", "XF18-55mmF2.8-4 R LM OIS"],
  [null, null, null],
] as const;
const ratios = [
  [4, 3],
  [3, 4],
  [16, 9],
  [9, 16],
  [1, 1],
  [3, 2],
  [0, 0],
];

export type SeedOptions = {
  owners: string[];
  mediaDir: string;
  count: number;
  seed?: number;
};

export type Seeded = { assetIds: string[]; albumId: string; tagIds: string[]; personIds: string[] };

export async function seedAssets(sql: SQL, { owners, mediaDir, count, seed = 42 }: SeedOptions): Promise<Seeded> {
  const next = random(seed);
  const pick = <T>(items: readonly T[]) => items[Math.floor(next() * items.length)];
  const [owner] = owners;
  mkdirSync(mediaDir, { recursive: true, mode: 0o755 });

  const assets: Record<string, unknown>[] = [];
  const exif: Record<string, unknown>[] = [];
  const files: Record<string, unknown>[] = [];

  // dates cluster on some days, skip whole months and cross a leap day and new year.
  const anchors = [
    "2019-07-14T18:30:00Z", "2020-02-29T09:00:00Z", "2020-12-31T23:30:00Z", "2021-01-01T00:15:00Z",
    "2022-08-03T12:00:00Z", "2023-03-15T08:45:00Z", "2024-06-21T20:00:00Z", "2025-10-05T14:10:00Z",
    "2026-09-20T10:00:00Z",
  ].map((d) => Date.parse(d));

  for (let i = 0; i < count; i++) {
    const id = uuid(next);
    const ownerId = i % 7 === 6 && owners[1] ? owners[1] : owner;
    const anchor = anchors[i % anchors.length];
    const taken = new Date(anchor + Math.floor(next() * 3) * 86_400_000 * (next() < 0.5 ? 1 : 12) + Math.floor(next() * 36_000_000));
    // the camera clock is in the photographer's zone, between utc-8 and utc+9.
    const offsetHours = Math.floor(next() * 18) - 8;
    const local = new Date(taken.getTime() + offsetHours * 3_600_000);
    const [rw, rh] = pick(ratios);
    const isVideo = next() < 0.12;
    const from = [Math.floor(next() * 255), Math.floor(next() * 255), Math.floor(next() * 255)];
    const to = [Math.floor(next() * 255), Math.floor(next() * 255), Math.floor(next() * 255)];
    const width = rw ? rw * 480 : 0;
    const height = rh ? rh * 480 : 0;
    const roll = next();
    const visibility = roll < 0.06 ? "archive" : roll < 0.09 ? "hidden" : roll < 0.1 ? "locked" : "timeline";
    const trashed = next() < 0.05;
    const name = `${isVideo ? "VID" : "IMG"}_${String(1000 + i)}.${isVideo ? "MOV" : pick(["HEIC", "JPG", "jpeg", "PNG"])}`;

    const thumbPath = join(mediaDir, `${id}-thumbnail.png`);
    const previewPath = join(mediaDir, `${id}-preview.png`);
    const ratio = rw && rh ? rw / rh : 1;
    const thumbWidth = ratio >= 1 ? Math.round(250 * ratio) : 250;
    const thumbHeight = ratio >= 1 ? 250 : Math.round(250 / ratio);
    writeFileSync(thumbPath, png(thumbWidth, thumbHeight, from, to), { mode: 0o644 });
    writeFileSync(previewPath, png(thumbWidth * 2, thumbHeight * 2, from, to), { mode: 0o644 });
    // originals are small but distinct, some share a file name to exercise archive renaming.
    const fileName = i % 13 === 5 ? `IMG_SAME.${name.split(".")[1]}` : name;
    const originalPath = join(mediaDir, `${id}-original.${name.split(".")[1]}`);
    const original = png(thumbWidth, thumbHeight, to, from);
    writeFileSync(originalPath, original, { mode: 0o644 });

    assets.push({
      id,
      ownerId,
      type: isVideo ? "VIDEO" : "IMAGE",
      originalPath,
      fileCreatedAt: taken,
      fileModifiedAt: taken,
      localDateTime: local,
      isFavorite: next() < 0.15,
      duration: isVideo ? 1000 + Math.floor(next() * 59_000) : null,
      checksum: Buffer.from(id.replaceAll("-", ""), "hex"),
      checksumAlgorithm: "sha1",
      originalFileName: fileName,
      thumbhash: next() < 0.9 ? thumbhash(from, to, ratio) : null,
      deletedAt: trashed ? new Date(taken.getTime() + 86_400_000) : null,
      status: trashed ? "trashed" : "active",
      visibility,
      width: rw ? width : null,
      height: rh ? height : null,
      createdAt: new Date(Date.parse("2026-01-01T00:00:00Z") + i * 3_600_000),
    });
    const [city, state, country, latitude, longitude] = pick(cities);
    const [make, model, lensModel] = pick(cameras);
    exif.push({
      assetId: id,
      city,
      state,
      country,
      latitude,
      longitude,
      make,
      model,
      lensModel,
      exifImageWidth: width || null,
      exifImageHeight: height || null,
      rating: next() < 0.3 ? 1 + Math.floor(next() * 5) : null,
      description: next() < 0.1 ? pick(["Café au lait", "Sunset over the bay", "100% fun_times"]) : "",
      projectionType: next() < 0.03 ? "EQUIRECTANGULAR" : null,
      fileSizeInByte: i % 11 === 3 ? null : original.length,
    });
    files.push({ assetId: id, type: "thumbnail", path: thumbPath }, { assetId: id, type: "preview", path: previewPath });
  }

  await sql`insert into asset ${sql(assets)}`;
  await sql`insert into asset_exif ${sql(exif)}`;
  await sql`insert into asset_file ${sql(files)}`;

  const ids = assets.map((a) => a.id as string);
  const mine = assets.filter((a) => a.ownerId === owner && a.visibility === "timeline" && !a.deletedAt);

  // stacks of three with the middle asset as primary.
  for (let i = 0; i + 3 <= Math.min(mine.length, 30); i += 6) {
    const members = mine.slice(i, i + 3).map((a) => a.id as string);
    const stackId = uuid(next);
    await sql`insert into stack (id, "primaryAssetId", "ownerId") values (${stackId}, ${members[1]}, ${owner})`;
    await sql`update asset set "stackId" = ${stackId} where id in ${sql(members)}`;
  }

  // a live photo, its video half is hidden.
  if (mine.length > 40) {
    await sql`update asset set visibility = 'hidden', type = 'VIDEO' where id = ${mine[40].id}`;
    await sql`update asset set "livePhotoVideoId" = ${mine[40].id} where id = ${mine[41].id}`;
  }

  const albumId = uuid(next);
  await sql`insert into album (id, "albumName") values (${albumId}, 'Fixture album')`;
  await sql`insert into album_user ("albumId", "userId", role) values (${albumId}, ${owner}, 'owner')`;
  const albumAssets = ids.filter((_, i) => i % 5 === 0).map((assetId) => ({ albumId, assetId }));
  if (albumAssets.length) await sql`insert into album_asset ${sql(albumAssets)}`;
  if (owners[1]) await sql`insert into album_user ("albumId", "userId", role) values (${albumId}, ${owners[1]}, 'viewer')`;

  const parentTag = uuid(next);
  const childTag = uuid(next);
  await sql`insert into tag (id, "userId", value) values (${parentTag}, ${owner}, 'Travel'), (${childTag}, ${owner}, 'Travel/Japan')`;
  await sql`update tag set "parentId" = ${parentTag} where id = ${childTag}`;
  await sql`insert into tag_closure (id_ancestor, id_descendant) values (${parentTag}, ${parentTag}), (${childTag}, ${childTag}), (${parentTag}, ${childTag})`;
  const tagged = ids.filter((_, i) => i % 9 === 1).map((assetId, i) => ({ assetId, tagId: i % 2 ? childTag : parentTag }));
  if (tagged.length) await sql`insert into tag_asset ${sql(tagged)}`;

  const personIds = [uuid(next), uuid(next)];
  // faces point at person groups in gallery's schema, the local subset has no such table.
  const [{ groups }] = await sql`select to_regclass('public.person_group') is not null as groups`;
  if (groups) {
    const [{ clusterGroupId }] = await sql`select "clusterGroupId" from "user" where id = ${owner}`;
    await sql`insert into person_group ${sql(personIds.map((id) => ({ id, clusterGroupId })))}`;
  }
  // faces of one photo sit apart, gallery breaks ties in their order differently from one query plan to the next.
  const faces = ids
    .filter((_, i) => i % 4 === 2)
    .flatMap((assetId, i) =>
      (i % 3 === 0 ? personIds : [personIds[i % 2]]).map((personGroupId, j) => ({ assetId, personGroupId, boundingBoxX1: 10 + j * 100 })),
    );
  if (faces.length) await sql`insert into asset_face ${sql(faces)}`;

  if (owners[1]) {
    await sql`insert into partner ("sharedById", "sharedWithId", "inTimeline") values (${owners[1]}, ${owner}, true), (${owner}, ${owners[1]}, false)`;
  }

  // people for the asset viewer, from their own random stream so the ids above stay put: a named person
  // with a birthday, an unnamed one whose face identity the other user named "Bob", and a hidden one.
  if (groups) {
    const more = random(seed + 1);
    const [{ clusterGroupId }] = await sql`select "clusterGroupId" from "user" where id = ${owner}`;
    const [bobGroup, hiddenGroup, identityA, identityB] = [uuid(more), uuid(more), uuid(more), uuid(more)];
    await sql`insert into person_group ${sql([bobGroup, hiddenGroup].map((id) => ({ id, clusterGroupId })))}`;
    await sql`insert into face_identity ${sql([{ id: identityA }, { id: identityB }])}`;

    const hiddenFaces = albumAssets.slice(0, 12).map(({ assetId }) => ({ assetId, personGroupId: hiddenGroup }));
    await sql`insert into asset_face ${sql(hiddenFaces)}`;
    const faceRows = await sql`select id, "personGroupId" from asset_face order by "assetId", "personGroupId"`;
    const firstFace = (group: string) => faceRows.find((face: { personGroupId: string }) => face.personGroupId === group)?.id ?? null;

    const thumbnail = (group: string, color: number[]) => {
      const path = join(mediaDir, `${group}-person.png`);
      writeFileSync(path, png(96, 96, color, [255 - color[0], 255 - color[1], 255 - color[2]]), { mode: 0o644 });
      return path;
    };
    const person = (fields: Record<string, unknown>) => ({
      ownerId: owner, name: "", birthDate: null, identityId: null, faceAssetId: null, thumbnailPath: "", isHidden: false, ...fields,
    });
    await sql`insert into person ${sql([
      person({ personGroupId: personIds[0], name: "Alice", birthDate: "1990-05-17", identityId: identityA, faceAssetId: firstFace(personIds[0]), thumbnailPath: thumbnail(personIds[0], [220, 120, 90]) }),
      person({ personGroupId: personIds[1], identityId: identityB, faceAssetId: firstFace(personIds[1]), thumbnailPath: thumbnail(personIds[1], [90, 140, 220]) }),
      person({ personGroupId: bobGroup, ownerId: owners[1] ?? owner, name: "Bob", birthDate: "1985-01-02", identityId: identityB }),
      person({ personGroupId: hiddenGroup, name: "Hidden", isHidden: true, faceAssetId: firstFace(hiddenGroup), thumbnailPath: thumbnail(hiddenGroup, [120, 200, 120]) }),
    ])}`;
    const links = faceRows
      .filter((face: { personGroupId: string }) => face.personGroupId === personIds[0] || face.personGroupId === personIds[1])
      .map((face: { id: string; personGroupId: string }) => ({
        assetFaceId: face.id,
        identityId: face.personGroupId === personIds[0] ? identityA : identityB,
      }));
    if (links.length) await sql`insert into face_identity_face ${sql(links)}`;

    // recognised text on a few photos.
    const ocr = ids.slice(0, 8).flatMap((assetId, i) =>
      [0, 1].map((line) => ({
        assetId,
        x1: 0.1, y1: 0.1 + line * 0.2, x2: 0.6, y2: 0.1 + line * 0.2, x3: 0.6, y3: 0.25 + line * 0.2, x4: 0.1, y4: 0.25 + line * 0.2,
        boxScore: 0.93, textScore: 0.87 + i / 100, text: line ? `Line ${i}` : "Café Imora",
        isVisible: !(i === 3 && line === 1),
      })),
    );
    await sql`insert into asset_ocr ${sql(ocr)}`;

    await seedPeople(sql, { owner, ids, clusterGroupId, next: random(seed + 2), thumbnail });
  }

  await seedSearch(sql, { ids, next: random(seed + 3) });
  await seedMemories(sql, { owners, ids, next: random(seed + 4) });

  return { assetIds: ids, albumId, tagIds: [parentTag, childTag], personIds };
}

/** clip embeddings for most photos, clustered by concept, and the text the ocr rows index. */
async function seedSearch(sql: SQL, { ids, next }: { ids: string[]; next: () => number }) {
  const embeddings = ids
    .filter((_, i) => i % 10 !== 7)
    .map((assetId, i) => ({ assetId, embedding: photoEmbedding(i % 4, next) }));
  for (let i = 0; i < embeddings.length; i += 200) {
    const chunk = embeddings.slice(i, i + 200);
    await sql`insert into smart_search ${sql(chunk)}`;
  }
  const ocr = ids.slice(0, 8).map((assetId, i) => ({ assetId, text: `Café Imora Line ${i}` }));
  await sql`insert into ocr_search ${sql(ocr)}`;
}

/**
 * people for the people pages: named, favourite, coloured, unnamed above and below the face threshold,
 * a pet, one without an identity and a hidden one, plus unassigned faces, embeddings for every face
 * and suggestion verdicts. drawn from their own random stream so every id above stays put.
 */
async function seedPeople(
  sql: SQL,
  input: {
    owner: string;
    ids: string[];
    clusterGroupId: string;
    next: () => number;
    thumbnail: (group: string, color: number[]) => string;
  },
) {
  const { owner, ids, clusterGroupId, next, thumbnail } = input;
  const pick = (offset: number, count: number, step = 11) =>
    Array.from({ length: count }, (_, i) => ids[(offset + i * step) % ids.length]);
  const people = [
    { name: "Carol", assets: pick(3, 6), isFavorite: true, color: "#ff00aa", identity: true },
    { name: "Caroline", assets: pick(5, 3), identity: true },
    { name: "", assets: pick(7, 5), identity: true },
    { name: "", assets: pick(9, 2), identity: true },
    { name: "Rex", assets: pick(13, 2), identity: true, type: "pet", species: "dog" },
    { name: "Dana", assets: pick(15, 4), identity: false },
    { name: "Eve", assets: pick(17, 4), identity: true, isHidden: true, birthDate: "2001-02-03" },
  ].map((person) => ({ ...person, group: uuid(next), identityId: person.identity ? uuid(next) : null }));

  await sql`insert into person_group ${sql(people.map(({ group: id }) => ({ id, clusterGroupId })))}`;
  const identities = people.filter((p) => p.identityId).map((p) => ({ id: p.identityId, type: p.type ?? "person" }));
  await sql`insert into face_identity ${sql(identities)}`;

  const faceIds: Record<string, string[]> = {};
  for (const person of people) {
    const rows = person.assets.map((assetId, i) => ({
      assetId,
      personGroupId: person.group,
      imageWidth: 1440,
      imageHeight: 1920,
      boundingBoxX1: 200 + i * 10,
      boundingBoxY1: 300,
      boundingBoxX2: 520 + i * 10,
      boundingBoxY2: 700,
    }));
    const inserted = await sql`insert into asset_face ${sql(rows)} returning id`;
    faceIds[person.group] = inserted.map((row: { id: string }) => row.id);
  }

  const personRow = (person: (typeof people)[number], i: number) => ({
    ownerId: owner,
    personGroupId: person.group,
    name: person.name,
    birthDate: person.birthDate ?? null,
    identityId: person.identityId,
    faceAssetId: faceIds[person.group][0],
    thumbnailPath: thumbnail(person.group, [40 + i * 30, 180 - i * 20, 90 + i * 15]),
    isHidden: person.isHidden ?? false,
    isFavorite: person.isFavorite ?? false,
    color: person.color ?? null,
    type: person.type ?? "person",
    species: person.species ?? null,
  });
  await sql`insert into person ${sql(people.map(personRow))}`;
  const links = people
    .filter((p) => p.identityId)
    .flatMap((p) => faceIds[p.group].map((assetFaceId) => ({ assetFaceId, identityId: p.identityId })));
  await sql`insert into face_identity_face ${sql(links)}`;

  // faces nobody named yet, for the face editor and suggestions.
  const unassigned = await sql`insert into asset_face ${sql(
    pick(21, 6, 13).map((assetId, i) => ({
      assetId, imageWidth: 1440, imageHeight: 1920, boundingBoxX1: 600 + i, boundingBoxY1: 200, boundingBoxX2: 900, boundingBoxY2: 600,
    })),
  )} returning id`;

  // an embedding per face, clustered around one centre per person.
  const vector = (centre: number[] | null) =>
    Array.from({ length: 512 }, (_, i) => (centre ? centre[i] : 0) + (next() - 0.5) * (centre ? 0.3 : 2));
  const format = (values: number[]) => `[${values.map((v) => v.toFixed(5)).join(",")}]`;
  const allFaces = await sql`select id, "personGroupId" from asset_face order by id`;
  const centres = new Map<string, number[]>();
  for (const face of allFaces as { id: string; personGroupId: string | null }[]) {
    const key = face.personGroupId ?? `face:${face.id}`;
    if (!centres.has(key)) centres.set(key, vector(null));
    await sql`insert into face_search ("faceId", embedding) values (${face.id}, ${format(vector(centres.get(key)!))}::vector)`;
  }
  const rex = people.find((p) => p.name === "Rex")!;
  for (const faceId of faceIds[rex.group]) {
    await sql`insert into pet_search ("faceId", embedding, species) select "faceId", embedding, 'dog' from face_search where "faceId" = ${faceId}`;
  }

  // suggestions for Carol: three in the band, one too close to count, one already rejected.
  const carol = people.find((p) => p.name === "Carol")!;
  const verdict = (assetFaceId: string, distance: number | null, status = "pending") => ({
    personGroupId: carol.group, identityId: carol.identityId, assetFaceId, distance, status, source: "suggestion",
  });
  const faces = unassigned.map((row: { id: string }) => row.id);
  await sql`insert into face_person_verdict ${sql([
    verdict(faces[0], 0.55),
    verdict(faces[1], 0.62),
    verdict(faces[2], 0.68),
    verdict(faces[3], 0.4),
    verdict(faces[4], null, "rejected"),
  ])}`;
}

/**
 * memories like gallery's nightly job writes them: on this day and rule memories around today, saved,
 * upcoming, trashed and expired ones, a partner's, and memories holding archived, locked or hidden
 * person photos that the reads leave out. drawn from their own random stream so every id above stays put.
 */
async function seedMemories(sql: SQL, { owners, ids, next }: { owners: string[]; ids: string[]; next: () => number }) {
  const [owner, other = owners[0]] = owners;
  const seeded = new Set(ids);
  const all: { id: string; ownerId: string; visibility: string; localDateTime: Date; hiddenFace: boolean }[] = await sql`
    select a.id, a."ownerId", a.visibility, a."localDateTime",
      exists (select 1 from asset_face f join person p on p."personGroupId" = f."personGroupId"
        where f."assetId" = a.id and p."isHidden") as "hiddenFace"
    from asset a where a."deletedAt" is null and a."livePhotoVideoId" is null
    order by a."localDateTime", a.id`;
  const rows = all.filter((row) => seeded.has(row.id));
  // photos of one memory never share a local time, gallery orders them by it alone.
  const seen = new Set<number>();
  const unique = rows.filter((row) => {
    const time = new Date(row.localDateTime).getTime();
    if (seen.has(time)) return false;
    seen.add(time);
    return true;
  });
  const pool = (filter: (row: (typeof rows)[number]) => boolean) => unique.filter(filter).map((row) => row.id);
  const mine = pool((row) => row.ownerId === owner && row.visibility === "timeline" && !row.hiddenFace);
  const theirs = pool((row) => row.ownerId === other && row.visibility === "timeline" && !row.hiddenFace);
  const archived = pool((row) => row.ownerId === owner && row.visibility === "archive");
  const locked = pool((row) => row.ownerId === owner && row.visibility === "locked");
  const hidden = pool((row) => row.ownerId === owner && row.visibility === "timeline" && row.hiddenFace);
  let cursor = Math.floor(next() * 20);
  const take = (count: number) => {
    const picked = mine.slice(cursor, cursor + count);
    cursor += count + 3;
    return picked;
  };

  const day = 86_400_000;
  const midnight = new Date(new Date().toISOString().slice(0, 10) + "T00:00:00Z").getTime();
  const at = (days: number, hours = 0) => new Date(midnight + days * day + hours * 3_600_000);
  const memories: { memory: Record<string, unknown>; assets: string[] }[] = [];
  const add = (memory: Record<string, unknown>, assets: string[]) =>
    memories.push({ memory: { id: uuid(next), ownerId: owner, isSaved: false, ...memory }, assets });

  add({ type: "on_this_day", data: { year: 2024 }, memoryAt: at(-730), showAt: at(-1), hideAt: at(2, 23) }, [
    ...take(4),
    ...archived.slice(0, 1),
    ...hidden.slice(0, 1),
    ...locked.slice(0, 1),
  ]);
  add({ type: "on_this_day", data: { year: 2021 }, memoryAt: at(-1826), showAt: at(-2), hideAt: at(1, 23), isSaved: true, seenAt: at(-1, 9) }, take(3));
  add(
    {
      type: "rule",
      data: {
        score: 85,
        ruleId: "recent_trip",
        context: { city: "Kyoto", country: "Japan", dayCount: 3, placeKey: "japan:kyoto", assetCount: 5, placeLabel: "Kyoto, Japan" },
        dedupeKey: "recent_trip:japan:kyoto",
      },
      memoryAt: at(-3),
      showAt: at(-3),
      hideAt: at(3, 23),
    },
    take(5),
  );
  add(
    {
      type: "rule",
      data: { score: 40, ruleId: "month_recap", title: "Summer days", subtitle: "A look back", context: { year: 2023, month: 7, count: 8 }, dedupeKey: "month_recap:2023-07" },
      memoryAt: at(-400),
      showAt: at(-4),
      hideAt: at(4, 23),
    },
    take(3),
  );
  add(
    { type: "rule", data: { score: 12, ruleId: "themed", context: { theme: "sunset", year: 2022, count: 5 }, dedupeKey: "themed:sunset:2022" }, memoryAt: at(-800), showAt: at(-5), hideAt: at(2, 23) },
    take(3),
  );
  add(
    { type: "rule", data: { ruleId: "made_up", context: {} }, memoryAt: at(-900), showAt: at(-6), hideAt: at(2, 23) },
    take(2),
  );
  // not shown yet, only a request for upcoming memories returns it.
  add({ type: "on_this_day", data: { year: 2022 }, memoryAt: at(-1093), showAt: at(2), hideAt: at(4, 23) }, take(3));
  // gone from view, a date inside its window still finds it.
  add({ type: "on_this_day", data: { year: 2020 }, memoryAt: at(-2200), showAt: at(-10), hideAt: at(-8, 23) }, take(2));
  add({ type: "on_this_day", data: { year: 2019 }, memoryAt: at(-2600), showAt: at(-7), hideAt: at(2, 23), deletedAt: at(-1) }, take(2));
  // every photo left the timeline, so the list drops it.
  add({ type: "on_this_day", data: { year: 2023 }, memoryAt: at(-365), showAt: at(-8), hideAt: at(2, 23) }, archived.slice(1, 3));
  // a manual memory without a window.
  add({ type: "on_this_day", data: { year: 2018 }, memoryAt: at(-3000) }, take(2));
  // the other user's memories: one holds a photo of mine, which makes it mine to read too.
  add({ ownerId: other, type: "on_this_day", data: { year: 2024 }, memoryAt: at(-731), showAt: at(-9), hideAt: at(2, 23) }, [...theirs.slice(0, 2), ...take(1)]);
  add({ ownerId: other, type: "on_this_day", data: { year: 2022 }, memoryAt: at(-1094), showAt: at(-11), hideAt: at(2, 23) }, theirs.slice(2, 5));

  for (const { memory, assets } of memories) {
    await sql`insert into memory ${sql(memory)}`;
    if (assets.length) {
      await sql`insert into memory_asset ${sql(assets.map((assetId) => ({ memoriesId: memory.id, assetId })))}`;
    }
  }
}
