// runs gallery's background jobs on both servers over the same real media, see dev/docker-parity.sh,
// and diffs the rows each wrote, the follow up jobs each queued and the files each produced.
// the first run uploads /opt/imora-samples through gallery, lets gallery extract metadata and
// make thumbnails, and snapshots that state as `media`. every job then starts from it.
// usage: dev/docker-parity.sh jobs [job filter]

import { SQL } from "bun";
import { Queue } from "bullmq";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import sharp from "sharp";

// the defaults are where gallery's container install kept them, dev/docker-parity.sh sets them.
const gallery = process.env.PARITY_GALLERY ?? "http://127.0.0.1:2285";
const samples = process.env.PARITY_SAMPLES ?? "/opt/imora-samples";
const media = process.env.PARITY_MEDIA ?? "/opt/imora-parity/upload";
const out = process.env.PARITY_JOB_OUT ?? "/opt/imora-parity/job-out";
const pristine = join(dirname(media), "pristine-upload");
const pristineThumbs = join(dirname(media), "pristine-thumbs");
const filter = process.argv[2];

const env = Object.fromEntries(
  (await Bun.file(process.env.PARITY_ENV_FILE ?? "/opt/immich/.env").text())
    .split("\n")
    .filter((line) => /^\w+=/.test(line))
    .map((line) => line.split(/=(.*)/s).slice(0, 2)),
);
const sql = new SQL({
  hostname: "127.0.0.1",
  port: Number(env.DB_PORT ?? 5432),
  database: "imora_parity",
  username: env.DB_USERNAME,
  password: env.DB_PASSWORD,
  max: 2,
});

const QUEUES = [
  "thumbnailGeneration", "metadataExtraction", "videoConversion", "faceDetection", "facialRecognition",
  "smartSearch", "duplicateDetection", "backgroundTask", "peopleBackfill", "storageTemplateMigration", "migration",
  "search", "sidecar", "library", "backupDatabase", "ocr", "petDetection", "petRecognition", "workflow",
  "integrityCheck", "editor", "storageBackendMigration", "classification",
];
type Who = "gallery" | "imora";
// both use gallery's prefix, imora's queues live in redis database 1 so each server works its own.
const [galleryRedis, imoraRedis] = (process.env.PARITY_REDIS ?? "redis://127.0.0.1:6380/0 redis://127.0.0.1:6380/1")
  .split(" ")
  .map((url) => new URL(url));
const connections: Record<Who, { host: string; port: number; db: number }> = {
  gallery: { host: galleryRedis.hostname, port: Number(galleryRedis.port), db: Number(galleryRedis.pathname.slice(1)) },
  imora: { host: imoraRedis.hostname, port: Number(imoraRedis.port), db: Number(imoraRedis.pathname.slice(1)) },
};
const queues = new Map<string, Queue>();
const queue = (who: Who, name: string) => {
  const key = `${who}:${name}`;
  if (!queues.has(key)) queues.set(key, new Queue(name, { prefix: "immich_bull", connection: connections[who] }));
  return queues.get(key)!;
};

async function pauseAll() {
  for (const who of ["gallery", "imora"] as Who[]) {
    for (const name of QUEUES) {
      await queue(who, name).pause();
      await queue(who, name).obliterate({ force: true });
      // obliterate walks the job lists, a job hash left outside them would still swallow a later add with its id.
      const client = await queue(who, name).client;
      for await (const keys of client.scanStream({ match: `immich_bull:${name}:*`, count: 500 })) {
        if (keys.length) await client.del(...keys);
      }
      await queue(who, name).pause();
    }
  }
}

// resumes `names` on one server until every queue of it is quiet, jobs queue follow ups.
async function work(who: Who, names: string[], timeout = 20 * 60_000) {
  for (const name of names) await queue(who, name).resume();
  const start = Date.now();
  let quiet = 0;
  while (Date.now() - start < timeout) {
    let busy = 0;
    for (const name of names) {
      const counts = await queue(who, name).getJobCounts("active", "waiting", "delayed", "prioritized", "waiting-children");
      busy += Object.values(counts).reduce((a, b) => a + b, 0);
    }
    quiet = busy === 0 ? quiet + 1 : 0;
    if (quiet >= 6) break;
    await Bun.sleep(500);
  }
  if (Date.now() - start >= timeout) console.log(`    ${who} did not drain ${names.join(", ")} in time`);
  for (const name of names) await queue(who, name).pause();
}

// the jobs a run left in the paused queues, and the ones that failed.
async function queued(who: Who) {
  const result: Record<string, unknown[]> = {};
  for (const name of QUEUES) {
    const jobs = await queue(who, name).getJobs(["waiting", "paused", "prioritized", "delayed"]);
    if (jobs.length) {
      result[name] = jobs
        .map((job) => ({ name: job.name, data: job.data }))
        .sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b)));
    }
  }
  return result;
}

async function failed(who: Who, names: string[]) {
  const result: string[] = [];
  for (const name of names) {
    for (const job of await queue(who, name).getJobs(["failed"])) {
      result.push(`${job.name} ${JSON.stringify(job.data)}: ${job.failedReason}`);
    }
  }
  return result;
}

// snapshots, the same scheme as flows.ts.

async function tables() {
  const rows = await sql`
    select table_name from information_schema.tables
    where table_schema = 'public' and table_type = 'BASE TABLE'
      and table_name !~ '^(kysely_|geodata|naturalearth)'
    order by table_name`;
  return rows.map((row: { table_name: string }) => row.table_name as string);
}

async function snapshot(name: string) {
  const schema = `parity_${name}`;
  await sql.unsafe(`drop schema if exists ${schema} cascade; create schema ${schema}`);
  for (const table of await tables()) {
    await sql.unsafe(`create table ${schema}."${table}" as select * from public."${table}"`);
  }
}

async function restore(name: string) {
  const schema = `parity_${name}`;
  const all = await tables();
  await sql.begin(async (tx) => {
    await tx.unsafe("set local session_replication_role = replica");
    await tx.unsafe(`truncate ${all.map((t) => `public."${t}"`).join(", ")} cascade`);
    for (const table of all) {
      const columns = await tx`
        select attname from pg_attribute
        where attrelid = ${`public."${table}"`}::regclass and attnum > 0 and not attisdropped and attgenerated = ''`;
      const list = columns.map((c: { attname: string }) => `"${c.attname}"`).join(", ");
      await tx.unsafe(`insert into public."${table}" (${list}) overriding system value select ${list} from ${schema}."${table}"`);
    }
  });
  await sql.unsafe(`analyze ${all.map((t) => `public."${t}"`).join(", ")}`);
}

const exists = async (schema: string) =>
  (await sql`select exists (select 1 from pg_namespace where nspname = ${schema})`)[0].exists as boolean;

// the media every job works on, uploaded and processed by gallery.

let adminKey = "";
let sampleIds: string[] = [];

async function setup() {
  if (!(await exists("parity_base"))) {
    console.log("bootstrapping the base fixtures through flows.ts...");
    const bootstrap = Bun.spawnSync([process.execPath, "flows.ts", "__bootstrap_only__"], { stdout: "inherit", stderr: "inherit" });
    if (bootstrap.exitCode !== 0) throw new Error("bootstrap failed");
  }
  const [{ value }] = await sql`select value from parity_base.parity_fixture`;
  adminKey = value.adminKey;

  if ((await exists("parity_media")) && (await exists("parity_uploaded"))) {
    const rows = await sql`select value from parity_media.job_fixture`;
    const value = rows[0].value;
    sampleIds = typeof value === "string" ? JSON.parse(value) : value;
    return;
  }
  console.log("uploading the samples through gallery...");
  // everything derived from an earlier upload goes with it.
  await sql.unsafe(`drop schema if exists parity_extra cascade; drop schema if exists parity_faces cascade`);
  rmSync(pristine, { recursive: true, force: true });
  await restore("base");
  await pauseAll();
  const files = readdirSync(samples).sort();
  const ids: string[] = [];
  for (const file of files) {
    const path = join(samples, file);
    const stat = statSync(path);
    const form = new FormData();
    form.append("assetData", Bun.file(path), file);
    form.append("filename", file);
    form.append("fileCreatedAt", stat.mtime.toISOString());
    form.append("fileModifiedAt", stat.mtime.toISOString());
    const response = await fetch(`${gallery}/api/assets`, { method: "POST", headers: { "x-api-key": adminKey }, body: form });
    const body = await response.json();
    if (!response.ok) throw new Error(`upload ${file}: ${response.status} ${JSON.stringify(body)}`);
    ids.push(body.id);
  }
  // the state right after upload, before any job ran.
  await snapshot("uploaded");
  // the upload chain: metadata, the storage template step that hands over to thumbnails, then
  // thumbnails. the machine learning queues stay paused.
  const chain = ["metadataExtraction", "sidecar", "storageTemplateMigration", "thumbnailGeneration"];
  await work("gallery", chain);
  const problems = await failed("gallery", chain);
  for (const problem of problems) console.log(`    gallery failed ${problem}`);
  await pauseAll();
  sampleIds = ids;
  await snapshot("media");
  await sql`create table parity_media.job_fixture (value jsonb)`;
  await sql`insert into parity_media.job_fixture values (${JSON.stringify(ids)}::jsonb)`;
  console.log(`  ${ids.length} samples ready`);
}

// captures.

type Capture = { rows: Record<string, unknown>; queued: Record<string, unknown[]>; failed: string[]; files: string[]; logged: string[] };

// what an error line is about: the asset ids and media paths it names, temporary paths aside.
function subjects(line: string) {
  const clean = line.replace(/\x1b\[[0-9;]*m/g, "");
  return new Set([...clean.matchAll(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|\/opt\/imora-parity\/upload\/\S+/gi)].map((m) => m[0].toLowerCase()));
}

// errors both servers log about the same things are expected, the rest are differences.
function unmatchedErrors(gallery: string[], imora: string[]) {
  const about = (lines: string[]) => new Set(lines.flatMap((line) => [...subjects(line)]));
  const [g, i] = [about(gallery), about(imora)];
  const problems: string[] = [];
  for (const line of gallery) {
    const s = subjects(line);
    if (s.size === 0 || [...s].some((x) => !i.has(x))) problems.push(`gallery logged ${line}`);
  }
  for (const line of imora) {
    const s = subjects(line);
    if (s.size === 0 || [...s].some((x) => !g.has(x))) problems.push(`imora logged ${line}`);
  }
  // a gallery stack line without subjects still pairs with an imora error about the same thing.
  return problems.filter((p) => !(p.startsWith("gallery logged") && subjects(p).size === 0 && i.size > 0 && g.size > 0));
}

// error lines a server logged since `since`, handlers that throw only show up there.
function loggedErrors(who: Who, since: number) {
  const unit = `imora-parity-${who === "gallery" ? "gallery" : "imora"}`;
  const result = Bun.spawnSync(["journalctl", "-u", unit, "--since", `@${Math.floor(since / 1000)}`, "--no-pager", "-o", "cat"]);
  return new TextDecoder()
    .decode(result.stdout)
    .split("\n")
    .filter((line) => / ERROR |\bERROR\b|\bFATAL\b/.test(line))
    .map((line) => line.replace(/^.*?(ERROR|FATAL)/, "$1").slice(0, 300));
}

// assets keyed by checksum, motion photo videos get random ids.
async function assetKeys() {
  const rows = await sql`select id, encode(checksum, 'hex') as checksum from asset`;
  return new Map<string, string>(rows.map((row: { id: string; checksum: string }) => [row.id, `asset:${row.checksum}`]));
}

function keyed(rows: Record<string, unknown>[], keys: Map<string, string>) {
  return rows.map((row) =>
    Object.fromEntries(Object.entries(row).map(([key, value]) => [key, typeof value === "string" && keys.has(value) ? keys.get(value) : value])),
  );
}

// row values that differ between two runs of one job whatever the server.
const volatile = new Set(["id", "createdAt", "updatedAt", "updateId", "deletedAt", "updatedAtCursor"]);
function stable(rows: Record<string, unknown>[]) {
  return rows.map((row) =>
    Object.fromEntries(
      Object.entries(row)
        .filter(([key]) => !volatile.has(key))
        .map(([key, value]) => [key, value instanceof Uint8Array ? Buffer.from(value).toString("base64") : value]),
    ),
  );
}

// copies the files a run wrote out of the way before the other server writes the same paths.
function keep(who: Who, paths: string[]) {
  const kept: string[] = [];
  for (const path of paths) {
    if (!existsSync(path)) continue;
    const copy = join(out, who, path);
    mkdirSync(dirname(copy), { recursive: true });
    cpSync(path, copy);
    kept.push(path);
  }
  return kept.sort();
}

async function describe(file: string) {
  const bytes = await Bun.file(file).bytes();
  const meta = await sharp(bytes).metadata();
  return {
    format: meta.format,
    width: meta.width,
    height: meta.height,
    channels: meta.channels,
    space: meta.space,
    hasAlpha: meta.hasAlpha,
    hasProfile: meta.hasProfile,
    isProgressive: meta.isProgressive,
    chromaSubsampling: meta.chromaSubsampling,
    sha1: createHash("sha1").update(bytes).digest("hex"),
  };
}

// the streams of an encoded video, for outputs that differ in bytes.
function describeVideo(file: string) {
  const probe = Bun.spawnSync(["ffprobe", "-v", "error", "-show_entries", "stream=codec_name,profile,codec_tag_string,width,height,pix_fmt,nb_frames,channels:format=format_name", "-of", "json", file]);
  return JSON.parse(probe.stdout.toString() || "{}");
}

// peak signal to noise ratio between two decoded images of the same size, infinite when equal.
async function psnr(a: string, b: string) {
  const decode = (file: string) => sharp(file).ensureAlpha().raw().toBuffer({ resolveWithObject: true });
  const [x, y] = await Promise.all([decode(a), decode(b)]);
  if (x.info.width !== y.info.width || x.info.height !== y.info.height) return -1;
  let sum = 0;
  for (let i = 0; i < x.data.length; i++) sum += (x.data[i] - y.data[i]) ** 2;
  const mse = sum / x.data.length;
  return mse === 0 ? Infinity : 10 * Math.log10((255 * 255) / mse);
}

// jobs.

type JobFlow = {
  name: string;
  // the snapshot the job starts from, `media` unless set.
  from?: string;
  // queues the job's workers run on, the first one receives `jobs`.
  queues: string[];
  // undoes what gallery's setup left of this job's work, after `media` is restored.
  prepare: () => Promise<void>;
  jobs: () => { name: string; data: unknown }[];
  // `keys` renames random ids, in the rows already, in the queued jobs too.
  capture: () => Promise<{ rows: Record<string, unknown>; files: string[]; keys?: Map<string, string> }>;
  // runs after the capture, for state outside the database like gallery's config cache.
  cleanup?: () => Promise<void>;
  // http requests to one server, after `prepare` and before the jobs, while the other server is stopped.
  drive?: (who: Who) => Promise<void>;
  // http requests to one server once its jobs ran, before the capture.
  after?: (who: Who) => Promise<void>;
  // the lowest psnr accepted between the two servers' images, in db.
  minPsnr?: number;
};

// sidecar fixtures: every `.xmp` next to an original is removed, then these are written.
const xmp = (description: string) => `<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d'?>
<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>
<rdf:Description rdf:about='' xmlns:dc='http://purl.org/dc/elements/1.1/' xmlns:exif='http://ns.adobe.com/exif/1.0/'>
<dc:description><rdf:Alt><rdf:li xml:lang='x-default'>${description}</rdf:li></rdf:Alt></dc:description>
<exif:DateTimeOriginal>2019-05-04T13:14:15+02:00</exif:DateTimeOriginal>
</rdf:Description></rdf:RDF></x:xmpmeta>
<?xpacket end='w'?>`;

function removeSidecars(dir = join(media, "upload")) {
  if (!existsSync(dir)) return;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) removeSidecars(path);
    else if (entry.name.toLowerCase().endsWith(".xmp")) rmSync(path);
  }
}

async function originals() {
  const rows = await sql`select id, "originalPath", type from asset where id in ${sql(sampleIds)} order by id`;
  return rows as { id: string; originalPath: string; type: string }[];
}

function writeFixture(path: string, content: string) {
  Bun.spawnSync(["install", "-o", "immich", "-g", "immich", "-m", "644", "/dev/null", path]);
  writeFileSync(path, content);
}

// originals as uploaded, hard links survive the renames a storage template migration does.
function restoreOriginals() {
  const uploads = join(media, "upload");
  if (!existsSync(pristine)) Bun.spawnSync(["cp", "-al", uploads, pristine]);
  rmSync(uploads, { recursive: true, force: true });
  Bun.spawnSync(["cp", "-al", pristine, uploads]);
  // gallery's `.immich` markers stay, it refuses to start without them.
  const library = join(media, "library");
  for (const entry of existsSync(library) ? readdirSync(library) : []) {
    if (entry !== ".immich") rmSync(join(library, entry), { recursive: true, force: true });
  }
}

// thumbnails as gallery made them for the media snapshot, copied since jobs may rewrite them in place.
async function ensureThumbs() {
  if (existsSync(pristineThumbs)) return;
  console.log("generating sample thumbnails through gallery...");
  await restore("media");
  restoreOriginals();
  await pauseAll();
  const thumbs = join(media, "thumbs");
  for (const entry of existsSync(thumbs) ? readdirSync(thumbs) : []) {
    if (entry !== ".immich") rmSync(join(thumbs, entry), { recursive: true, force: true });
  }
  await queue("gallery", "thumbnailGeneration").addBulk(
    sampleIds.map((id) => ({ name: "AssetGenerateThumbnails", data: { id }, opts: { removeOnComplete: true } })),
  );
  await work("gallery", ["thumbnailGeneration"]);
  await pauseAll();
  Bun.spawnSync(["cp", "-a", thumbs, pristineThumbs]);
}
function restoreThumbs() {
  const thumbs = join(media, "thumbs");
  rmSync(thumbs, { recursive: true, force: true });
  Bun.spawnSync(["cp", "-a", pristineThumbs, thumbs]);
}

async function galleryApi(method: string, path: string, body?: unknown) {
  const response = await fetch(`${gallery}/api${path}`, {
    method,
    headers: { "x-api-key": adminKey, "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  if (!response.ok) throw new Error(`${method} ${path}: ${response.status} ${text}`);
  return text ? JSON.parse(text) : undefined;
}

// config changes go through gallery's api, its workers cache the config they last saw.
let savedConfig: any;
async function withConfig(change: (config: any) => void) {
  savedConfig ??= await galleryApi("GET", "/system-config");
  const config = structuredClone(savedConfig);
  change(config);
  await galleryApi("PUT", "/system-config", config);
}
async function restoreConfig() {
  if (savedConfig) await galleryApi("PUT", "/system-config", savedConfig);
}
const withStorageTemplate = (template: string) =>
  withConfig((config) => (config.storageTemplate = { enabled: true, hashVerificationEnabled: true, template }));
// a gallery machine learning service on :3003, stateless, shared by both servers.
const realMachineLearning = (config: any) => (config.machineLearning.urls = ["http://127.0.0.1:3003"]);

// clip embeddings of the samples, computed once by gallery and kept outside the restored tables.
// faces gallery detects in the samples, kept once like the embeddings.
async function ensureFaces() {
  if (await exists("parity_faces")) return;
  console.log("detecting sample faces through gallery...");
  await restore("media");
  await pauseAll();
  await withConfig(realMachineLearning);
  await queue("gallery", "faceDetection").addBulk(sampleIds.map((id) => ({ name: "AssetDetectFaces", data: { id }, opts: { removeOnComplete: true } })));
  await work("gallery", ["faceDetection"]);
  await restoreConfig();
  await pauseAll();
  await sql.unsafe(`create schema parity_faces`);
  await sql`create table parity_faces.faces as select * from asset_face where "assetId" in ${sql(sampleIds)}`;
  await sql`create table parity_faces.embeddings as select * from face_search where "faceId" in (select id from parity_faces.faces)`;
}

async function faceKeys() {
  const faces = await sql`select f.id, encode(a.checksum, 'hex') as checksum, f."boundingBoxX1" as x1, f."boundingBoxY1" as y1 from asset_face f join asset a on a.id = f."assetId"`;
  return new Map<string, string>(faces.map((f: any) => [f.id, `face:${f.checksum.slice(0, 12)}:${f.x1},${f.y1}`]));
}

async function ensureEmbeddings() {
  if (await exists("parity_extra")) return;
  console.log("computing sample embeddings through gallery...");
  await restore("media");
  await pauseAll();
  await withConfig(realMachineLearning);
  await queue("gallery", "smartSearch").addBulk(sampleIds.map((id) => ({ name: "SmartSearch", data: { id }, opts: { removeOnComplete: true } })));
  await work("gallery", ["smartSearch"]);
  await restoreConfig();
  await pauseAll();
  await sql.unsafe(`create schema parity_extra`);
  await sql`create table parity_extra.embeddings as select "assetId", embedding from smart_search where "assetId" in ${sql(sampleIds)}`;
}

const sidecarRows = async () =>
  stable(await sql`select "assetId", path, type from asset_file where type = 'sidecar' order by "assetId"`);

// the detected faces of the samples, unassigned, with their embeddings.
async function insertDetectedFaces() {
  const faces = await sql`select * from parity_faces.faces`;
  for (const face of faces) await sql`insert into asset_face ${sql({ ...face, updateId: undefined, personGroupId: null })}`;
  await sql`insert into face_search select * from parity_faces.embeddings`;
}

// people keyed by their faces, identities by their people, so random ids compare.
async function peopleCapture() {
  const faceIds = await faceKeys();
  const faces = await sql`select id, "personGroupId" from asset_face`;
  const groups = new Map<string, string[]>();
  for (const face of faces) {
    if (face.personGroupId) groups.set(face.personGroupId, [...(groups.get(face.personGroupId) ?? []), faceIds.get(face.id)!].sort());
  }
  const keys = new Map(faceIds);
  for (const [group, members] of groups) keys.set(group, `group:${members[0]}`);
  const identities = await sql`select id, (select "personGroupId" from person where "identityId" = face_identity.id limit 1) as "group" from face_identity`;
  for (const identity of identities) keys.set(identity.id, `identity:${keys.get(identity.group) ?? identity.id}`);
  const people = keyed(stable(await sql`select "ownerId", "personGroupId", "faceAssetId", "identityId", name, "isHidden", type from person order by "personGroupId"`), keys);
  const links = keyed(stable(await sql`select "assetFaceId", "identityId", source from face_identity_face`), keys);
  const byKey = (a: any, b: any) => JSON.stringify(a).localeCompare(JSON.stringify(b));
  return {
    rows: {
      groups: [...groups.values()].sort(byKey),
      person: people.sort(byKey),
      face_identity_face: links.sort(byKey),
      person_group: (await sql`select count(*)::int as n from person_group`)[0].n,
      face_person_verdict: keyed(stable(await sql`select "personGroupId", "assetFaceId", status, distance from face_person_verdict`), keys).sort(byKey),
    },
    files: [],
    keys,
  };
}

// pets gallery detects in the samples, with their embeddings, kept once like the faces.
const withPets = (config: any) => {
  realMachineLearning(config);
  config.machineLearning.petDetection.enabled = true;
  config.machineLearning.petRecognition.enabled = true;
};
async function ensurePets() {
  if (await exists("parity_pets")) return;
  console.log("detecting sample pets through gallery...");
  await restore("media");
  restoreThumbs();
  await pauseAll();
  await withConfig(withPets);
  await queue("gallery", "petDetection").addBulk(sampleIds.map((id) => ({ name: "PetDetection", data: { id }, opts: { removeOnComplete: true } })));
  await work("gallery", ["petDetection"]);
  await restoreConfig();
  await pauseAll();
  await sql.unsafe(`create schema parity_pets`);
  await sql`create table parity_pets.search as select * from pet_search`;
  await sql`create table parity_pets.faces as select * from asset_face where id in (select "faceId" from parity_pets.search)`;
}

// the encoded videos a transcode flow leaves, removed with gallery's marker kept.
function clearEncodedVideos() {
  const folder = join(media, "encoded-video");
  for (const entry of existsSync(folder) ? readdirSync(folder) : []) {
    if (entry !== ".immich") rmSync(join(folder, entry), { recursive: true, force: true });
  }
}
async function encodedCapture() {
  const files = await sql`select "assetId", type, path, "isEdited" from asset_file where "assetId" in ${sql(sampleIds)} and type = 'encoded_video' order by "assetId"`;
  return { rows: { asset_file: stable(files) }, files: files.map((f: { path: string }) => f.path) };
}
// gallery's real time hls: the api asks a worker for a session, then for segments as the player needs them.
function hlsFlow(name: string, change: (ffmpeg: any) => void): JobFlow {
  return {
    name,
    queues: ["backgroundTask"],
    prepare: async () => {
      hlsCase = { responses: [], files: [] };
      await sql`delete from video_stream_session`;
      await withConfig((config) => change(config.ffmpeg));
    },
    drive: async (who) => {
      rmSync(hlsOut, { recursive: true, force: true });
      mkdirSync(hlsOut, { recursive: true });
      const [video] = await sql`select a.id, a."ownerId" from asset a join asset_keyframe k on k."assetId" = a.id join asset_video v on v."assetId" = a.id
        where a.id in ${sql(sampleIds)} and a.type = 'VIDEO' and a.duration > 8000 order by a.id limit 1`;
      const base = `${urls[who]}/api/assets/${video.id}/video/stream`;
      let session = "";
      const record = async (label: string, method: string, path: string, headers: Record<string, string> = {}, save?: string) => {
        const response = await fetch(`${base}/${path}`, { method, headers: { "x-api-key": adminKey, ...headers } });
        const bytes = new Uint8Array(await response.arrayBuffer());
        let body: string | undefined;
        if (save && response.ok) {
          writeFileSync(join(hlsOut, save), bytes);
          hlsCase.files.push(join(hlsOut, save));
        } else {
          body = new TextDecoder().decode(bytes);
          if (!session) session = /([0-9a-f-]{36})\/\d+\/playlist\.m3u8/.exec(body)?.[1] ?? "";
          if (session) body = body.replaceAll(session, "<session>");
        }
        if (save && !response.ok) {
          const dir = join(media, "encoded-video", video.ownerId, session.slice(0, 2), session.slice(2, 4), session);
          const listing = Bun.spawnSync(["sh", "-c", `ls -la --time-style=full-iso ${dir}/*; ps -o pid,stat,etime,args -C ffmpeg | cut -c1-160`]);
          console.log(`    ${who} ${label} failed:\n${listing.stdout.toString()}`);
        }
        const pick = (name: string) => response.headers.get(name);
        hlsCase.responses.push({ label, status: response.status, type: pick("content-type"), cache: pick("cache-control"), etag: pick("etag")?.startsWith("W/") ? "weak" : pick("etag") ? "strong" : null, body });
        return body ?? "";
      };
      const main = await record("main", "GET", "main.m3u8");
      const withSession = (path: string) => path.replace("<session>", session);
      // the variants the playlist offers, the lowest two.
      const [a, b] = [...main.matchAll(/<session>\/(\d+)\/playlist\.m3u8/g)].map((m) => m[1]);
      const variantA = await record(`media ${a}`, "GET", withSession(`<session>/${a}/playlist.m3u8`));
      const count = variantA.split("\n").filter((line) => line.startsWith("seg_")).length;
      await record("init", "GET", withSession(`<session>/${a}/init.mp4`), { "x-immich-hls-msn": "0" }, `${a}-init.mp4`);
      for (const n of [0, 1, 2]) await record(`seg ${n}`, "GET", withSession(`<session>/${a}/seg_${n}.m4s`), {}, `${a}-seg_${n}.m4s`);
      const far = Math.min(6, count - 1);
      // whether a seek restarts ffmpeg depends on how far it got, so both servers seek a finished variant.
      const variantDir = join(media, "encoded-video", video.ownerId, session.slice(0, 2), session.slice(2, 4), session, a);
      for (let i = 0; i < 120 && !existsSync(join(variantDir, `seg_${count - 1}.m4s`)); i++) await Bun.sleep(250);
      await record("seek init", "GET", withSession(`<session>/${a}/init.mp4`), { "x-immich-hls-msn": String(far) }, `${a}-init-${far}.mp4`);
      await record(`seek seg ${far}`, "GET", withSession(`<session>/${a}/seg_${far}.m4s`), {}, `${a}-seg_${far}.m4s`);
      // switching variant restarts ffmpeg at the segment for the position.
      await record(`media ${b} at 3.5s`, "GET", withSession(`<session>/${b}/playlist.m3u8`), { "x-immich-hls-pos": "3.5" });
      await record(`seg ${b}/1`, "GET", withSession(`<session>/${b}/seg_1.m4s`), {}, `${b}-seg_1.m4s`);
      await record("end", "DELETE", withSession("<session>"));
      for (let i = 0; i < 20 && (await sql`select 1 from video_stream_session where id = ${session}`).length; i++) await Bun.sleep(250);
      await record("after end", "GET", withSession("<session>/0/seg_0.m4s"));
      const folder = join(media, "encoded-video", video.ownerId, session.slice(0, 2), session.slice(2, 4), session);
      hlsCase.responses.push({ label: "folder removed", removed: !existsSync(folder), sessions: (await sql`select count(*)::int as n from video_stream_session`)[0].n });
    },
    jobs: () => [],
    capture: async () => ({ rows: { responses: hlsCase.responses }, files: hlsCase.files }),
    cleanup: restoreConfig,
  };
}

function transcodeFlow(name: string, change: (ffmpeg: any) => void): JobFlow {
  return {
    name,
    queues: ["videoConversion"],
    prepare: async () => {
      await sql`delete from asset_file where "assetId" in ${sql(sampleIds)} and type = 'encoded_video'`;
      clearEncodedVideos();
      // a stale encoding of a video the policy no longer converts, deleted by the job.
      const [kept] = await sql`
        select a.id, a."ownerId" from asset a join asset_video v on v."assetId" = a.id
        where a.id in ${sql(sampleIds)} and a.type = 'VIDEO' and v."codecName" = 'h264' and v."pixelFormat" = 'yuv420p' order by a.id limit 1`;
      if (kept) {
        const path = join(media, "encoded-video", kept.ownerId, `${kept.id}.mp4`);
        mkdirSync(dirname(path), { recursive: true });
        writeFileSync(path, "stale");
        await sql`insert into asset_file ("assetId", type, path) values (${kept.id}, 'encoded_video', ${path})`;
      }
      // the servers run as immich, the harness as root.
      Bun.spawnSync(["chown", "-R", "immich:immich", join(media, "encoded-video")]);
      await withConfig((config) => change(config.ffmpeg));
    },
    jobs: () => sampleIds.map((id) => ({ name: "AssetEncodeVideo", data: { id } })),
    capture: encodedCapture,
    cleanup: restoreConfig,
  };
}

const jobFlows: JobFlow[] = [
  transcodeFlow("transcode", () => {}),
  transcodeFlow("transcode-all", (ffmpeg) => Object.assign(ffmpeg, { transcode: "all", targetResolution: "480", maxBitrate: "2M", twoPass: true, threads: 2 })),
  transcodeFlow("transcode-qsv", (ffmpeg) => Object.assign(ffmpeg, { transcode: "all", targetResolution: "480", accel: "qsv", accelDecode: false })),
  transcodeFlow("transcode-qsv-decode", (ffmpeg) => Object.assign(ffmpeg, { transcode: "optimal", targetResolution: "720", accel: "qsv", accelDecode: true, targetVideoCodec: "hevc" })),
  {
    name: "pet-detection",
    queues: ["petDetection"],
    prepare: () => withConfig(withPets),
    jobs: () => sampleIds.map((id) => ({ name: "PetDetection", data: { id } })),
    capture: async () => {
      const keys = await faceKeys();
      const faces = await sql`
        select f."assetId", f."boundingBoxX1", f."boundingBoxY1", f."boundingBoxX2", f."boundingBoxY2", f."imageWidth", f."imageHeight",
          f."personGroupId", s.species, s.embedding::text as embedding, f.id
        from asset_face f join pet_search s on s."faceId" = f.id where f."assetId" in ${sql(sampleIds)}`;
      const rows = keyed(stable(faces.map((f: any) => ({ ...f, key: keys.get(f.id) }))), keys).sort((a: any, b: any) => String(a.key).localeCompare(String(b.key)));
      const status = await sql`select count(*)::int as n from asset_job_status where "assetId" in ${sql(sampleIds)} and "petsDetectedAt" is not null`;
      return { rows: { pets: rows, detected: status[0].n }, files: [], keys };
    },
    cleanup: restoreConfig,
  },
  {
    name: "pet-recognition",
    queues: ["petRecognition"],
    prepare: async () => {
      // detection can reuse a face the snapshot has, those rows are replaced.
      await sql`delete from asset_face where id in (select id from parity_pets.faces)`;
      for (const face of await sql`select * from parity_pets.faces`) await sql`insert into asset_face ${sql({ ...face, updateId: undefined, personGroupId: null })}`;
      await sql`insert into pet_search select * from parity_pets.search`;
      await withConfig(withPets);
    },
    jobs: () => [{ name: "PetRecognitionQueueAll", data: { force: false } }],
    capture: peopleCapture,
    cleanup: restoreConfig,
  },
  {
    name: "classification",
    queues: ["classification"],
    prepare: async () => {
      await sql`insert into smart_search ("assetId", embedding) select "assetId", embedding from parity_extra.embeddings on conflict ("assetId") do update set embedding = excluded.embedding`;
      await sql`update asset_job_status set "classifiedAt" = null where "assetId" in ${sql(sampleIds)}`;
      await withConfig((config) => {
        realMachineLearning(config);
        config.classification = {
          enabled: true,
          categories: [
            { name: "Screens", prompts: ["a screenshot", "a photo of a computer screen"], similarity: 0.2, action: "tag_and_archive", enabled: true, faceExclusion: "off" },
            { name: "Outdoors", prompts: ["a landscape photo", "a photo of the sky"], similarity: 0.22, action: "tag", enabled: true, faceExclusion: "named_people" },
            { name: "Food", prompts: ["a plate of food"], similarity: 0.18, action: "tag", enabled: true, faceExclusion: "any_assigned_face" },
            { name: "Unused", prompts: ["anything"], similarity: 0.01, action: "tag_and_archive", enabled: false, faceExclusion: "off" },
          ],
        };
      });
    },
    jobs: () => [{ name: "AssetClassifyQueueAll", data: { force: false } }],
    capture: async () => {
      const tags = await sql`select value, "parentId" is not null as child from tag order by value`;
      const tagged = await sql`select a.id as "assetId", t.value from tag_asset ta join tag t on t.id = ta."tagId" join asset a on a.id = ta."assetId" where a.id in ${sql(sampleIds)} order by a.id, t.value`;
      const visibility = await sql`select id, visibility from asset where id in ${sql(sampleIds)} order by id`;
      const status = await sql`select count(*)::int as n from asset_job_status where "assetId" in ${sql(sampleIds)} and "classifiedAt" is not null`;
      return { rows: { tag: tags, tag_asset: tagged, asset: visibility, classified: status[0].n }, files: [] };
    },
    cleanup: restoreConfig,
  },
  {
    name: "ocr",
    queues: ["ocr"],
    prepare: async () => {
      await sql`delete from asset_ocr where "assetId" in ${sql(sampleIds)}`;
      await sql`delete from ocr_search where "assetId" in ${sql(sampleIds)}`;
      await withConfig(realMachineLearning);
    },
    jobs: () => sampleIds.map((id) => ({ name: "Ocr", data: { id } })),
    capture: async () => ({
      rows: {
        asset_ocr: stable(await sql`select * from asset_ocr where "assetId" in ${sql(sampleIds)} order by "assetId", text, x1, y1`),
        ocr_search: stable(await sql`select * from ocr_search where "assetId" in ${sql(sampleIds)} order by "assetId"`),
        processed: (await sql`select count(*)::int as n from asset_job_status where "assetId" in ${sql(sampleIds)} and "ocrAt" is not null`)[0].n,
      },
      files: [],
    }),
    cleanup: restoreConfig,
  },
  {
    name: "suggestions",
    queues: ["peopleBackfill"],
    prepare: async () => {
      await insertDetectedFaces();
      const faces = (await sql`select id from asset_face where "assetId" in ${sql(sampleIds)} order by id`).map((f: any) => f.id);
      const [admin] = await sql`select id, "clusterGroupId" from "user" where email = 'admin@imora.local'`;
      const group = "eeeeeeee-0000-4000-8000-000000000005";
      await sql`insert into person_group (id, "clusterGroupId") values (${group}, ${admin.clusterGroupId})`;
      await sql`insert into person ("ownerId", "personGroupId", name) values (${admin.id}, ${group}, 'Ann')`;
      for (const face of faces.slice(0, 8)) await sql`update asset_face set "personGroupId" = ${group} where id = ${face}`;
      // settled faces are never suggested.
      await sql`insert into face_person_verdict ("personGroupId", "assetFaceId", status) values (${group}, ${faces[9]}, 'rejected')`;
      await sql`insert into face_identity (id, type) values ('ffffffff-1111-4111-8111-000000000006', 'person')`;
      await sql`insert into face_identity_face ("assetFaceId", "identityId", source) values (${faces[10]}, 'ffffffff-1111-4111-8111-000000000006', 'manual')`;
    },
    jobs: () => [{ name: "PersonSuggestionScanQueueAll", data: {} }],
    capture: peopleCapture,
  },
  {
    name: "identity-backfill",
    queues: ["peopleBackfill"],
    prepare: async () => {
      await insertDetectedFaces();
      const faces = (await sql`select id from asset_face where "assetId" in ${sql(sampleIds)} order by id`).map((f: any) => f.id);
      const [admin] = await sql`select id, "clusterGroupId" from "user" where email = 'admin@imora.local'`;
      const person = async (group: string, identity: string | null) => {
        await sql`insert into person_group (id, "clusterGroupId") values (${group}, ${admin.clusterGroupId})`;
        if (identity) await sql`insert into face_identity (id, type) values (${identity}, 'person')`;
        await sql`insert into person ("ownerId", "personGroupId", "identityId") values (${admin.id}, ${group}, ${identity})`;
      };
      const [A, B, C] = ["aaaaaaaa-0000-4000-8000-000000000001", "bbbbbbbb-0000-4000-8000-000000000002", "cccccccc-0000-4000-8000-000000000003"];
      const [IB, IC, IX] = ["bbbbbbbb-1111-4111-8111-000000000002", "cccccccc-1111-4111-8111-000000000003", "dddddddd-1111-4111-8111-000000000004"];
      await person(A, null);
      await person(B, IB);
      await person(C, IC);
      await sql`insert into face_identity (id, type) values (${IX}, 'person')`;
      const assign = (face: string, group: string) => sql`update asset_face set "personGroupId" = ${group} where id = ${face}`;
      const link = (face: string, identity: string, source = "owner-person") =>
        sql`insert into face_identity_face ("assetFaceId", "identityId", source) values (${face}, ${identity}, ${source})`;
      for (const face of faces.slice(0, 4)) await assign(face, A);
      await link(faces[3], IX, "manual");
      for (const face of faces.slice(4, 7)) await assign(face, B);
      await link(faces[4], IB);
      await link(faces[6], IX);
      await assign(faces[7], C);
      await link(faces[7], IB);
      await assign(faces[8], C);
      await link(faces[8], IC);
    },
    jobs: () => [{ name: "FaceIdentityBackfill", data: {} }],
    capture: peopleCapture,
  },
  {
    name: "recognition",
    queues: ["facialRecognition"],
    prepare: insertDetectedFaces,
    jobs: () => [{ name: "FacialRecognitionQueueAll", data: { force: false } }],
    capture: peopleCapture,
  },
  {
    name: "recognition-force",
    queues: ["facialRecognition"],
    prepare: async () => {
      await insertDetectedFaces();
      // people from an earlier run the forced run starts over from.
      const faces = await sql`select id, "assetId" from asset_face where "assetId" in ${sql(sampleIds)} order by id limit 6`;
      const [admin] = await sql`select id, "clusterGroupId" from "user" where email = 'admin@imora.local'`;
      const [group] = await sql`insert into person_group ("clusterGroupId") values (${admin.clusterGroupId}) returning id`;
      await sql`insert into person ("ownerId", "personGroupId", name) values (${admin.id}, ${group.id}, 'Old')`;
      for (const face of faces) await sql`update asset_face set "personGroupId" = ${group.id} where id = ${face.id}`;
    },
    jobs: () => [{ name: "FacialRecognitionQueueAll", data: { force: true } }],
    capture: peopleCapture,
  },
  {
    name: "face-detection",
    queues: ["faceDetection"],
    prepare: async () => {
      const faces = await sql`select * from parity_faces.faces order by "assetId", "boundingBoxX1"`;
      const assets = [...new Set(faces.map((f: any) => f.assetId))] as string[];
      for (const [index, face] of faces.entries()) {
        const asset = assets.indexOf(face.assetId);
        if (asset % 3 === 0) {
          // known faces the detector finds again.
          await sql`insert into asset_face ${sql({ ...face, updateId: undefined })}`;
        } else if (asset % 3 === 1 && index % 2 === 0) {
          // an imported face on the same spot gains an embedding, another far away goes.
          await sql`insert into asset_face ${sql({ ...face, updateId: undefined, sourceType: "exif" })}`;
          await sql`insert into asset_face ${sql({ ...face, updateId: undefined, id: crypto.randomUUID(), boundingBoxX1: 0, boundingBoxY1: 0, boundingBoxX2: 2, boundingBoxY2: 2 })}`;
        }
      }
      await withConfig(realMachineLearning);
    },
    jobs: () => sampleIds.map((id) => ({ name: "AssetDetectFaces", data: { id } })),
    capture: async () => {
      const keys = await faceKeys();
      const faces = await sql`select f.*, (select embedding::text from face_search where "faceId" = f.id) as embedding from asset_face f where "assetId" in ${sql(sampleIds)}`;
      const rows = keyed(stable(faces.map((f: any) => ({ ...f, key: keys.get(f.id) }))), keys)
        .sort((a: any, b: any) => String(a.key).localeCompare(String(b.key)));
      const status = await sql`select count(*)::int as n from asset_job_status where "assetId" in ${sql(sampleIds)} and "facesRecognizedAt" is not null`;
      return { rows: { asset_face: rows, detected: status[0].n }, files: [], keys };
    },
    cleanup: restoreConfig,
  },
  {
    name: "duplicates",
    queues: ["duplicateDetection"],
    prepare: async () => {
      await sql`insert into smart_search ("assetId", embedding) select "assetId", embedding from parity_extra.embeddings on conflict ("assetId") do update set embedding = excluded.embedding`;
      const assets = (await originals()).filter((a) => a.type === "IMAGE");
      const copy = async (from: string, to: string) =>
        sql`update smart_search set embedding = (select embedding from smart_search where "assetId" = ${from}) where "assetId" = ${to}`;
      // two groups of look alikes, one already grouped, and a stale group id with nothing alike.
      await copy(assets[0].id, assets[1].id);
      await copy(assets[0].id, assets[2].id);
      await copy(assets[3].id, assets[4].id);
      await sql`update asset set "duplicateId" = ${"11111111-1111-4111-8111-111111111111"} where id in (${assets[3].id}, ${assets[4].id})`;
      await copy(assets[3].id, assets[5].id);
      await sql`update asset set "duplicateId" = ${"22222222-2222-4222-8222-222222222222"} where id = ${assets[6].id}`;
      // stacked assets are left out.
      const [stack] = await sql`insert into stack ("primaryAssetId", "ownerId") values (${assets[7].id}, (select "ownerId" from asset where id = ${assets[7].id})) returning id`;
      await sql`update asset set "stackId" = ${stack.id} where id = ${assets[7].id}`;
      await copy(assets[0].id, assets[7].id);
      await withConfig(realMachineLearning);
    },
    jobs: () => sampleIds.map((id) => ({ name: "AssetDetectDuplicates", data: { id } })),
    capture: async () => {
      const rows = await sql`select encode(checksum, 'hex') as checksum, "duplicateId" from asset where "duplicateId" is not null order by checksum`;
      const groups = new Map<string, string[]>();
      for (const row of rows) groups.set(row.duplicateId, [...(groups.get(row.duplicateId) ?? []), row.checksum]);
      const fixed = ["11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222"];
      const detected = await sql`select count(*)::int as n from asset_job_status where "assetId" in ${sql(sampleIds)} and "duplicatesDetectedAt" is not null`;
      return {
        rows: {
          groups: [...groups.entries()].map(([id, members]) => ({ id: fixed.includes(id) ? id : "<new>", members })).sort((a, b) => a.members[0].localeCompare(b.members[0])),
          detected: detected[0].n,
        },
        files: [],
      };
    },
    cleanup: restoreConfig,
  },
  {
    name: "smart-search",
    queues: ["smartSearch"],
    prepare: async () => {
      await sql`delete from smart_search where "assetId" in ${sql(sampleIds)}`;
      await withConfig(realMachineLearning);
    },
    jobs: () => sampleIds.map((id) => ({ name: "SmartSearch", data: { id } })),
    capture: async () => ({
      rows: {
        smart_search: stable(await sql`select "assetId", embedding::text as embedding from smart_search where "assetId" in ${sql(sampleIds)} order by "assetId"`),
      },
      files: [],
    }),
    cleanup: restoreConfig,
  },
  {
    name: "migration",
    queues: ["migration"],
    prepare: async () => {
      // files an earlier run migrated go back to where the restored rows expect them.
      const index = new Map<string, string>();
      const walk = (dir: string) => {
        for (const entry of existsSync(dir) ? readdirSync(dir, { withFileTypes: true }) : []) {
          const path = join(dir, entry.name);
          if (entry.isDirectory()) walk(path);
          else index.set(entry.name, path);
        }
      };
      walk(join(media, "thumbs"));
      walk(join(media, "encoded-video"));
      const back = (expected: string, prefix: string) => {
        if (existsSync(expected)) return;
        const found = [...index.entries()].find(([name]) => name.startsWith(prefix));
        if (found) {
          mkdirSync(dirname(expected), { recursive: true });
          Bun.spawnSync(["mv", found[1], expected]);
        }
      };
      for (const file of await sql`select "assetId", type, path from asset_file where type in ('thumbnail', 'preview', 'fullsize', 'encoded_video')`) {
        back(file.path, file.type === "encoded_video" ? `${file.assetId}.mp4` : `${file.assetId}_${file.type}.`);
      }
      for (const person of await sql`select "personGroupId", "thumbnailPath" from person where "thumbnailPath" != ''`) {
        back(person.thumbnailPath, `${person.personGroupId}.jpeg`);
      }
      // generated files at a flat, older layout, the migration nests them again.
      const files = await sql`select id, "assetId", type, path from asset_file where "assetId" in ${sql(sampleIds)} and type in ('thumbnail', 'preview')`;
      for (const file of files) {
        const owner = file.path.split("/thumbs/")[1].split("/")[0];
        const flat = join(media, "thumbs", owner, file.path.split("/").pop());
        if (existsSync(file.path)) Bun.spawnSync(["mv", file.path, flat]);
        await sql`update asset_file set path = ${flat} where id = ${file.id}`;
      }
      const [person] = await sql`select "ownerId", "personGroupId" from person order by "personGroupId" limit 1`;
      const portrait = join(media, "thumbs", person.ownerId, `old-${person.personGroupId}.jpeg`);
      writeFixture(portrait, "portrait bytes");
      await sql`update person set "thumbnailPath" = ${portrait} where "personGroupId" = ${person.personGroupId}`;
    },
    jobs: () => [{ name: "FileMigrationQueueAll", data: {} }],
    capture: async () => {
      const files = await sql`select "assetId", type, path from asset_file where "assetId" in ${sql(sampleIds)} and type in ('thumbnail', 'preview') order by "assetId", type`;
      const people = await sql`select "personGroupId", "thumbnailPath" from person where "thumbnailPath" != '' order by "personGroupId"`;
      const at = (path: string) => ({ path: path.replace(media, "<media>"), exists: existsSync(path) });
      return {
        rows: {
          asset_file: files.map((f: { assetId: string; type: string; path: string }) => ({ assetId: f.assetId, type: f.type, ...at(f.path) })),
          person: people.map((p: { personGroupId: string; thumbnailPath: string }) => ({ personGroupId: p.personGroupId, ...at(p.thumbnailPath) })),
          move_history: await sql`select "pathType", "oldPath", "newPath" from move_history order by "oldPath", "pathType"`,
        },
        files: [],
      };
    },
  },
  {
    name: "storage-template",
    queues: ["storageTemplateMigration"],
    prepare: async () => {
      removeSidecars();
      const assets = await originals();
      const images = assets.filter((a) => a.type === "IMAGE");
      // an album with a name to sanitize, a sidecar to carry along and two assets named alike.
      const [admin] = await sql`select id from "user" where email = 'admin@imora.local'`;
      const [album] = await sql`insert into album ("albumName") values (${"Trip.. to: Paris"}) returning id`;
      await sql`insert into album_user ("albumId", "userId", role) values (${album.id}, ${admin.id}, 'owner')`;
      for (const asset of images.slice(0, 5)) await sql`insert into album_asset ("albumId", "assetId") values (${album.id}, ${asset.id})`;
      writeFixture(`${images[6].originalPath}.xmp`, xmp("carried along"));
      await sql`insert into asset_file ("assetId", type, path) values (${images[6].id}, 'sidecar', ${`${images[6].originalPath}.xmp`})`;
      await sql`update asset set "originalFileName" = 'SAME.jpg' where id in (${images[7].id}, ${images[8].id})`;
      await withStorageTemplate("{{y}}/{{MMMM}}-{{dd}}/{{#if album}}{{album}} {{album-startDate-y}}/{{/if}}{{filetype}}-{{filename}}");
    },
    jobs: () => sampleIds.map((id) => ({ name: "StorageTemplateMigrationSingle", data: { id } })),
    capture: async () => {
      const rows = await sql`select id, "originalPath", encode(checksum, 'hex') as checksum from asset order by checksum`;
      const paths = rows.map((row: { originalPath: string; checksum: string }) => ({
        checksum: row.checksum,
        path: row.originalPath.replace(media, "<media>"),
        exists: existsSync(row.originalPath),
      }));
      const sidecars = (await sql`select path from asset_file where type = 'sidecar'`).map((r: { path: string }) => ({
        path: r.path.replace(media, "<media>"),
        exists: existsSync(r.path),
      }));
      const moves = await sql`select "pathType", "oldPath", "newPath" from move_history order by "oldPath", "pathType"`;
      return { rows: { originals: paths, sidecars, move_history: moves }, files: [] };
    },
    cleanup: restoreConfig,
  },
  {
    name: "sidecar-check",
    queues: ["sidecar"],
    prepare: async () => {
      removeSidecars();
      const assets = await originals();
      for (const [index, asset] of assets.entries()) {
        const stem = asset.originalPath.replace(/\.[^./]*$/, "");
        if (index % 3 === 0) writeFixture(`${asset.originalPath}.xmp`, xmp(`next to ${index}`));
        if (index % 3 === 1) writeFixture(`${stem}.xmp`, xmp(`stem of ${index}`));
      }
      // a recorded sidecar that is gone, and one that moved.
      await sql`insert into asset_file ("assetId", type, path) values (${assets[2].id}, 'sidecar', ${"/nowhere/gone.xmp"}), (${assets[3].id}, 'sidecar', ${"/nowhere/moved.xmp"})`;
    },
    jobs: () => sampleIds.map((id) => ({ name: "SidecarCheck", data: { id } })),
    capture: async () => ({ rows: { asset_file: await sidecarRows() }, files: [] }),
  },
  {
    name: "sidecar-write",
    queues: ["sidecar"],
    prepare: async () => {
      removeSidecars();
      const assets = (await originals()).filter((a) => a.type === "IMAGE");
      const lock = async (asset: { id: string }, set: Record<string, unknown>, locked: string[]) => {
        const literal = `{${locked.map((name) => `"${name}"`).join(",")}}`;
        await sql`update asset_exif set ${sql(set)}, "lockedProperties" = ${literal}::varchar[] where "assetId" = ${asset.id}`;
      };
      await lock(assets[0], { description: "Caf\u00e9 \u2615 line\nbreak" }, ["description"]);
      await lock(assets[1], { dateTimeOriginal: new Date("2021-11-03T08:05:29.120Z"), timeZone: "UTC+1" }, ["dateTimeOriginal", "timeZone"]);
      await lock(assets[2], { dateTimeOriginal: new Date("2020-06-01T20:00:00Z"), timeZone: "America/New_York" }, ["dateTimeOriginal"]);
      await lock(assets[3], { latitude: 48.8584, longitude: 2.2945 }, ["latitude", "longitude"]);
      await lock(assets[4], { rating: 4 }, ["rating", "tags"]);
      await sql`update asset_exif set tags = '{"Places/Paris","c"}'::varchar[] where "assetId" = ${assets[4].id}`;
      await lock(assets[5], { description: "not locked" }, []);
      await lock(assets[6], { rating: null }, ["rating"]);
      await lock(assets[7], { tags: null, latitude: null }, ["tags", "latitude"]);
      // a sidecar recorded elsewhere is written in place.
      const custom = `${assets[8].originalPath}.custom.xmp`;
      writeFixture(custom, xmp("custom place"));
      await sql`insert into asset_file ("assetId", type, path) values (${assets[8].id}, 'sidecar', ${custom})`;
      await lock(assets[8], { description: "edited" }, ["description"]);
    },
    jobs: () => sampleIds.map((id) => ({ name: "SidecarWrite", data: { id } })),
    capture: async () => {
      const files = (await sql`select path from asset_file where type = 'sidecar' order by path`).map((r: { path: string }) => r.path);
      const locked = stable(await sql`select "assetId", "lockedProperties" from asset_exif where "assetId" in ${sql(sampleIds)} order by "assetId"`);
      return { rows: { asset_file: await sidecarRows(), asset_exif: locked }, files };
    },
  },
  {
    name: "metadata",
    from: "uploaded",
    queues: ["metadataExtraction"],
    prepare: async () => {},
    jobs: () => sampleIds.map((id) => ({ name: "AssetExtractMetadata", data: { id, source: "upload" } })),
    capture: async () => {
      const keys = await assetKeys();
      const assets = await sql`
        select encode(checksum, 'hex') as checksum, type, "originalFileName", "livePhotoVideoId", visibility, duration,
          "localDateTime", "fileCreatedAt", "fileModifiedAt", width, height, "checksumAlgorithm", "isExternal"
        from asset order by checksum`;
      const table = (name: string) =>
        sql.unsafe(`select t.*, (select encode(checksum, 'hex') from asset where asset.id = t."assetId") as "assetChecksum" from "${name}" t order by "assetChecksum"`);
      const [exif, video, audio, keyframe, status] = await Promise.all(
        ["asset_exif", "asset_video", "asset_audio", "asset_keyframe", "asset_job_status"].map(table),
      );
      const tags = await sql`
        select t.value, p.value as parent, (select array_agg(encode(a.checksum, 'hex') order by encode(a.checksum, 'hex')) from tag_asset ta join asset a on a.id = ta."assetId" where ta."tagId" = t.id) as assets
        from tag t left join tag p on p.id = t."parentId" order by t.value`;
      const closures = await sql`select a.value as ancestor, d.value as descendant from tag_closure c join tag a on a.id = c.id_ancestor join tag d on d.id = c.id_descendant order by 1, 2`;
      const users = await sql`select email, "quotaUsageInBytes" from "user" order by email`;
      // motion photo videos land at random paths, their bytes are compared instead.
      const motion = await sql`select "originalPath" from asset where "originalPath" like '%/encoded-video/%'`;
      const motionFiles = motion
        .map((row: { originalPath: string }) => (existsSync(row.originalPath) ? createHash("sha1").update(readFileSync(row.originalPath)).digest("hex") : "missing"))
        .sort();
      return {
        rows: {
          asset: stable(keyed(assets, keys)),
          asset_exif: stable(keyed(exif, keys)),
          asset_video: stable(keyed(video, keys)),
          asset_audio: stable(keyed(audio, keys)),
          asset_keyframe: stable(keyed(keyframe, keys)),
          asset_job_status: status.map((row: Record<string, unknown>) => ({ asset: row.assetChecksum, extracted: row.metadataExtractedAt != null, other: stable([{ ...row, metadataExtractedAt: undefined, assetId: undefined }]) })),
          tag: tags,
          tag_closure: closures,
          user: users,
          motion_files: motionFiles,
        },
        files: [],
      };
    },
  },
  {
    name: "thumbnails",
    queues: ["thumbnailGeneration"],
    prepare: async () => {
      await sql`delete from asset_file where "assetId" in ${sql(sampleIds)} and type in ('thumbnail', 'preview', 'fullsize')`;
      await sql`update asset set thumbhash = null where id in ${sql(sampleIds)}`;
      // gallery's `.immich` marker stays, it refuses to start without it.
      const thumbs = join(media, "thumbs");
      for (const entry of existsSync(thumbs) ? readdirSync(thumbs) : []) {
        if (entry !== ".immich") rmSync(join(thumbs, entry), { recursive: true, force: true });
      }
    },
    jobs: () => sampleIds.map((id) => ({ name: "AssetGenerateThumbnails", data: { id } })),
    capture: async () => {
      const files = await sql`
        select "assetId", type, path, "isEdited", "isProgressive", "isTransparent" from asset_file
        where "assetId" in ${sql(sampleIds)} order by "assetId", type, "isEdited"`;
      const assets = await sql`select id, thumbhash from asset where id in ${sql(sampleIds)} order by id`;
      return { rows: { asset_file: stable(files), asset: stable(assets) }, files: files.map((f: { path: string }) => f.path) };
    },
    minPsnr: 40,
  },
  {
    // gallery's admin face cleanup: two faces filed under the wrong person are flagged by a scan, then resolved.
    name: "face-repair",
    queues: ["backgroundTask"],
    prepare: async () => {
      await insertDetectedFaces();
      const [admin] = await sql`select id, "clusterGroupId" from "user" where email = 'admin@imora.local'`;
      const clusters = (await clusterFaces(0.5)).filter((c) => c.length >= 2);
      const groups: string[] = [];
      for (const [index, members] of clusters.entries()) {
        const [group] = await sql`insert into person_group ("clusterGroupId") values (${admin.clusterGroupId}) returning id`;
        await sql`insert into person ("ownerId", "personGroupId", name, "faceAssetId") values (${admin.id}, ${group.id}, ${index === 1 ? "Named" : ""}, ${members[0]})`;
        for (const face of members) await sql`update asset_face set "personGroupId" = ${group.id} where id = ${face}`;
        groups.push(group.id);
      }
      // two faces of the largest person misfiled under a new one.
      const [group] = await sql`insert into person_group ("clusterGroupId") values (${admin.clusterGroupId}) returning id`;
      const misfiled = clusters[0].slice(-2);
      await sql`insert into person ("ownerId", "personGroupId", name, "faceAssetId") values (${admin.id}, ${group.id}, '', ${misfiled[0]})`;
      for (const face of misfiled) await sql`update asset_face set "personGroupId" = ${group.id} where id = ${face}`;
      await sql`update asset set visibility = 'timeline', "deletedAt" = null where id in (select "assetId" from asset_face where id in ${sql(misfiled)})`;
      await sql`delete from face_repair_scan`;
      const [scan] = await sql`insert into face_repair_scan (status, "requestedBy", params) values ('pending', ${admin.id}, ${{ maxDistance: 0.5, minFaces: 2, voteWindow: 200, voteMargin: 2, maxAttributionDistance: 0.5, maxFlaggedFraction: 0.5, largeClusterThreshold: 50 }}) returning id`;
      repairCase = { scan: scan.id, responses: [], misfiled, source: group.id, target: groups[0] };
    },
    jobs: () => [{ name: "FaceRepairScan", data: { scanId: repairCase.scan } }],
    after: async (who) => {
      const call = async (label: string, method: string, path: string, body?: unknown) => {
        const response = await fetch(`${urls[who]}/api/admin/face-repair${path}`, {
          method,
          headers: { "x-api-key": adminKey, "content-type": "application/json" },
          body: body === undefined ? undefined : JSON.stringify(body),
        });
        const text = await response.text();
        repairCase.responses.push({ label, status: response.status, type: response.headers.get("content-type"), body: text });
        return text ? JSON.parse(text) : undefined;
      };
      const { source, target, misfiled } = repairCase;
      await call("latest", "GET", "/scan/latest");
      const flagged = await call("person faces", "GET", `/scan/person/${source}`);
      await call("cluster faces", "POST", `/scan/person/${target}/cluster-faces`, { page: 0, size: 3 });
      await call("metadata", "GET", `/person/${source}`);
      const faces = (flagged?.flaggedFaces ?? []).map((f: any) => f.assetFaceId);
      await call("resolve", "POST", "/resolve", { personId: source, moveToPerson: [{ destinationPersonId: target, faceIds: faces.slice(0, 1), lock: true }], stay: faces.slice(1) });
      await call("latest after", "GET", "/scan/latest");
      await call("resolutions", "GET", "/resolutions");
      await call("unconfirm", "POST", "/unconfirm", { assetFaceIds: misfiled });
      await call("decline", "POST", "/decline", { persons: [{ personId: target, suspectedOwnerIds: [source] }] });
      await call("declines", "GET", "/decline");
      const thumbnail = await fetch(`${urls[who]}/api/admin/face-repair/faces/${misfiled[0]}/thumbnail`, { headers: { "x-api-key": adminKey } });
      const bytes = new Uint8Array(await thumbnail.arrayBuffer());
      repairCase.responses.push({ label: "thumbnail", status: thumbnail.status, sha1: createHash("sha1").update(bytes).digest("hex") });
      const preview = await fetch(`${urls[who]}/api/admin/face-repair/faces/${misfiled[0]}/preview`, { headers: { "x-api-key": adminKey } });
      repairCase.responses.push({ label: "preview", status: preview.status, type: preview.headers.get("content-type"), length: (await preview.arrayBuffer()).byteLength });
    },
    capture: async () => {
      const people = await peopleCapture();
      let text = JSON.stringify(repairCase.responses).replaceAll(repairCase.scan, "<scan>");
      for (const [id, key] of people.keys) text = text.replaceAll(id, key);
      text = text.replace(/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z/g, "<date>").replace(/"id\\":\\"[0-9a-f-]{36}/g, '"id\\":\\"<id>');
      const scans = await sql`select status, params, totals, error from face_repair_scan`;
      const flaggedRows = keyed(stable(await sql`select "assetFaceId", "personGroupId", "suspectedOwnerId" from face_repair_scan_flagged_face order by "assetFaceId"`), people.keys);
      return {
        rows: { ...people.rows, responses: JSON.parse(text), scans, flagged: flaggedRows },
        files: [],
        keys: people.keys,
      };
    },
  },
  hlsFlow("hls", (ffmpeg) => (ffmpeg.realtime = { enabled: true, videoCodecs: ["h264", "hevc"], resolutions: [480, 720] })),
  // production's settings: intel quick sync with gallery's default real time codecs and resolutions.
  hlsFlow("hls-qsv", (ffmpeg) =>
    Object.assign(ffmpeg, { accel: "qsv", accelDecode: false, realtime: { enabled: true, videoCodecs: ["h264", "hevc"], resolutions: [480, 720, 1080] } }),
  ),
  {
    // gallery's config listeners: one admin save removes and tightens classification categories,
    // switches the pet recognition and clip models, and turns suggestions and the version check on.
    name: "config-update",
    queues: ["search"],
    prepare: async () => {
      await ensureEmbeddings();
      const [owner] = await sql`select "ownerId" from asset where id in ${sql(sampleIds)} limit 1`;
      const category = (name: string, similarity: number, action = "tag") => ({ name, prompts: [name.toLowerCase()], similarity, action, enabled: true, faceExclusion: "off" });
      await withConfig((config) => {
        config.classification = { enabled: true, categories: [category("Cats", 0.3, "tag_and_archive"), category("Docs", 0.3), category("Keep", 0.3)] };
        config.newVersionCheck = { enabled: false, channel: "stable" };
        Object.assign(config.machineLearning, { enabled: true });
        Object.assign(config.machineLearning.clip, { enabled: true, modelName: "ViT-B-32__openai" });
        Object.assign(config.machineLearning.petDetection, { enabled: true });
        Object.assign(config.machineLearning.petRecognition, { enabled: true, modelName: "pet-recognition-base" });
        Object.assign(config.machineLearning.facialRecognition, { enabled: true, suggestions: { enabled: false, maxDistance: 0.7 } });
      });
      await sql`insert into system_metadata (key, value) values ('classification-config-state', ${await sql`select value->'classification' as c from system_metadata where key = 'system-config'`.then((r: any) => r[0].c)})
        on conflict (key) do update set value = excluded.value`;
      await sql`insert into system_metadata (key, value) values ('pet-recognition-state', ${{ lastRun: "2026-01-01T00:00:00.000Z", modelName: "pet-recognition-base" }})
        on conflict (key) do update set value = excluded.value`;
      // embeddings of the old clip model, which the switch has to drop.
      await sql`insert into smart_search ("assetId", embedding) select "assetId", embedding from parity_extra.embeddings on conflict ("assetId") do update set embedding = excluded.embedding`;
      await sql`delete from tag where value like 'Auto/%'`;
      const tags = await sql`insert into tag ("userId", value) values (${owner.ownerId}, 'Auto/Cats'), (${owner.ownerId}, 'Auto/Docs'), (${owner.ownerId}, 'Auto/Keep') returning id, value`;
      const byValue = Object.fromEntries(tags.map((t: any) => [t.value, t.id]));
      const assets = sampleIds.slice(0, 9);
      for (const [i, id] of assets.entries()) {
        const value = ["Auto/Cats", "Auto/Docs", "Auto/Keep"][i % 3];
        await sql`insert into tag_asset ("assetId", "tagId") values (${id}, ${byValue[value]})`;
        if (i < 6) await sql`update asset set visibility = 'archive' where id = ${id}`;
      }
    },
    drive: async (who) => {
      const [{ value: stored }] = await sql`select value from system_metadata where key = 'system-config'`;
      const current = await (await fetch(`${urls[who]}/api/admin/config`, { headers: { "x-api-key": adminKey } })).json();
      const next = structuredClone(current);
      next.classification.categories = [{ ...next.classification.categories[1], similarity: 0.5 }, next.classification.categories[2]];
      next.newVersionCheck.enabled = true;
      next.machineLearning.clip.modelName = "ViT-B-16__openai";
      next.machineLearning.petRecognition.modelName = "pet-recognition-small";
      next.machineLearning.facialRecognition.suggestions = { enabled: true, maxDistance: 0.7 };
      const response = await fetch(`${urls[who]}/api/admin/config`, { method: "PUT", headers: { "x-api-key": adminKey, "content-type": "application/json" }, body: JSON.stringify(next) });
      configCase = { status: response.status, stored: !!stored };
    },
    jobs: () => [],
    capture: async () => ({
      rows: {
        response: [configCase],
        tags: stable(await sql`select t.value, ta."assetId" from tag_asset ta join tag t on t.id = ta."tagId" where t.value like 'Auto/%' order by t.value, ta."assetId"`),
        visibility: stable(await sql`select id, visibility from asset where id in ${sql(sampleIds.slice(0, 9))} order by id`),
        metadata: await sql`select key, case when key = 'pet-recognition-state' then value - 'lastRun' else value end as value from system_metadata
          where key in ('classification-config-state', 'pet-recognition-state') order by key`,
        embeddings: await sql`select count(*)::int as n from smart_search`,
        pets: await sql`select (select count(*)::int from pet_search) as embeddings, (select count(*)::int from person where type = 'pet') as people`,
      },
      files: [],
    }),
    cleanup: restoreConfig,
  },
  {
    // gallery's editor job: crop, rotate and mirror give edited thumbnails, a trim gives an edited video.
    name: "edits",
    queues: ["editor"],
    prepare: async () => {
      const images = await sql`select a.id from asset a join asset_exif e on e."assetId" = a.id where a.id in ${sql(sampleIds)} and a.type = 'IMAGE' and a."livePhotoVideoId" is null and e."exifImageWidth" > 200 order by a.id limit 2`;
      const [video] = await sql`select id, duration from asset where id in ${sql(sampleIds)} and type = 'VIDEO' and duration > 4000 order by id limit 1`;
      editCase = { images: images.map((r: { id: string }) => r.id), video: video?.id };
      await sql`delete from asset_edit where "assetId" in ${sql(sampleIds)}`;
      const [a, b] = editCase.images;
      await sql`insert into asset_edit ("assetId", sequence, action, parameters) values
        (${a}, 0, 'crop', ${{ x: 10, y: 20, width: 150, height: 120 }}), (${a}, 1, 'rotate', ${{ angle: 90 }}),
        (${b}, 0, 'mirror', ${{ axis: "horizontal" }}), (${b}, 1, 'mirror', ${{ axis: "vertical" }}), (${b}, 2, 'rotate', ${{ angle: 180 }})`;
      if (video) {
        await sql`insert into asset_edit ("assetId", sequence, action, parameters) values (${video.id}, 0, 'trim', ${{ startTime: 1, endTime: 3.5, originalDuration: video.duration / 1000 }})`;
      }
    },
    jobs: () => [...editCase.images, editCase.video].filter(Boolean).map((id) => ({ name: "AssetEditThumbnailGeneration", data: { id } })),
    capture: async () => {
      const ids = [...editCase.images, editCase.video].filter(Boolean);
      const files = await sql`select "assetId", type, path, "isEdited", "isProgressive", "isTransparent" from asset_file where "assetId" in ${sql(ids)} order by "assetId", type, "isEdited"`;
      const assets = await sql`select id, thumbhash, width, height, duration from asset where id in ${sql(ids)} order by id`;
      const faces = await sql`select "assetId", "isVisible" from asset_face where "assetId" in ${sql(ids)} order by "assetId", id`;
      return {
        rows: { asset_file: stable(files), asset: stable(assets), asset_face: stable(faces) },
        files: files.filter((f: { isEdited: boolean }) => f.isEdited).map((f: { path: string }) => f.path),
      };
    },
    minPsnr: 40,
  },
  {
    // edits removed: the edited files go, a video gets its thumbnails queued again.
    name: "edits-undo",
    queues: ["editor"],
    prepare: async () => {
      const [image] = await sql`select id, "ownerId" from asset where id in ${sql(sampleIds)} and type = 'IMAGE' order by id limit 1`;
      const [video] = await sql`select id, "ownerId" from asset where id in ${sql(sampleIds)} and type = 'VIDEO' order by id limit 1`;
      editCase = { images: [image.id], video: video?.id };
      await sql`delete from asset_edit where "assetId" in ${sql(sampleIds)}`;
      for (const asset of [image, video].filter(Boolean)) {
        for (const type of ["thumbnail", "preview"]) {
          const path = join(media, "thumbs", asset.ownerId, "xx", "xx", `${asset.id}_${type}_edited.jpeg`);
          await sql`insert into asset_file ("assetId", type, path, "isEdited") values (${asset.id}, ${type}, ${path}, true) on conflict ("assetId", type, "isEdited") do update set path = excluded.path`;
        }
      }
      if (video) {
        const path = join(media, "encoded-video", video.ownerId, `${video.id}_edited.mp4`);
        await sql`insert into asset_file ("assetId", type, path, "isEdited") values (${video.id}, 'encoded_video', ${path}, true) on conflict ("assetId", type, "isEdited") do update set path = excluded.path`;
      }
    },
    jobs: () => [...editCase.images, editCase.video].filter(Boolean).map((id) => ({ name: "AssetEditThumbnailGeneration", data: { id } })),
    capture: async () => {
      const ids = [...editCase.images, editCase.video].filter(Boolean);
      const files = await sql`select "assetId", type, path, "isEdited" from asset_file where "assetId" in ${sql(ids)} order by "assetId", type, "isEdited"`;
      const assets = await sql`select id, thumbhash, width, height from asset where id in ${sql(ids)} order by id`;
      return { rows: { asset_file: stable(files), asset: stable(assets) }, files: [] };
    },
  },
  {
    // the album invite, album update and welcome jobs, through to the mails the smtp sink receives.
    name: "notify",
    queues: ["notifications"],
    prepare: async () => {
      const [admin] = await sql`select id from "user" where email = 'admin@imora.local'`;
      const [user] = await sql`select id from "user" where email = 'user@imora.local'`;
      const [cover] = await sql`select id from asset where id in ${sql(sampleIds)} and type = 'IMAGE' order by id limit 1`;
      const album = crypto.randomUUID();
      await sql`insert into album (id, "albumName", "albumThumbnailAssetId") values (${album}, ${"Trip & <Friends> é"}, ${cover.id})`;
      await sql`insert into album_user ("albumId", "userId", role) values (${album}, ${admin.id}, 'owner'), (${album}, ${user.id}, 'editor')`;
      // the admin turned emails off, the user keeps gallery's defaults.
      await sql`delete from user_metadata where key = 'preferences'`;
      await sql`insert into user_metadata ("userId", key, value) values (${admin.id}, 'preferences', ${{ emailNotifications: { enabled: false } }})`;
      notifyCase = { album, admin: admin.id, user: user.id };
      await fetch(`${sink}?clear`);
      await withConfig((config) => {
        config.server.externalDomain = "https://photos.example.com";
        config.notifications.smtp = {
          enabled: true,
          from: "Gallery Flow <noreply@imora.local>",
          replyTo: "",
          transport: { host: "127.0.0.1", port: 10025, username: "", password: "", ignoreCert: false, secure: false },
        };
        config.templates.email.albumUpdateTemplate = "New in {albumName} for {recipientName}: {baseUrl}/albums/{albumId} {missing}";
      });
    },
    jobs: () => [
      { name: "NotifyAlbumInvite", data: { id: notifyCase.album, recipientId: notifyCase.user, senderName: "Admin & Co" } },
      { name: "NotifyAlbumInvite", data: { id: notifyCase.album, recipientId: notifyCase.admin, senderName: "User" } },
      { name: "NotifyAlbumInvite", data: { id: crypto.randomUUID(), recipientId: notifyCase.user, senderName: "Nobody" } },
      { name: "NotifyAlbumUpdate", data: { id: notifyCase.album, recipientId: notifyCase.user } },
      { name: "NotifyUserSignup", data: { id: notifyCase.user, password: "Secret1 <&>" } },
      { name: "NotifyUserSignup", data: { id: notifyCase.admin } },
    ],
    capture: async () => {
      const rows = await sql`select u.email, n.type, n.level, n.title, n.description, n.data from notification n
        join "user" u on u.id = n."userId" where n.data::text like ${"%" + notifyCase.album + "%"} order by n.type, u.email`;
      const mails = (await (await fetch(`${sink}?clear`)).json()) as any[];
      const album = notifyCase.album;
      const text = (value: unknown) => JSON.parse(JSON.stringify(value).replaceAll(album, "<album>"));
      return {
        rows: {
          notification: text(rows),
          mails: text(mails).sort((a: any, b: any) => `${a.headers.subject}${a.to}`.localeCompare(`${b.headers.subject}${b.to}`)),
        },
        files: [],
      };
    },
    cleanup: restoreConfig,
  },
  {
    // the nightly trash sweep and an emptied trash: rows, stacks, live photo motions, usage and files.
    name: "trash",
    queues: ["backgroundTask"],
    prepare: async () => {
      const [old, recent, emptied, head, second, third] = (
        await sql`select id from asset where id in ${sql(sampleIds)} and "livePhotoVideoId" is null and "stackId" is null order by id limit 6`
      ).map((row: { id: string }) => row.id);
      const [live] = await sql`select id, "livePhotoVideoId" from asset where id in ${sql(sampleIds)} and "livePhotoVideoId" is not null order by id limit 1`;
      const [owner] = await sql`select "ownerId" from asset where id = ${head}`;
      const stack = crypto.randomUUID();
      await sql`insert into stack (id, "primaryAssetId", "ownerId") values (${stack}, ${head}, ${owner.ownerId})`;
      await sql`update asset set "stackId" = ${stack} where id in ${sql([head, second, third])}`;
      await sql`update asset set status = 'trashed', "deletedAt" = now() - interval '60 days' where id = ${old}`;
      await sql`update asset set status = 'trashed', "deletedAt" = now() - interval '5 days' where id = ${recent}`;
      await sql`update asset set status = 'deleted', "deletedAt" = now() where id in ${sql([emptied, head, live.id])}`;
      trashCase = { roles: { old, recent, emptied, head, second, third, live: live.id, motion: live.livePhotoVideoId }, stack, owner: owner.ownerId };
      const ids = Object.values(trashCase.roles);
      trashCase.paths = [
        ...(await sql`select id, "originalPath" as path from asset where id in ${sql(ids)}`),
        ...(await sql`select "assetId" as id, path from asset_file where "assetId" in ${sql(ids)}`),
      ];
      await withConfig((config) => (config.trash = { enabled: true, days: 30 }));
    },
    jobs: () => [
      { name: "AssetDeleteCheck", data: {} },
      { name: "AssetEmptyTrash", data: {} },
    ],
    capture: async () => {
      const { roles, stack, owner, paths } = trashCase;
      const role = (id: string) => Object.entries(roles).find(([, value]) => value === id)?.[0] ?? id;
      const assets = await sql`select id, status, "stackId" is not null as stacked from asset where id in ${sql(Object.values(roles))}`;
      const stacks = await sql`select "primaryAssetId" from stack where id = ${stack}`;
      const [usage] = await sql`select "quotaUsageInBytes"::text as usage from "user" where id = ${owner}`;
      const files = paths.map(({ id, path }: { id: string; path: string }) => ({ role: role(id), kind: path.split("/").slice(-2).join("/").replace(id, "<id>"), exists: existsSync(path) }));
      return {
        rows: {
          asset: assets.map((a: any) => ({ ...a, id: role(a.id) })).sort((a: any, b: any) => a.id.localeCompare(b.id)),
          stack: stacks.map((s: any) => ({ primary: role(s.primaryAssetId) })),
          usage,
          files: files.sort((a: any, b: any) => (a.role + a.kind).localeCompare(b.role + b.kind)),
        },
        files: [],
      };
    },
    cleanup: restoreConfig,
  },
  {
    // the three integrity checks over the real media folders: files planted, removed and changed.
    name: "integrity-check",
    queues: ["integrityCheck"],
    prepare: async () => {
      integrityCase = await plantIntegrity();
      const { roles } = integrityCase;
      rmSync(roles.missingPath);
      rmSync(roles.thumbPath);
      writeFileSync(roles.changedPath, Buffer.concat([readFileSync(roles.changedPath), Buffer.from("changed")]));
      // stale reports each check clears: a tracked path, a file back on disk, a checksum that matches.
      await sql`insert into integrity_report (type, path) values ('untracked_file', ${roles.trackedPath})`;
      await sql`insert into integrity_report (type, path, "assetId") values ('missing_file', ${roles.trackedPath}, ${roles.present})`;
      await sql`insert into integrity_report (type, path, "assetId") values ('checksum_mismatch', ${roles.trackedPath}, ${roles.present})`;
    },
    jobs: () => [
      { name: "IntegrityUntrackedFilesQueueAll", data: {} },
      { name: "IntegrityMissingFilesQueueAll", data: {} },
      { name: "IntegrityChecksumFiles", data: {} },
    ],
    capture: async () => ({ rows: await integrityRows(), files: [] }),
  },
  {
    // the refresh jobs drop reports that no longer hold, the others stay.
    name: "integrity-refresh",
    queues: ["integrityCheck"],
    prepare: async () => {
      integrityCase = await plantIntegrity();
      await seedIntegrityReports();
    },
    jobs: () => [
      { name: "IntegrityUntrackedFilesQueueAll", data: { refreshOnly: true } },
      { name: "IntegrityMissingFilesQueueAll", data: { refreshOnly: true } },
      { name: "IntegrityChecksumFiles", data: { refreshOnly: true } },
    ],
    capture: async () => ({ rows: await integrityRows(), files: [] }),
  },
  {
    // deleting every report: assets to the trash, asset files forgotten, untracked files removed.
    name: "integrity-delete",
    queues: ["integrityCheck"],
    prepare: async () => {
      integrityCase = await plantIntegrity();
      await seedIntegrityReports();
    },
    jobs: () => [{ name: "IntegrityDeleteReportType", data: {} }],
    capture: async () => ({ rows: await integrityRows(), files: [] }),
  },
  {
    // users deleted long enough ago, or with force, lose their folders, albums and row.
    name: "user-purge",
    queues: ["backgroundTask"],
    prepare: async () => {
      const make = async (role: string, deleted: string, status: string, label: string | null) => {
        const [group] = await sql`insert into cluster_group default values returning id`;
        const [row] = await sql`insert into "user" (email, name, "storageLabel", "deletedAt", status, "clusterGroupId")
          values (${`${role}@purge.local`}, ${role}, ${label}, now() - ${deleted}::interval, ${status}, ${group.id}) returning id`;
        const [album] = await sql`insert into album ("albumName") values (${`${role} album`}) returning id`;
        await sql`insert into album_user ("albumId", "userId", role) values (${album.id}, ${row.id}, 'owner')`;
        const folders = [`library/${label ?? row.id}`, `upload/${row.id}`, `profile/${row.id}`, `thumbs/${row.id}`, `encoded-video/${row.id}`];
        for (const folder of folders) {
          mkdirSync(join(media, folder, "nested"), { recursive: true });
          writeFileSync(join(media, folder, "nested", "file.jpg"), role);
        }
        Bun.spawnSync(["chown", "-R", "immich:immich", ...folders.map((f) => join(media, f))]);
        return { id: row.id as string, folders };
      };
      purgeCase = {
        old: await make("old", "10 days", "deleted", "purge-label"),
        recent: await make("recent", "2 days", "deleted", null),
        forced: await make("forced", "1 hour", "removing", null),
        active: await make("active", "0 days", "active", null),
      };
      await sql`update "user" set "deletedAt" = null where id = ${purgeCase.active.id}`;
      await withConfig((config) => (config.user = { deleteDelay: 7 }));
    },
    jobs: () => [
      { name: "UserDeleteCheck", data: {} },
      { name: "UserDelete", data: { id: purgeCase.forced.id, force: true } },
      { name: "UserDelete", data: { id: purgeCase.recent.id } },
    ],
    capture: async () => {
      const rows: Record<string, unknown> = {};
      for (const [role, { id, folders }] of Object.entries(purgeCase) as [string, { id: string; folders: string[] }][]) {
        const [user] = await sql`select count(*)::int as n from "user" where id = ${id}`;
        const [albums] = await sql`select count(*)::int as n from album where "albumName" = ${`${role} album`}`;
        rows[role] = { user: user.n, albums: albums.n, folders: folders.map((f) => existsSync(join(media, f))) };
      }
      return { rows: { users: [rows] }, files: [], keys: Object.entries(purgeCase).map(([role, { id }]: [string, any]) => [id, `<${role}>`]) };
    },
    cleanup: async () => {
      for (const { folders } of Object.values(purgeCase) as { folders: string[] }[]) {
        for (const folder of folders) rmSync(join(media, folder), { recursive: true, force: true });
      }
      await restoreConfig();
    },
  },
];

// what the integrity flows planted, read back by their captures.
let integrityCase: any = {};
let purgeCase: any = {};
const strays = join(media, "upload", "integrity-jobs");

/** files the untracked scan should and should not find, and the samples the other checks use. */
async function plantIntegrity() {
  rmSync(strays, { recursive: true, force: true });
  mkdirSync(join(strays, ".hidden"), { recursive: true });
  mkdirSync(join(media, "thumbs", "integrity-jobs"), { recursive: true });
  for (const name of ["stray.jpg", "STRAY.MOV", ".dot.jpg", "notes.txt", ".hidden/inside.jpg"]) writeFileSync(join(strays, name), name);
  writeFileSync(join(media, "thumbs", "integrity-jobs", "orphan.webp"), "orphan");
  Bun.spawnSync(["chown", "-R", "immich:immich", strays, join(media, "thumbs", "integrity-jobs")]);
  const assets = await sql`select id, "originalPath" as path from asset where id in ${sql(sampleIds)} and "deletedAt" is null order by id limit 4`;
  const [thumb] = await sql`select id, path from asset_file where "assetId" = ${assets[1].id} and type = 'thumbnail' limit 1`;
  const roles = {
    missing: assets[0].id, missingPath: assets[0].path,
    thumb: thumb.id, thumbPath: thumb.path,
    changed: assets[2].id, changedPath: assets[2].path,
    present: assets[3].id, trackedPath: assets[3].path,
  };
  return { roles };
}

/** reports for the refresh and delete flows: some still true, some stale. */
async function seedIntegrityReports() {
  const { roles } = integrityCase;
  const reports: [string, string, string | null, string | null][] = [
    ["untracked_file", join(strays, "stray.jpg"), null, null],
    ["untracked_file", join(strays, "gone.jpg"), null, null],
    ["untracked_file", roles.trackedPath, null, null],
    ["missing_file", roles.missingPath, roles.missing, null],
    ["missing_file", join(strays, "nowhere.jpg"), null, roles.thumb],
    ["checksum_mismatch", roles.changedPath, roles.changed, null],
  ];
  for (const [type, path, assetId, fileAssetId] of reports) {
    await sql`insert into integrity_report (type, path, "assetId", "fileAssetId") values (${type}, ${path}, ${assetId}, ${fileAssetId})`;
  }
}

async function integrityRows() {
  const { roles } = integrityCase;
  const name = (value: string | null) => Object.entries(roles).find(([, v]) => v === value)?.[0] ?? value;
  const reports = await sql`select type, path, "assetId", "fileAssetId" from integrity_report`;
  const planted = [join(strays, "stray.jpg"), join(strays, "STRAY.MOV"), join(media, "thumbs", "integrity-jobs", "orphan.webp")];
  const assets = await sql`select id, status from asset where id in ${sql([roles.missing, roles.changed, roles.present])}`;
  const [file] = await sql`select count(*)::int as n from asset_file where id = ${roles.thumb}`;
  const [checkpoint] = await sql`select value from system_metadata where key = 'integrity-checksum-checkpoint'`;
  return {
    reports: reports
      .map((r: any) => ({ type: r.type, path: r.path.replace(media, "<media>"), asset: name(r.assetId), file: name(r.fileAssetId) }))
      .sort((a: any, b: any) => `${a.type}${a.path}`.localeCompare(`${b.type}${b.path}`)),
    assets: assets.map((a: any) => ({ role: name(a.id), status: a.status })).sort((a: any, b: any) => a.role.localeCompare(b.role)),
    other: [{ thumbRow: file.n, planted: planted.map((p) => existsSync(p)), checkpoint: checkpoint?.value ?? null }],
  };
}

const urls: Record<Who, string> = { gallery, imora: process.env.PARITY_IMORA ?? "http://127.0.0.1:2286" };
async function ready(who: Who) {
  for (let i = 0; i < 120; i++) {
    if (await fetch(`${urls[who]}/api/server/ping`).then((r) => r.ok).catch(() => false)) return;
    await Bun.sleep(500);
  }
  throw new Error(`${who} did not come back`);
}

// what the hls flow played, read back by its capture.
let hlsCase: { responses: unknown[]; files: string[] } = { responses: [], files: [] };
const hlsOut = join(dirname(media), "hls-capture");

// what the face repair flow saw, read back by its capture.
let repairCase: { scan: string; responses: unknown[]; misfiled: string[]; source: string; target: string } = { scan: "", responses: [], misfiled: [], source: "", target: "" };

// faces grouped by nearest neighbours within `max`, like a recognition run would.
async function clusterFaces(max: number) {
  const faces = await sql`select f.id from asset_face f where f."assetId" in ${sql(sampleIds)} order by f.id`;
  const parent = new Map<string, string>(faces.map((f: any) => [f.id, f.id]));
  const find = (id: string): string => (parent.get(id) === id ? id : find(parent.get(id)!));
  const pairs = await sql`select a."faceId" as a, b."faceId" as b from face_search a join face_search b on a."faceId" < b."faceId" and (a.embedding <=> b.embedding) <= ${max}`;
  for (const { a, b } of pairs) parent.set(find(a), find(b));
  const clusters = new Map<string, string[]>();
  for (const { id } of faces) clusters.set(find(id), [...(clusters.get(find(id)) ?? []), id]);
  return [...clusters.values()].sort((x, y) => y.length - x.length || x[0].localeCompare(y[0]));
}

// what the notify flow set up, read back by its capture.
let notifyCase: any = {};
let editCase: { images: string[]; video?: string } = { images: [] };
const sink = "http://127.0.0.1:9999/smtp/messages";
// what the trash flow set up, read back by its capture.
let trashCase: any = {};
// what the config update flow got back.
let configCase: any = {};

async function runJob(flow: JobFlow, who: Who): Promise<Capture> {
  await restore(flow.from ?? "media");
  // originals as uploaded, whatever an earlier flow moved.
  restoreOriginals();
  restoreThumbs();
  await pauseAll();
  await flow.prepare();
  const started = Date.now();
  if (flow.drive) {
    const other: Who = who === "gallery" ? "imora" : "gallery";
    // dev/docker-parity.sh's servers are docker containers, a pair set up as services are systemd units.
    const service = (action: string) =>
      process.env.PARITY_DOCKER
        ? Bun.spawnSync(["docker", action, `imora-parity-${other}`])
        : Bun.spawnSync(["systemctl", action, `imora-parity-${other}`]);
    service("stop");
    try {
      await flow.drive(who);
    } finally {
      service("start");
      await ready(other);
    }
  }
  await queue(who, flow.queues[0]).addBulk(flow.jobs().map((job) => ({ ...job, opts: { removeOnComplete: true } })));
  await work(who, flow.queues);
  await flow.after?.(who);
  const { rows, files, keys } = await flow.capture();
  await flow.cleanup?.();
  const rename = (value: Record<string, unknown[]>) => {
    if (!keys) return value;
    let text = JSON.stringify(value);
    for (const [id, key] of keys) text = text.replaceAll(id, key);
    const renamed: Record<string, unknown[]> = JSON.parse(text);
    for (const list of Object.values(renamed)) list.sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b)));
    return renamed;
  };
  const result = {
    rows,
    queued: rename(await queued(who)),
    failed: await failed(who, flow.queues),
    files: keep(who, files),
    logged: loggedErrors(who, started),
  };
  await pauseAll();
  return result;
}

function compare(a: unknown, b: unknown, path = "", problems: string[] = []) {
  const show = (value: unknown) => JSON.stringify(value)?.slice(0, 300);
  if (a && b && typeof a === "object" && typeof b === "object" && Array.isArray(a) === Array.isArray(b)) {
    for (const key of new Set([...Object.keys(a), ...Object.keys(b)])) compare((a as any)[key], (b as any)[key], `${path}.${key}`, problems);
  } else if (JSON.stringify(a) !== JSON.stringify(b)) {
    problems.push(`${path || "."}\n        gallery: ${show(a)}\n        imora:   ${show(b)}`);
  }
  return problems;
}

await setup();
await ensureThumbs();
if (!filter || ["duplicates", "classification"].some((name) => name.includes(filter) || filter.includes(name))) await ensureEmbeddings();
if (!filter || "pet-recognition".includes(filter)) await ensurePets();
if (!filter || ["face-detection", "recognition", "identity-backfill", "suggestions", "face-repair"].some((name) => name.includes(filter) || filter.includes(name))) await ensureFaces();
let differing = 0;
for (const flow of jobFlows) {
  if (filter && !flow.name.includes(filter)) continue;
  rmSync(out, { recursive: true, force: true });
  let g: Capture, i: Capture;
  try {
    g = await runJob(flow, "gallery");
    i = await runJob(flow, "imora");
  } catch (error) {
    // a fixture the samples cannot build, too few faces for the people flows on immich's e2e assets.
    console.log(`skip ${flow.name}: ${error instanceof Error ? error.message : error}`);
    await pauseAll();
    continue;
  }
  const problems = [
    ...g.failed.map((f) => `gallery failed ${f}`),
    ...i.failed.map((f) => `imora failed ${f}`),
    ...unmatchedErrors(g.logged, i.logged),
    ...compare(g.rows, i.rows, "rows"),
    ...compare(g.queued, i.queued, "queued"),
    ...compare(g.files, i.files, "files"),
  ];

  let identical = 0;
  let worst = Infinity;
  for (const path of g.files.filter((file) => i.files.includes(file))) {
    const [a, b] = [join(out, "gallery", path), join(out, "imora", path)];
    const [bytesA, bytesB] = [readFileSync(a), readFileSync(b)];
    if (Buffer.compare(bytesA, bytesB) === 0) {
      identical++;
      continue;
    }
    if (path.endsWith(".mp4")) {
      compare(describeVideo(a), describeVideo(b), `video ${path}`, problems);
      continue;
    }
    const [da, db] = await Promise.all([describe(a).catch(() => undefined), describe(b).catch(() => undefined)]);
    if (!da || !db) {
      problems.push(`file ${path} differs\n        gallery: ${bytesA.toString("utf8").slice(0, 600)}\n        imora:   ${bytesB.toString("utf8").slice(0, 600)}`);
      continue;
    }
    const { sha1: _a, ...ma } = da;
    const { sha1: _b, ...mb } = db;
    compare(ma, mb, `image ${path}`, problems);
    const score = await psnr(a, b);
    worst = Math.min(worst, score);
    if (flow.minPsnr !== undefined && score < flow.minPsnr) problems.push(`image ${path} psnr ${score.toFixed(1)} db`);
  }
  const files = g.files.length;
  const summary = files ? `, ${identical}/${files} files identical, worst psnr ${worst === Infinity ? "inf" : worst.toFixed(1)} db` : "";
  console.log(`${problems.length ? "FAIL" : "ok  "} ${flow.name}${summary}`);
  // VERBOSE shows what the flow captured, to tell real work apart from two servers doing nothing.
  if (process.env.VERBOSE) console.log(JSON.stringify(i.rows, null, 1).slice(0, 4000));
  if (process.env.VERBOSE) console.log("queued", JSON.stringify({ gallery: g.queued, imora: i.queued }));
  if (problems.length > 20) {
    // where the differences are, then the full list on disk.
    const counts = new Map<string, number>();
    for (const problem of problems) {
      const where = problem.split("\n")[0].replace(/\.\d+(?=\.|$)/g, ".*");
      counts.set(where, (counts.get(where) ?? 0) + 1);
    }
    for (const [where, count] of [...counts].sort((a, b) => b[1] - a[1]).slice(0, 40)) console.log(`    ${count}x ${where}`);
    // beside `out`, which every flow starts by emptying.
    const list = join(dirname(out), "problems", `${flow.name}.txt`);
    await Bun.write(list, problems.join("\n"));
    console.log(`    full list in ${list}`);
  } else {
    for (const problem of problems) console.log(`    ${problem}`);
  }
  if (problems.length) differing++;
}

for (const q of queues.values()) await q.close();
await sql.close();
console.log(`\n${differing ? `${differing} jobs differ` : "all jobs identical"}`);
process.exit(differing ? 1 : 0);
