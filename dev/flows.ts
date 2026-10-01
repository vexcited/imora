// replays auth flows against an isolated gallery and imora sharing one database,
// see dev/docker-parity.sh, and diffs every response and the rows they leave behind.
// each flow runs twice, first with gallery as `self` and imora as `other`, then
// swapped, so tokens minted by one server are always used on the other too.
// usage: dev/docker-parity.sh run [name filter]

import { RedisClient, SQL } from "bun";
import { chownSync, existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";

import { checkResponse } from "./contract";
import { seedAssets } from "./fixtures";

// the defaults are where gallery's container install kept them, dev/docker-parity.sh sets them.
// `dev/local-parity.sh` points them at two local imora builds instead, to check a rewrite against the
// build before it.
const servers = { gallery: process.env.PARITY_GALLERY ?? "http://127.0.0.1:2285", imora: process.env.PARITY_IMORA ?? "http://127.0.0.1:2286" };
const oidc = "http://127.0.0.1:9999";
const web = "https://parity.imora.local";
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

// imora runs no jobs, so gallery's queues stay paused and only its api is compared. the notification
// queue still runs, imora writes those rows itself.
// gallery's queues are in database 0, imora's in database 1, both under gallery's prefix.
const redises = (process.env.PARITY_REDIS ?? "redis://127.0.0.1:6380/0 redis://127.0.0.1:6380/1").split(" ").map((url) => new RedisClient(url));
const MEDIA = process.env.PARITY_MEDIA ?? "/opt/imora-parity/upload";
const QUEUES = [
  "thumbnailGeneration", "metadataExtraction", "videoConversion", "faceDetection", "facialRecognition",
  "smartSearch", "duplicateDetection", "backgroundTask", "peopleBackfill", "storageTemplateMigration", "migration",
  "search", "sidecar", "library", "backupDatabase", "ocr", "petDetection", "petRecognition", "workflow",
  "integrityCheck", "editor", "storageBackendMigration", "classification",
];
async function pauseQueues(clear = false) {
  // imora's workers run on their own redis database in this environment, flows compare the api alone.
  for (const redis of redises) {
    for (const name of QUEUES) {
      await redis.send("HSET", [`immich_bull:${name}:meta`, "paused", "1"]);
      // what a server queued into a paused queue is dropped, it would never run.
      await redis.send("DEL", [`immich_bull:${name}:paused`]);
      if (!clear) continue;
      // before a flow its job hashes go too, a leftover one would swallow a later job with the same fixed id
      // on one server only.
      const keys = ((await redis.send("KEYS", [`immich_bull:${name}:*`])) as string[]).filter((key) => !key.endsWith(":meta"));
      for (let i = 0; i < keys.length; i += 500) await redis.send("DEL", keys.slice(i, i + 500));
    }
    // a delayed album update of an earlier flow would land in this one on one server only.
    if (!clear) continue;
    const delayed = (await redis.send("ZRANGE", ["immich_bull:notifications:delayed", "0", "-1"])) as string[];
    for (const id of delayed) await redis.send("DEL", [`immich_bull:notifications:${id}`]);
    await redis.send("DEL", ["immich_bull:notifications:delayed"]);
  }
}

// a run only starts once the notification jobs of the previous one are done.
async function drainQueues(timeout = 60_000, clear = false) {
  await pauseQueues(clear);
  const start = Date.now();
  let quiet = 0;
  while (Date.now() - start < timeout) {
    let busy = 0;
    for (const redis of redises) {
      for (const key of (await redis.send("KEYS", ["immich_bull:*"])) as string[]) {
        if (/:(wait|active)$/.test(key)) busy += Number(await redis.send("LLEN", [key]));
        else if (/:prioritized$/.test(key)) busy += Number(await redis.send("ZCARD", [key]));
      }
    }
    // jobs queue follow up jobs, so the queues must stay empty for a moment.
    quiet = busy === 0 ? quiet + 1 : 0;
    if (quiet >= 4) return;
    await Bun.sleep(300);
  }
  console.log("    queues did not drain in time");
}

// normalization, so two runs of one flow compare equal when only random values differ.

const uuid = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi;
const isoDate = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/;
const jwt = /eyJ[\w-]+\.[\w-]+\.[\w-]+/g;
const random = /(?<![\w/+-])[A-Za-z0-9+/_-]{32,}={0,2}(?![\w/+-])/g;

// keeps how a timestamp is written, javascript `toISOString` or postgres json, not its value.
// gallery reports its release, imora its own 0.0.0: each server's version, and the release url built from it.
const ownVersion = (text: string) =>
  text
    .replace(/\{"major":(5,"minor":7|0,"minor":0),"patch":0,"prerelease":null\}/g, "<server version>")
    .replace(/https?:\/\/[^"\s]+\/releases\/tag\/v(5\.7\.0|0\.0\.0)/g, "<version url>")
    .replace(/"v(5\.7\.0|0\.0\.0)"/g, '"<server version>"');
const serverVersion = (value: Record<string, unknown>) =>
  Object.keys(value).join() === "major,minor,patch,prerelease" &&
  value.patch === 0 &&
  value.prerelease === null &&
  ((value.major === 5 && value.minor === 7) || (value.major === 0 && value.minor === 0));

const dateShape = (value: string) =>
  /\.\d{3}Z$/.test(value) ? "<date>" : value.endsWith("Z") ? "<date without ms>" : "<date with offset>";

class Normalizer {
  ids = new Map<string, string>();

  text(value: string) {
    return ownVersion(value)
      .replace(/^v(5\.7\.0|0\.0\.0)$/, "<server version>")
      .replace(jwt, "<jwt>")
      .replace(uuid, (id) => {
        const key = id.toLowerCase();
        if (!this.ids.has(key)) this.ids.set(key, `<id${this.ids.size + 1}>`);
        return this.ids.get(key)!;
      })
      // uploads are nested under two hex folders taken from their random name.
      .replace(/\/[0-9a-f]{2}\/[0-9a-f]{2}\/(?=<id)/g, "/xx/xx/")
      .replace(random, "<random>")
      .replace(/(?<![\d<])1[6-9]\d{11}(?!\d)/g, "<ms>");
  }

  value(value: unknown): unknown {
    if (value instanceof Date) return "<date>";
    if (typeof value === "string") return isoDate.test(value) ? dateShape(value) : this.text(value);
    if (Array.isArray(value)) return value.map((item) => this.value(item));
    if (value instanceof Uint8Array) return `<bytes ${value.length}>`;
    if (value && typeof value === "object" && serverVersion(value as Record<string, unknown>)) return "<server version>";
    if (value && typeof value === "object") {
      // a jwt's issue and expiry times are only the second each run happened.
      return Object.fromEntries(
        Object.entries(value).map(([key, item]) => [key, (key === "iat" || key === "exp") && typeof item === "number" ? "<seconds>" : this.value(item)]),
      );
    }
    return value;
  }
}

function withoutAuthUsersV2(value: any): any {
  if (typeof value === "string") return value.replace(/"AuthUsers?V2", ?|, ?"AuthUsers?V2"/g, "");
  if (Array.isArray(value)) return value.filter((item) => !/^AuthUsers?V2$/.test(item)).map(withoutAuthUsersV2);
  if (value && typeof value === "object") return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, withoutAuthUsersV2(v)]));
  return value;
}

// transcripts.

type Who = "gallery" | "imora";
type Entry = { label: string; value: unknown };

class Run {
  entries: Entry[] = [];
  failures: string[] = [];
  contract = new Set<string>();
  normalizer = new Normalizer();

  constructor(
    readonly self: Who,
    readonly other: Who,
  ) {}

  listeners: Listener[] = [];

  record(label: string, value: unknown) {
    this.entries.push({ label: this.normalizer.text(label), value: this.normalizer.value(value) });
  }
}

const HEADERS = ["content-type", "location", "cache-control", "content-disposition", "etag", "content-range", "vary", "content-encoding"];

// the entries of a zip from its central directory, archive bytes carry timestamps.
function zipEntries(bytes: Uint8Array) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let end = bytes.length - 22;
  while (end >= 0 && view.getUint32(end, true) !== 0x06054b50) end--;
  if (end < 0) return { zip: "unreadable", length: bytes.length };
  const count = view.getUint16(end + 10, true);
  let offset = view.getUint32(end + 16, true);
  const entries = [];
  for (let i = 0; i < count; i++) {
    const nameLength = view.getUint16(offset + 28, true);
    const extraLength = view.getUint16(offset + 30, true);
    const commentLength = view.getUint16(offset + 32, true);
    const name = new TextDecoder().decode(bytes.subarray(offset + 46, offset + 46 + nameLength));
    entries.push({ name, crc: view.getUint32(offset + 16, true), size: view.getUint32(offset + 24, true), method: view.getUint16(offset + 10, true) });
    offset += 46 + nameLength + extraLength + commentLength;
  }
  return { zip: entries };
}

type Response = { status: number; data: any; text: string; headers: Headers };

class Client {
  cookies = new Map<string, string>();
  headers: Record<string, string> = {};

  constructor(
    readonly run: Run,
    readonly role: "self" | "other",
  ) {}

  get server() {
    return this.run[this.role];
  }

  // a client for the other server that shares this client's credentials.
  swap() {
    const client = new Client(this.run, this.role === "self" ? "other" : "self");
    client.cookies = new Map(this.cookies);
    client.headers = { ...this.headers };
    return client;
  }

  bearer(token: string) {
    this.headers.authorization = `Bearer ${token}`;
    return this;
  }

  apiKey(secret: string) {
    this.headers["x-api-key"] = secret;
    return this;
  }

  async call(method: string, path: string, body?: unknown, extra: Record<string, string> = {}): Promise<Response> {
    const headers: Record<string, string> = { "user-agent": "imora-parity", ...this.headers, ...extra };
    if (this.cookies.size && !headers.cookie) headers.cookie = [...this.cookies].map(([k, v]) => `${k}=${v}`).join("; ");
    let payload: BodyInit | undefined;
    if (body instanceof FormData || body instanceof Uint8Array) payload = body;
    else if (body !== undefined) {
      headers["content-type"] ??= "application/json";
      payload = typeof body === "string" ? body : JSON.stringify(body);
    }

    const response = await fetch(`${servers[this.server]}/api${path}`, { method, headers, body: payload, redirect: "manual" });
    const setCookies = response.headers.getSetCookie();
    for (const cookie of setCookies) {
      const [pair] = cookie.split(";");
      const [key, value] = pair.split(/=(.*)/s);
      if (value && !/Max-Age=0|1970/.test(cookie)) this.cookies.set(key, value);
      else this.cookies.delete(key);
    }

    const bytes = new Uint8Array(await response.arrayBuffer());
    const text = new TextDecoder().decode(bytes);
    let data: any = text;
    try {
      data = JSON.parse(text);
    } catch {}
    // the sync stream is json lines, each parsed so its dates and ids normalize like any body.
    if (/jsonlines/.test(response.headers.get("content-type") ?? "")) {
      try {
        data = text.split("\n").filter(Boolean).map((line) => JSON.parse(line));
      } catch {}
    }

    const violation = checkResponse(method, path, response.status, text);
    if (violation) this.run.contract.add(`${this.server}: ${violation}`);
    // imora also accepts immich 3.3's `AuthUsersV2` sync type, which gallery's lists and messages leave out.
    const features = /AuthUsers?V2/.test(text);
    if (features) data = withoutAuthUsersV2(data);

    const isText = /json|text|html/.test(response.headers.get("content-type") ?? "");
    this.run.record(`${this.role} ${method} ${path}`, {
      status: response.status,
      body: isText
        ? // random search picks with `random()`, only how many came back compares.
          /^\/search\/random/.test(path) && Array.isArray(data)
          ? `<${data.length} random assets>`
          : // random memory order, the same memories compare as a set.
            /^\/memories\?.*order=random/.test(path) && Array.isArray(data)
            ? [...data].sort((a, b) => (a.id < b.id ? -1 : 1))
            : // duplicate groups come back in no particular order.
              /^\/duplicates$/.test(path) && Array.isArray(data)
              ? [...data].sort((a, b) => (a.duplicateId < b.duplicateId ? -1 : 1))
              : // filtered map markers come back in no particular order.
              /^\/gallery\/map\/markers/.test(path) && Array.isArray(data)
              ? [...data].sort((a, b) => (a.id < b.id ? -1 : 1))
              : data
        : bytes[0] === 0x50 && bytes[1] === 0x4b
          ? zipEntries(bytes)
          : // face crops are encoded on request, libvips and imora do not produce the same bytes.
            /\/faces\/[^/]+\/thumbnail/.test(path)
            ? describeImage(bytes)
            : `<${bytes.length} bytes ${Bun.hash(bytes).toString(16)}>`,
      headers: Object.fromEntries(
        HEADERS.map((name) => [name, response.headers.get(name)]).filter(([name, value]) => value !== null && name !== "etag"),
      ),
      // etags hash the raw body, so they only compare when nothing in it is random.
      ...(response.headers.get("etag") && !features
        ? {
            etag: response.headers.get("etag")!.startsWith("W/")
              ? // express' file etags are the size and the modification time of the file.
                response.headers.get("etag")!.replace(/-[0-9a-f]+"$/, '-<mtime>"')
              : new Normalizer().text(text) === text && !/\d{4}-\d{2}-\d{2}T|"iat":/.test(text)
                ? response.headers.get("etag")
                : "<etag>",
          }
        : {}),
      cookies: setCookies.map((cookie) => {
        const [pair, ...rest] = cookie.replace(/Expires=[^;]+/, "Expires=<date>").split(";");
        const [key, value] = pair.split(/=(.*)/s);
        return [`${key}=${decodeURIComponent(value ?? "")}`, ...rest].join(";");
      }),
    });

    return { status: response.status, data, text, headers: response.headers };
  }

  get = (path: string, extra?: Record<string, string>) => this.call("GET", path, undefined, extra);
  post = (path: string, body: unknown = {}, extra?: Record<string, string>) => this.call("POST", path, body, extra);
  put = (path: string, body: unknown = {}, extra?: Record<string, string>) => this.call("PUT", path, body, extra);
  patch = (path: string, body: unknown = {}) => this.call("PATCH", path, body);
  delete = (path: string, body?: unknown) => this.call("DELETE", path, body);
}

// a raw websocket on one server, with a client's credentials, recording the socket.io frames it
// gets. both servers sit in one redis cluster, so each sees events sent by either.
class Listener {
  frames: unknown[] = [];
  closed = "";
  ws: WebSocket;

  constructor(
    readonly run: Run,
    readonly role: "self" | "other",
    headers: Record<string, string>,
  ) {
    const url = `${servers[run[role]].replace(/^http/, "ws")}/api/socket.io/?EIO=4&transport=websocket`;
    this.ws = new WebSocket(url, { headers } as never);
    this.ws.onmessage = (event) => {
      const text = String(event.data).replace(/"sid":"[A-Za-z0-9_-]{20}"/g, '"sid":"<sid>"');
      if (text === "2") return this.ws.send("3");
      const match = /^(\d+)(.*)$/s.exec(text);
      let data: unknown = match?.[2];
      try {
        data = JSON.parse(match![2]);
      } catch {}
      this.frames.push(match?.[2] ? [match[1], data] : [text]);
    };
    this.ws.onclose = (event) => (this.closed = `closed ${event.code}`);
    run.listeners.push(this);
  }

  send(text: string) {
    if (this.ws.readyState === WebSocket.OPEN) this.ws.send(text);
  }

  opened() {
    return new Promise<void>((resolve) => {
      if (this.ws.readyState === WebSocket.OPEN) return resolve();
      this.ws.addEventListener("open", () => resolve(), { once: true });
      this.ws.addEventListener("close", () => resolve(), { once: true });
    });
  }

  // waits until no frame arrived for a moment, then records and clears what came in.
  async take(label: string, max = 3000) {
    const start = Date.now();
    let seen = -1;
    let quiet = 0;
    while (Date.now() - start < max && quiet < 4) {
      quiet = this.frames.length === seen ? quiet + 1 : 0;
      seen = this.frames.length;
      await Bun.sleep(150);
    }
    this.run.record(`${this.role} socket ${label}`, { frames: this.frames.splice(0), closed: this.closed });
  }
}

// fixtures. the first run bootstraps the database through gallery and saves
// snapshots of every table, every flow then starts from one of them.

const snapshotSchema = (name: string) => `parity_${name}`;

async function tables() {
  const rows = await sql`
    select table_name from information_schema.tables
    where table_schema = 'public' and table_type = 'BASE TABLE'
      and table_name !~ '^(kysely_|geodata|naturalearth)'
    order by table_name`;
  return rows.map((row: { table_name: string }) => row.table_name as string);
}

async function snapshot(name: string) {
  const schema = snapshotSchema(name);
  await sql.unsafe(`drop schema if exists ${schema} cascade; create schema ${schema}`);
  for (const table of await tables()) {
    await sql.unsafe(`create table ${schema}."${table}" as select * from public."${table}"`);
  }
}

async function restore(name: string) {
  const schema = snapshotSchema(name);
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
  // plans follow the statistics, left to autovacuum they differ between runs and so do the rows
  // gallery's unordered queries pick. every table here is small enough to be read whole.
  await sql.unsafe(`analyze ${all.map((t) => `public."${t}"`).join(", ")}`);
}

type Fixture = { adminKey: string; config: any; ids: Record<string, string> };
let fixture: Fixture;

async function admin(method: string, path: string, body?: unknown) {
  const response = await fetch(`${servers.gallery}/api${path}`, {
    method,
    headers: { "x-api-key": fixture.adminKey, "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  if (!response.ok) throw new Error(`fixture ${method} ${path}: ${response.status} ${text}`);
  return text ? JSON.parse(text) : undefined;
}

const png = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  "base64",
);

async function bootstrap() {
  const [{ exists }] = await sql`select exists (select 1 from pg_namespace where nspname = 'parity_base')`;
  if (exists) {
    const [{ value }] = await sql`select value from parity_base.parity_fixture`;
    fixture = value;
    return;
  }
  console.log("bootstrapping fixtures through gallery...");

  const call = async (method: string, path: string, body?: unknown, headers: Record<string, string> = {}) => {
    const response = await fetch(`${servers.gallery}/api${path}`, {
      method,
      headers: body instanceof FormData ? headers : { "content-type": "application/json", ...headers },
      body: body instanceof FormData ? body : body === undefined ? undefined : JSON.stringify(body),
    });
    const text = await response.text();
    if (!response.ok) throw new Error(`bootstrap ${method} ${path}: ${response.status} ${text}`);
    return text ? JSON.parse(text) : undefined;
  };

  await snapshot("empty");
  await call("POST", "/auth/admin-sign-up", { email: "admin@imora.local", password: "password", name: "Admin" });
  const { accessToken } = await call("POST", "/auth/login", { email: "admin@imora.local", password: "password" });
  const auth = { authorization: `Bearer ${accessToken}` };
  const { secret } = await call("POST", "/api-keys", { name: "parity fixture", permissions: ["all"] }, auth);
  fixture = { adminKey: secret, config: undefined, ids: {} };

  const config = await admin("GET", "/system-config");
  config.passwordLogin.enabled = true;
  config.server.externalDomain = "";
  Object.assign(config.oauth, {
    enabled: true,
    issuerUrl: `${oidc}/.well-known/openid-configuration`,
    clientId: "imora-dev",
    clientSecret: "imora-dev-secret",
    buttonText: "Login with Mock OIDC",
    autoRegister: true,
    autoLaunch: false,
    allowInsecureRequests: true,
  });
  fixture.config = await admin("PUT", "/system-config", config);

  const user = await admin("POST", "/admin/users", { email: "user@imora.local", password: "password", name: "User", shouldChangePassword: false });
  const fresh = await admin("POST", "/admin/users", { email: "fresh@imora.local", password: "password", name: "Fresh" });
  const me = await admin("GET", "/users/me");
  fixture.ids = { admin: me.id, user: user.id, fresh: fresh.id };

  const form = new FormData();
  form.append("file", new File([png], "avatar.png", { type: "image/png" }));
  await call("POST", "/users/profile-image", form, auth);

  const album = await admin("POST", "/albums", { albumName: "parity" });
  const open = await admin("POST", "/shared-links", { type: "ALBUM", albumId: album.id, slug: "parity-open" });
  const locked = await admin("POST", "/shared-links", { type: "ALBUM", albumId: album.id, slug: "parity-locked", password: "secret" });
  const expired = await admin("POST", "/shared-links", {
    type: "ALBUM",
    albumId: album.id,
    slug: "parity-expired",
    expiresAt: new Date(Date.now() + 3_600_000).toISOString(),
  });
  await sql`update shared_link set "expiresAt" = now() - interval '1 day' where id = ${expired.id}`;
  Object.assign(fixture.ids, { album: album.id, openLink: open.key, lockedLink: locked.key, expiredLink: expired.key });

  const seeded = await seedAssets(sql, { owners: [me.id, user.id], mediaDir: `${MEDIA}/fixtures`, count: 600 });
  // gallery's workers write sidecars next to originals, as the immich user.
  if (process.getuid?.() === 0) Bun.spawnSync(["chown", "-R", "immich:immich", `${MEDIA}/fixtures`]);
  Object.assign(fixture.ids, {
    fixtureAlbum: seeded.albumId,
    parentTag: seeded.tagIds[0],
    childTag: seeded.tagIds[1],
    personA: seeded.personIds[0],
    personB: seeded.personIds[1],
  });

  await sql`delete from session`;
  await snapshot("base");
  await sql`create table parity_base.parity_fixture (value jsonb)`;
  await sql`insert into parity_base.parity_fixture values (${fixture})`;
  // gallery caches the config it last saved, so every snapshot carries that one.
  await sql`delete from parity_empty.system_metadata where key = 'system-config'`;
  await sql`insert into parity_empty.system_metadata select * from parity_base.system_metadata where key = 'system-config'`;
}

// format and size of an encoded image, gallery's libvips output is not reproducible byte for byte.
function describeImage(bytes: Uint8Array) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const tag = (offset: number) => new TextDecoder().decode(bytes.subarray(offset, offset + 4));
  if (tag(0) === "RIFF" && tag(8) === "WEBP") {
    const chunk = tag(12);
    if (chunk === "VP8X") return { format: "webp", width: (view.getUint32(24, true) & 0xffffff) + 1, height: (view.getUint32(27, true) & 0xffffff) + 1 };
    if (chunk === "VP8 ") return { format: "webp", width: view.getUint16(26, true) & 0x3fff, height: view.getUint16(28, true) & 0x3fff };
    if (chunk === "VP8L") {
      const bits = view.getUint32(21, true);
      return { format: "webp", width: (bits & 0x3fff) + 1, height: ((bits >> 14) & 0x3fff) + 1 };
    }
  }
  if (bytes[0] === 0xff && bytes[1] === 0xd8) {
    // the first start of frame marker carries the size.
    for (let offset = 2; offset + 9 < bytes.length; ) {
      const marker = bytes[offset + 1];
      const length = view.getUint16(offset + 2);
      if (marker >= 0xc0 && marker <= 0xc3) return { format: "jpeg", width: view.getUint16(offset + 7), height: view.getUint16(offset + 5) };
      offset += 2 + length;
    }
    return { format: "jpeg" };
  }
  return { format: "unknown", length: bytes.length };
}

// flows.

type Ctx = {
  run: Run;
  client: (role?: "self" | "other") => Client;
  login: (email: string, password?: string, role?: "self" | "other", headers?: Record<string, string>) => Promise<Client>;
  oauth: (hint: string, client?: Client, redirectUri?: string, role?: "self" | "other") => Promise<{ client: Client; callbackUrl: string; response: Response }>;
  authorize: (client: Client, redirectUri?: string, body?: Record<string, unknown>) => Promise<string>;
  config: (patch: (config: any) => void) => Promise<void>;
  db: (label: string, query: Promise<unknown>) => Promise<void>;
  expect: (label: string, condition: unknown, detail?: unknown) => void;
  // a connected socket on `role` with the client's credentials, its connect frames recorded.
  listen: (client: Client | Record<string, string>, role?: "self" | "other", label?: string) => Promise<Listener>;
  ids: Record<string, string>;
};

type Flow = { name: string; from?: "base" | "empty"; body: (ctx: Ctx) => Promise<void> };
const flows: Flow[] = [];
const flow = (name: string, body: Flow["body"], from: Flow["from"] = "base") => flows.push({ name, body, from });

const users = { admin: "admin@imora.local", user: "user@imora.local", fresh: "fresh@imora.local" };
const sessionRows = () =>
  sql`select "deviceType", "deviceOS", "appVersion", "expiresAt", "pinExpiresAt", "isPendingSyncReset", "oauthSid", "parentId", "userId"
      from session order by "createdAt", "deviceType"`;

flow("admin sign up", async ({ client, expect }) => {
  const self = client();
  await self.get("/server/config");
  await self.get("/server/features");
  await self.post("/auth/admin-sign-up", { email: "nope", password: 1 });
  await self.post("/auth/admin-sign-up", { email: "Root@Imora.Local", password: "password" });
  const created = await self.post("/auth/admin-sign-up", { email: "Root@Imora.Local", password: "password", name: "Root" });
  expect("sign up succeeds", created.status === 201, created.data);
  await client("other").post("/auth/admin-sign-up", { email: "other@imora.local", password: "password", name: "Other" });
  await client("other").get("/server/config");
  const other = client("other");
  await other.post("/auth/login", { email: "root@imora.local", password: "password" });
  await other.get("/users/me");
  await other.get("/auth/status");
}, "empty");

flow("password login", async ({ client, login, expect, db }) => {
  const self = client();
  await self.post("/auth/login", { email: users.admin, password: "wrong" });
  await self.post("/auth/login", { email: "missing@imora.local", password: "password" });
  await self.post("/auth/login", { email: "ADMIN@imora.local", password: "password" });
  await self.post("/auth/login", { email: users.fresh, password: "password" });
  const admin = await login(users.admin);
  const token = admin.cookies.get("immich_access_token")!;
  expect("login sets the access cookie", token);

  const other = admin.swap();
  const me = await other.get("/users/me");
  expect("a token from self works on other", me.status === 200, me.data);
  await other.post("/auth/validateToken");
  await client("other").get("/users/me", { authorization: `Bearer ${token}` });
  await client("other").get("/users/me", { "x-immich-user-token": token });
  await client("other").get(`/users/me?sessionKey=${token}`);
  await client("other").get("/users/me", { cookie: `immich_access_token=${token}; immich_auth_type=password` });
  await client("other").get("/users/me", { cookie: `immich_access_token=${token}`, authorization: "Bearer nope" });
  await client("other").get("/users/me", { authorization: `Bearer ${token}`, "x-api-key": "nope" });
  await client("other").get("/users/me", { authorization: `Basic ${token}` });
  await db("sessions", sessionRows());
});

flow("login device details", async ({ login, client, db }) => {
  const agents = [
    ["Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36", {}],
    ["Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:143.0) Gecko/20100101 Firefox/143.0", {}],
    ["Mozilla/5.0 (iPhone; CPU iPhone OS 18_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.6 Mobile/15E148 Safari/604.1", {}],
    ["Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0", {}],
    ["Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36", {}],
    ["Immich_Android_1.142.0", { devicemodel: "Pixel 9", devicetype: "Android" }],
    ["Immich_iOS_1.142.0", { devicemodel: "iPhone17,1", devicetype: "iOS" }],
    ["Dart/3.9 (dart:io)", { devicemodel: "iPhone17,1", devicetype: "iOS" }],
    ["curl/8.14.1", {}],
    ["", {}],
  ] as const;
  for (const [agent, headers] of agents) {
    await login(users.user, "password", "self", { "user-agent": agent, ...headers });
  }
  const other = await login(users.user, "password", "other");
  await other.get("/sessions");
  await db("sessions", sessionRows());
  await client().post("/auth/login", { email: users.user, password: "password" }, { "user-agent": "Immich_Android_1.142.0" });
});

flow("password login disabled", async ({ config, client, login }) => {
  const session = await login(users.admin);
  await config((c) => (c.passwordLogin.enabled = false));
  await client().post("/auth/login", { email: users.admin, password: "password" });
  await client("other").post("/auth/login", { email: users.admin, password: "wrong" });
  await client().get("/server/features");
  await session.swap().get("/users/me");
  await session.swap().post("/auth/change-password", { password: "password", newPassword: "password2" });
});

flow("logout", async ({ login, client, expect, db }) => {
  const a = await login(users.admin);
  const b = await login(users.admin, "password", "other");
  const out = await a.post("/auth/logout");
  expect("logout succeeds", out.status === 200, out.data);
  await a.swap().get("/users/me");
  await client().post("/auth/logout");
  await b.swap().post("/auth/logout", undefined);
  await b.get("/users/me");
  const c = await login(users.user);
  await client("other").post("/auth/logout", {}, { authorization: `Bearer ${c.cookies.get("immich_access_token")}` });
  await db("sessions", sessionRows());
});

flow("validate token and status", async ({ login, client }) => {
  const self = await login(users.user);
  await self.post("/auth/validateToken");
  await self.swap().get("/auth/status");
  await client().get("/auth/status");
  await client().post("/auth/validateToken", {}, { cookie: "immich_access_token=nope" });
});

flow("change password", async ({ login, client, expect, db }) => {
  const self = await login(users.user);
  const elsewhere = await login(users.user, "password", "other");
  await login(users.admin);
  await self.post("/auth/change-password", { password: "password", newPassword: "short" });
  await self.post("/auth/change-password", { password: "wrong", newPassword: "password2" });
  const changed = await self.post("/auth/change-password", { password: "password", newPassword: "password2" });
  expect("change password succeeds", changed.status === 200, changed.data);
  await elsewhere.get("/users/me");
  await self.swap().get("/users/me");
  await client("other").post("/auth/login", { email: users.user, password: "password" });
  const again = await login(users.user, "password2", "other");
  await again.swap().post("/auth/change-password", { password: "password2", newPassword: "password3", invalidateSessions: false });
  await db("sessions", sessionRows());
  await db("user", sql`select "shouldChangePassword", "updatedAt" > "createdAt" as updated from "user" where email = ${users.user}`);
  const fresh = await login(users.fresh);
  await fresh.swap().post("/auth/change-password", { password: "password", newPassword: "password2" });
  await fresh.get("/users/me");
});

flow("pin code", async ({ login, expect, db }) => {
  const self = await login(users.user);
  const other = self.swap();
  await self.get("/auth/status");
  await self.post("/auth/pin-code", { pinCode: "12345" });
  const setup = await self.post("/auth/pin-code", { pinCode: "123456" });
  expect("pin setup succeeds", setup.status < 300, setup.data);
  await other.post("/auth/pin-code", { pinCode: "654321" });
  await other.get("/auth/status");
  await other.post("/auth/session/unlock", { pinCode: "000000" });
  await other.post("/auth/session/unlock", { password: "password" });
  await other.post("/auth/session/unlock", {});
  const unlocked = await self.post("/auth/session/unlock", { pinCode: "123456" });
  expect("unlock succeeds", unlocked.status < 300, unlocked.data);
  await other.get("/auth/status");
  await db("sessions", sessionRows());
  await other.post("/auth/session/lock");
  await self.get("/auth/status");
  await self.put("/auth/pin-code", { pinCode: "000000", newPinCode: "111111" });
  await self.put("/auth/pin-code", { password: "wrong", newPinCode: "111111" });
  await other.put("/auth/pin-code", { pinCode: "123456", newPinCode: "111111" });
  await self.put("/auth/pin-code", { password: "password", newPinCode: "222222" });
  await self.put("/auth/pin-code", { newPinCode: "222222" });
  await other.post("/auth/session/unlock", { pinCode: "222222" });
  await self.delete("/auth/pin-code", { pinCode: "000000" });
  await self.delete("/auth/pin-code", {});
  await other.delete("/auth/pin-code", { pinCode: "222222" });
  await self.get("/auth/status");
  await self.delete("/auth/pin-code", { password: "password" });
  await other.post("/auth/pin-code", { pinCode: "333333" });
  await self.delete("/auth/pin-code", { password: "password" });
  await db("sessions", sessionRows());
  await db("user", sql`select "pinCode" is not null as "hasPin" from "user" where email = ${users.user}`);
});

flow("pin code with api keys", async ({ login, client }) => {
  const self = await login(users.user);
  const { data } = await self.post("/api-keys", { name: "pin", permissions: ["all"] });
  await self.post("/auth/pin-code", { pinCode: "123456" });
  const key = client("other").apiKey(data.secret);
  await key.get("/auth/status");
  await key.post("/auth/session/unlock", { pinCode: "123456" });
  await key.post("/auth/session/lock");
  await key.put("/auth/pin-code", { pinCode: "123456", newPinCode: "654321" });
  await key.swap().delete("/auth/pin-code", { pinCode: "654321" });
});

flow("sessions", async ({ login, client, expect, db, ids }) => {
  const self = await login(users.user, "password", "self", { "user-agent": "Immich_iOS_1.142.0", devicemodel: "iPhone", devicetype: "iOS" });
  const other = await login(users.user, "password", "other");
  await login(users.admin);
  const list = await self.get("/sessions");
  expect("sessions list", list.status === 200 && list.data.length === 2, list.data);
  await other.get("/sessions");
  const otherId = list.data.find((s: any) => !s.current)?.id;

  await self.put(`/sessions/${otherId}`, { isPendingSyncReset: true });
  await other.swap().put(`/sessions/${otherId}`, { isPendingSyncReset: false });
  await self.put("/sessions/nope", {});

  const child = await self.post("/sessions", { duration: 60, deviceType: "Cast", deviceOS: "Chromecast" });
  expect("child session", child.status === 201, child.data);
  await self.post("/sessions", {});
  const cast = client("other").bearer(child.data.token);
  await cast.get("/users/me");
  await cast.get("/sessions");
  await cast.post("/sessions", { duration: 5 });
  await db("sessions", sessionRows());

  await self.swap().delete(`/sessions/${ids.admin}`);
  await self.swap().delete(`/sessions/${otherId}`);
  await other.get("/users/me");
  await self.get("/sessions");
  await self.swap().delete("/sessions");
  await self.get("/sessions");
  await cast.get("/users/me");

  const expiring = await self.post("/sessions", { duration: 1 });
  await sql`update session set "expiresAt" = now() - interval '1 minute' where "expiresAt" is not null`;
  await client("other").bearer(expiring.data.token).get("/users/me");
  await client("self").bearer(expiring.data.token).get("/auth/status");

  const locked = await login(users.user, "password", "other");
  const lockedList = await locked.get("/sessions");
  const lockedId = lockedList.data.find((s: any) => s.current)?.id;
  await self.post("/auth/pin-code", { pinCode: "123456" });
  await locked.post("/auth/session/unlock", { pinCode: "123456" });
  await self.swap().post(`/sessions/${lockedId}/lock`);
  await self.post(`/sessions/${ids.admin}/lock`);
  await locked.get("/auth/status");
  await db("sessions", sessionRows());
});

flow("api keys", async ({ login, client, expect, db, ids }) => {
  const self = await login(users.user);
  await self.get("/api-keys");
  await self.get("/api-keys/me");
  const created = await self.post("/api-keys", { name: "everything", permissions: ["all"] });
  expect("api key created", created.status === 201, created.data);
  const limited = await self.swap().post("/api-keys", { permissions: ["apiKey.read", "session.read"] });
  await self.post("/api-keys", { name: "dupe", permissions: ["asset.read", "asset.read"] });
  await db("keys", sql`select name, permissions, "userId" from api_key order by "createdAt"`);

  const key = client("other").apiKey(created.data.secret);
  await key.get("/users/me");
  await key.get("/api-keys/me");
  await client().get(`/users/me?apiKey=${created.data.secret}`);
  await client("other").get("/users/me", { "x-api-key": created.data.secret, authorization: "Bearer nope" });
  await key.post("/auth/validateToken");
  await key.post("/auth/logout");
  await key.get("/sessions");
  await key.post("/sessions", { duration: 60 });

  const small = client().apiKey(limited.data.secret);
  await small.get("/api-keys/me");
  await small.swap().get("/api-keys");
  await small.get("/users/me");
  await small.swap().get("/sessions");
  await small.delete(`/api-keys/${created.data.id}`);
  await small.post("/api-keys", { permissions: ["all"] });
  await small.post("/api-keys", { permissions: ["apiKey.read"] });
  await small.swap().post("/auth/change-password", { password: "password", newPassword: "password2" });
  await small.get("/auth/status");
  await small.get(`/users/${ids.admin}/profile-image`);

  await self.get(`/api-keys/${created.data.id}`);
  await self.swap().get(`/api-keys/${ids.admin}`);
  await client().apiKey(fixture.adminKey).swap().get(`/api-keys/${created.data.id}`);
  await self.put(`/api-keys/${created.data.id}`, { name: "renamed" });
  await self.swap().put(`/api-keys/${limited.data.id}`, { permissions: ["all"] });
  await small.swap().put(`/api-keys/${limited.data.id}`, { name: "self rename" });
  await self.put(`/api-keys/${created.data.id}`, {});
  await self.get("/api-keys");

  const rotated = await self.post(`/api-keys/${created.data.id}/rotate`);
  await client("other").apiKey(created.data.secret).get("/users/me");
  if (rotated.data?.secret) await client("other").apiKey(rotated.data.secret).get("/api-keys/me");
  await self.swap().delete(`/api-keys/${created.data.id}`);
  await self.delete(`/api-keys/${created.data.id}`);
  await client().apiKey(rotated.data?.secret ?? "gone").get("/users/me");
  await db("keys", sql`select name, permissions from api_key order by "createdAt"`);
});

flow("profile image", async ({ login, client, ids }) => {
  const self = await login(users.user);
  await self.get(`/users/${ids.admin}/profile-image`);
  await self.swap().get(`/users/${ids.admin}/profile-image`);
  const etag = (await self.get(`/users/${ids.admin}/profile-image`)).headers.get("etag")!;
  await self.swap().get(`/users/${ids.admin}/profile-image`, { "if-none-match": etag });
  await self.get(`/users/${ids.user}/profile-image`);
  await self.get("/users/00000000-0000-4000-8000-000000000000/profile-image");
  await client("other").get(`/users/${ids.admin}/profile-image`);
  await self.get("/users/me");
});

flow("deleted user", async ({ login, client }) => {
  const self = await login(users.user);
  const { data } = await self.post("/api-keys", { permissions: ["all"] });
  await sql`update "user" set "deletedAt" = now() where email = ${users.user}`;
  await self.swap().get("/users/me");
  await client("other").apiKey(data.secret).get("/users/me");
  await client().post("/auth/login", { email: users.user, password: "password" });
});

flow("share keys", async ({ client, ids }) => {
  const paths = ["/users/me", "/server/ping", "/auth/status", "/server/config"];
  for (const path of paths) {
    await client().get(`${path}?key=${ids.openLink}`);
    await client("other").get(path, { "x-immich-share-key": ids.openLink });
  }
  await client().get("/users/me?slug=parity-open");
  await client().get("/users/me?key=nope");
  await client().get("/users/me?slug=parity-locked");
  await client("other").get(`/users/me?key=${ids.lockedLink}`);
  await client("other").get(`/users/me?key=${ids.expiredLink}`);
  await client("other").get("/users/me?slug=parity-expired");
  await client().get("/users/me", { "x-immich-share-slug": "parity-open" });
  await client().get("/users/me", { cookie: `immich_shared_link_token=nope`, "x-immich-share-key": ids.lockedLink });
});

flow("oauth login", async ({ oauth, client, expect, db, ids }) => {
  const { client: self, response } = await oauth("admin");
  expect("oauth login succeeds", response.status === 201, response.data);
  await db("sessions", sessionRows());
  await db("user", sql`select "oauthId" from "user" where id = ${ids.admin}`);
  const other = self.swap();
  await other.get("/users/me");
  await other.get("/auth/status");
  const out = await other.post("/auth/logout");
  expect("oauth logout redirects to the provider", String(out.data?.redirectUri).startsWith(oidc), out.data);
  await self.get("/users/me");

  // mobile flow, the state and verifier are sent in the body.
  const mobile = client();
  const url = new URL((await mobile.post("/oauth/authorize", { redirectUri: "app.immich:///oauth-callback", state: "s".repeat(10), codeChallenge: "c".repeat(43) })).data.url);
  url.searchParams.set("login_hint", "user");
  const redirect = await fetch(url, { redirect: "manual" });
  await mobile.swap().post("/oauth/callback", { url: redirect.headers.get("location"), state: "s".repeat(10), codeVerifier: "wrong" });
});

flow("oauth pkce", async ({ authorize, client }) => {
  const self = client();
  const url = await authorize(self, `${web}/auth/login`, { state: "abc", codeChallenge: "LQ4mjO2bHfM0fqgwOcIW8m9jj5QnPMzC7bsmM5YjZhg" });
  const redirect = await fetch(url, { redirect: "manual" });
  await client("other").post("/oauth/callback", { url: redirect.headers.get("location"), state: "abc", codeVerifier: "a".repeat(43) });
});

flow("oauth auto register", async ({ run, oauth, config, expect, db }) => {
  const { client: self, response } = await oauth("new");
  expect("auto register succeeds", response.status === 201, response.data);
  await self.swap().get("/users/me");
  await db("user", sql`select email, name, "oauthId", "isAdmin", "shouldChangePassword", "storageLabel", "quotaSizeInBytes", "profileImagePath", password = '' as "noPassword" from "user" where email = 'new@imora.local'`);
  const id = response.data.userId;
  for (const server of Object.values(servers)) {
    const image = await fetch(`${server}/api/users/${id}/profile-image`, { headers: { authorization: `Bearer ${response.data.accessToken}` } });
    run.record("profile image", { status: image.status, type: image.headers.get("content-type"), ...describeImage(new Uint8Array(await image.arrayBuffer())) });
  }
  await self.post("/auth/logout");
  await oauth("new", undefined, undefined, "other");
  await self.swap().post("/auth/login", { email: "new@imora.local", password: "" });
  await sql`delete from "user" where email = 'new@imora.local'`;
  await config((c) => (c.oauth.autoRegister = false));
  await oauth("new");
});

flow("oauth claims", async ({ oauth, config, db }) => {
  await config((c) => {
    c.oauth.storageLabelClaim = "name";
    c.oauth.storageQuotaClaim = "quota";
    c.oauth.defaultStorageQuota = 5;
    c.oauth.roleClaim = "immich_role";
  });
  await oauth("new");
  await db("user", sql`select "storageLabel", "quotaSizeInBytes", "isAdmin" from "user" where email = 'new@imora.local'`);
});

flow("oauth errors", async ({ authorize, client, config }) => {
  const self = client();
  const url = await authorize(self);
  const location = (await fetch(url, { redirect: "manual" })).headers.get("location")!;
  await self.swap().post("/oauth/callback", { url: location.replace(/state=[^&]+/, "state=forged") });
  await self.swap().post("/oauth/callback", { url: location }, { cookie: `immich_oauth_state=${self.cookies.get("immich_oauth_state")}` });
  await self.post("/oauth/callback", { url: location });
  await self.post("/oauth/callback", { url: location });
  await self.post("/oauth/callback", { url: `${web}/auth/login?error=access_denied&state=${self.cookies.get("immich_oauth_state")}` });
  await config((c) => (c.oauth.enabled = false));
  await client().post("/oauth/authorize", { redirectUri: `${web}/auth/login` });
  await client("other").post("/oauth/callback", { url: location });
  await client().get("/server/features");
  await config((c) => {
    c.oauth.enabled = true;
    c.oauth.issuerUrl = "http://127.0.0.1:1/.well-known/openid-configuration";
  });
  await client("other").post("/oauth/authorize", { redirectUri: `${web}/auth/login` });
});

flow("oauth link", async ({ login, authorize, client, expect, db, ids }) => {
  const self = await login(users.user);
  await client().post("/oauth/link", { url: "x" });
  const url = new URL(await authorize(self, `${web}/user-settings`));
  url.searchParams.set("login_hint", "user");
  const location = (await fetch(url, { redirect: "manual" })).headers.get("location")!;
  const linked = await self.swap().post("/oauth/link", { url: location });
  expect("link succeeds", linked.status < 300, linked.data);
  await db("user", sql`select email, "oauthId" from "user" order by email`);

  const admin = await login(users.admin, "password", "other");
  const adminUrl = new URL(await authorize(admin, `${web}/user-settings`));
  adminUrl.searchParams.set("login_hint", "user");
  const adminLocation = (await fetch(adminUrl, { redirect: "manual" })).headers.get("location")!;
  await admin.post("/oauth/link", { url: adminLocation });

  await self.swap().post("/oauth/unlink");
  await self.post("/oauth/unlink");
  await db("user", sql`select email, "oauthId" from "user" order by email`);
  await client().post("/oauth/unlink", {}, { "x-api-key": fixture.adminKey });
  await db("admin", sql`select "oauthId" from "user" where id = ${ids.admin}`);
});

flow("oauth backchannel logout", async ({ oauth, client, db }) => {
  const first = (await oauth("admin")).client;
  const second = (await oauth("admin", undefined, undefined, "other")).client;
  const [{ oauthSid }] = await sql`select "oauthSid" from session where "oauthSid" is not null order by "createdAt" limit 1`;
  const bySid = await (await fetch(`${oidc}/logout-token?sid=${oauthSid}`)).text();
  await client("other").post("/oauth/backchannel-logout", `logout_token=${bySid}`, { "content-type": "application/x-www-form-urlencoded" });
  await first.get("/users/me");
  await second.get("/users/me");
  await db("sessions", sessionRows());
  const bySub = await (await fetch(`${oidc}/logout-token?sub=mock-admin`)).text();
  await client().post("/oauth/backchannel-logout", { logout_token: bySub });
  await second.swap().get("/users/me");
  const both = await (await fetch(`${oidc}/logout-token`)).text();
  await client().post("/oauth/backchannel-logout", `logout_token=${both}`, { "content-type": "application/x-www-form-urlencoded" });
  await client("other").post("/oauth/backchannel-logout", `logout_token=${bySid.slice(0, -4)}AAAA`, { "content-type": "application/x-www-form-urlencoded" });
});

flow("oauth mobile redirect", async ({ config, client }) => {
  await config((c) => {
    c.oauth.mobileOverrideEnabled = true;
    c.oauth.mobileRedirectUri = "https://parity.imora.local/api/oauth/mobile-redirect";
  });
  const self = client();
  const { data } = await self.post("/oauth/authorize", { redirectUri: "app.immich:///oauth-callback" });
  await client("other").post("/oauth/authorize", { redirectUri: "app.immich:/oauth-callback" });
  const url = new URL(data.url);
  url.searchParams.set("login_hint", "user");
  const location = (await fetch(url, { redirect: "manual" })).headers.get("location")!;
  await self.swap().post("/oauth/callback", { url: location.replace("https://parity.imora.local/api/oauth/mobile-redirect", "app.immich:///oauth-callback") });
  await client().get("/oauth/mobile-redirect?code=abc&state=def");
});

flow("oauth discovery errors", async ({ config, client }) => {
  const issuers = [
    "http://127.0.0.1:1/.well-known/openid-configuration",
    "http://127.0.0.1:1",
    "http://nope.invalid",
    `${oidc}/broken/404/.well-known/openid-configuration`,
    `${oidc}/broken/500/.well-known/openid-configuration`,
    `${oidc}/broken/html/.well-known/openid-configuration`,
    `${oidc}/broken/text/.well-known/openid-configuration`,
    `${oidc}/broken/array/.well-known/openid-configuration`,
    `${oidc}/broken/issuer/.well-known/openid-configuration`,
    `${oidc}/broken/issuer`,
    oidc,
    `${oidc}/`,
  ];
  for (const issuerUrl of issuers) {
    await config((c) => (c.oauth.issuerUrl = issuerUrl));
    await client().post("/oauth/authorize", { redirectUri: `${web}/auth/login` });
    await client("other").post("/oauth/callback", { url: `${web}/auth/login?code=a&state=b`, state: "b", codeVerifier: "c" });
  }
  await config((c) => {
    c.oauth.issuerUrl = `${oidc}/broken/slow/.well-known/openid-configuration`;
    c.oauth.timeout = 1000;
  });
  await client().post("/oauth/authorize", { redirectUri: `${web}/auth/login` });
  await config((c) => (c.oauth.allowInsecureRequests = false));
  await client("other").post("/oauth/authorize", { redirectUri: `${web}/auth/login` });
});

flow("oauth profiles", async ({ oauth, config, db, expect }) => {
  const slim = await oauth("slim");
  expect("userinfo login succeeds", slim.response.status === 201, slim.response.data);
  await oauth("noemail");
  await oauth("boss", undefined, undefined, "other");
  await oauth("thief");
  await db("users", sql`select email, name, "oauthId", "isAdmin", "storageLabel" from "user" order by email`);
  await oauth("signed");
  await config((c) => (c.oauth.profileSigningAlgorithm = "RS256"));
  await oauth("signed", undefined, undefined, "other");
  await oauth("slim");
  await config((c) => (c.oauth.signingAlgorithm = "HS256"));
  await oauth("admin");
  await config((c) => (c.oauth.tokenEndpointAuthMethod = "client_secret_basic"));
  await oauth("admin", undefined, undefined, "other");
  await config((c) => (c.oauth.clientSecret = ""));
  await oauth("admin");
  await config((c) => (c.oauth.tokenEndpointAuthMethod = "client_secret_post"));
  // demoting the admin last, the fixture api key needs its rights for config changes.
  await oauth("demoted");
  await db("users", sql`select email, "oauthId", "isAdmin" from "user" order by email`);
});

flow("oauth provider settings", async ({ config, client, oauth }) => {
  await config((c) => {
    c.oauth.scope = "openid email";
    c.oauth.prompt = "select_account";
    c.oauth.buttonText = "Sign in";
    c.oauth.autoLaunch = true;
  });
  await client().post("/oauth/authorize", { redirectUri: `${web}/auth/login`, state: "x", codeChallenge: "y" });
  await client("other").get("/server/features");
  await client().get("/server/config");
  await config((c) => {
    c.oauth.endSessionEndpoint = "https://id.example.com/logout?x=1";
  });
  const { client: session } = await oauth("admin");
  const { client: stale } = await oauth("admin", undefined, undefined, "other");
  await session.swap().post("/auth/logout");
  await config((c) => (c.oauth.enabled = false));
  await stale.swap().post("/auth/logout");
});

const timelineQueries = [
  "",
  "userId=<admin>&visibility=timeline&withStacked=true&withPartners=true&withSharedSpaces=true",
  "visibility=timeline&withStacked=true",
  "bucketSize=year",
  "bucketSize=day&visibility=timeline",
  "order=asc&withStacked=true&visibility=timeline",
  "orderBy=createdAt&visibility=timeline",
  "isFavorite=true",
  "isFavorite=false&visibility=timeline",
  "isTrashed=true",
  "visibility=archive",
  "visibility=hidden",
  "visibility=locked",
  "type=VIDEO",
  "albumId=<fixtureAlbum>",
  "albumId=<fixtureAlbum>&userId=<admin>",
  "isInAlbum=true",
  "isNotInAlbum=true&visibility=timeline",
  "tagId=<parentTag>",
  "tagIds=<childTag>&tagIds=<parentTag>",
  "personIds=<personA>",
  "personIds=<personA>&personIds=<personB>",
  "personId=<personB>&visibility=timeline",
  "city=Kyoto",
  "country=France&make=Apple",
  "model=X-T5&lensModel=XF18-55mmF2.8-4%20R%20LM%20OIS",
  "state=Capital%20Region",
  "rating=3",
  "originalFileName=img_10",
  "originalFileName=%25",
  "description=cafe",
  "description=fun_",
  "takenAfter=2023-01-01&takenBefore=2025-01-01",
  "takenAfter=2021",
  "takenBefore=2020-12-31T23:00:00",
  "takenAfter=nope",
  "withCoordinates=true&visibility=timeline",
  "ownerId=<user>",
  "userId=<user>",
  "userId=<user>&withPartners=true&visibility=timeline",
  "withPartners=true",
  "withPartners=true&visibility=timeline&isFavorite=true",
  "withSharedSpaces=true",
  "withSharedSpaces=true&visibility=timeline&isTrashed=true",
  "albumId=<fixtureAlbum>&visibility=hidden",
  "albumId=<fixtureAlbum>&isTrashed=true",
  "albumId=00000000-0000-4000-8000-000000000000",
  "spaceId=00000000-0000-4000-8000-000000000000",
  "userId=00000000-0000-4000-8000-000000000000",
  "bucketSize=week&userId=x&isFavorite=yes&rating=abc&order=up",
  "rating=1.5&tagIds=nope&personIds=person:x&isTrashed=true&isTrashed=false",
  "rating=9&bbox=1,2,3&originalFileName=" + "a".repeat(201),
  "rating=0&bbox=a,b,c,d&visibility=TIMELINE&type=image",
  "bbox=200,50,0,10&rating=1&takenAfter=a&takenAfter=b",
  "rating=&withCoordinates=",
  "rating=0x3&unknown=1&key=",
  "bbox=0,40,10,50",
  "bbox=130,30,140,40&withCoordinates=true&visibility=timeline",
  "bbox=170,-10,-170,70",
  "bbox=-180,-90,180,90&city=Paris",
];

function fill(query: string, ids: Record<string, string>) {
  return query.replace(/<(\w+)>/g, (_, key) => ids[key]);
}

flow("timeline buckets", async ({ login, ids }) => {
  const self = await login(users.admin);
  const other = self.swap();
  for (const [i, query] of timelineQueries.entries()) {
    await (i % 2 ? other : self).get(`/timeline/buckets?${fill(query, ids)}`);
  }
});

flow("timeline bucket assets", async ({ login, ids, expect }) => {
  const self = await login(users.admin);
  const other = self.swap();
  for (const [i, query] of timelineQueries.entries()) {
    const filled = fill(query, ids);
    const buckets = await fetch(`${servers.gallery}/api/timeline/buckets?${filled}`, {
      headers: { authorization: `Bearer ${self.cookies.get("immich_access_token")}` },
    }).then((r) => r.json());
    const list = Array.isArray(buckets) ? buckets.slice(0, 3) : [{ timeBucket: "2024-06-01" }];
    for (const { timeBucket } of list) {
      await (i % 2 ? other : self).get(`/timeline/bucket?${filled}${filled ? "&" : ""}timeBucket=${timeBucket}`);
    }
  }
  const all = await self.get("/timeline/buckets?visibility=timeline&withStacked=true");
  expect("buckets listed", Array.isArray(all.data) && all.data.length > 5, all.data);
  for (const [i, { timeBucket }] of (all.data ?? []).entries()) {
    await (i % 2 ? other : self).get(`/timeline/bucket?visibility=timeline&withStacked=true&timeBucket=${timeBucket}`);
  }
  for (const timeBucket of ["2024-06-01T00:00:00.000Z", "+2024-06-01", "2024-06-02", "2024-6-01", "2023-02-29", "1999-01-01", "002024-06-01", "2024-13-01"]) {
    await self.get(`/timeline/bucket?timeBucket=${encodeURIComponent(timeBucket)}`);
    await other.get(`/timeline/bucket?bucketSize=year&timeBucket=${encodeURIComponent(timeBucket)}`);
    await self.get(`/timeline/bucket?bucketSize=day&timeBucket=${encodeURIComponent(timeBucket)}`);
  }
  await other.get("/timeline/bucket");
  await self.get("/timeline/bucket?timeBucket=2024-06-01&timeBucket=2024-07-01");
});

flow("timeline covers", async ({ login }) => {
  const self = await login(users.admin);
  await self.get("/timeline/bucket-covers?timeBuckets=2024-06-01&timeBuckets=2021-01-01&timeBuckets=1999-01-01");
  await self.swap().get("/timeline/bucket-covers?timeBuckets=2020-01-01&bucketSize=year&order=asc");
  await self.get("/timeline/bucket-covers?timeBuckets=2020-02-29&bucketSize=day&visibility=timeline");
  await self.swap().get("/timeline/bucket-covers");
  await self.get("/timeline/bucket-covers?timeBuckets=2024-06-01&orderBy=createdAt&visibility=timeline");
  await self.swap().get("/timeline/bucket-covers?timeBuckets=2024-06-15&timeBuckets=2024-12-01&bbox=0,40,10,50");
  await self.get("/timeline/bucket-covers?timeBuckets=nope");
});

flow("timeline access", async ({ login, client, ids }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  await user.get(`/timeline/buckets?userId=${ids.admin}`);
  await user.get(`/timeline/buckets?albumId=${ids.fixtureAlbum}`);
  await user.swap().get(`/timeline/bucket?albumId=${ids.fixtureAlbum}&timeBucket=2024-06-01`);
  await admin.get(`/timeline/buckets?userId=${ids.user}&visibility=archive`);
  await client().get("/timeline/buckets");
  const { data } = await admin.post("/api-keys", { name: "reader", permissions: ["asset.read"] });
  await client("other").apiKey(data.secret).get("/timeline/buckets?visibility=timeline");
  const { data: view } = await admin.post("/api-keys", { name: "viewer", permissions: ["asset.view"] });
  await client("other").apiKey(view.secret).get("/timeline/buckets");

  // locked assets need an elevated session.
  await admin.post("/auth/pin-code", { pinCode: "123456" });
  await admin.swap().get("/timeline/buckets?visibility=locked");
  await admin.post("/auth/session/unlock", { pinCode: "123456" });
  await admin.swap().get("/timeline/buckets?visibility=locked");
  await admin.get("/timeline/bucket?visibility=locked&timeBucket=2024-06-01");
  await admin.swap().get(`/timeline/buckets?visibility=locked&userId=${ids.user}`);
});

flow("asset thumbnails", async ({ login, client, ids }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const rows = await sql`
    select a.id, a."ownerId", a.visibility, a."deletedAt" is not null as trashed, a."originalFileName",
      exists (select 1 from album_asset aa where aa."assetId" = a.id) as "inAlbum"
    from asset a order by a."createdAt" limit 60`;
  for (const [i, row] of rows.entries()) {
    const target = i % 2 ? other : admin;
    await target.get(`/assets/${row.id}/thumbnail`);
    if (i % 6 === 0) await target.get(`/assets/${row.id}/thumbnail?size=preview&c=abc`);
    if (i % 6 === 1) await target.get(`/assets/${row.id}/thumbnail?size=fullsize&edited=true`);
    if (i % 6 === 2) await target.get(`/assets/${row.id}/thumbnail?size=fullsize`, { accept: "text/html" });
    if (i % 6 === 3) await target.get(`/assets/${row.id}/thumbnail?size=original&c=a%20b&size=x`);
  }
  const user = await login(users.user, "password", "other");
  for (const row of rows.slice(0, 12)) await user.get(`/assets/${row.id}/thumbnail`);
  await admin.get("/assets/nope/thumbnail");
  await admin.get(`/assets/${rows[0].id}/thumbnail?size=big&edited=1`);
  await admin.get(`/assets/${rows[0].id}/thumbnail?size=preview`, { accept: "image/*" });
  await admin.get("/assets/00000000-0000-4000-8000-000000000000/thumbnail");
  const etag = (await admin.get(`/assets/${rows[1].id}/thumbnail`)).headers.get("etag")!;
  await other.get(`/assets/${rows[1].id}/thumbnail`, { "if-none-match": etag });
  const { data } = await admin.post("/api-keys", { name: "reader", permissions: ["asset.read"] });
  await client("other").apiKey(data.secret).get(`/assets/${rows[1].id}/thumbnail`);
  await client().get(`/assets/${rows[1].id}/thumbnail`);
});

// gallery writes notifications from its job worker, a moment after the request.
const notificationRows = async () => {
  await Bun.sleep(1500);
  return sql`select "userId", type, level, title, description, data from notification order by "createdAt", title`;
};
const albumRows = () =>
  sql`select a."albumName", a.description, a."albumThumbnailAssetId", a."isActivityEnabled", a."order", a."deletedAt",
        (select json_agg(json_build_object('user', u."userId", 'role', u.role) order by u."userId") from album_user u where u."albumId" = a.id) as users,
        (select count(*) from album_asset aa where aa."albumId" = a.id)::int as assets
      from album a order by a."albumName", a."createdAt"`;

flow("album lists", async ({ login, ids }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  for (const query of ["", "?isOwned=true", "?isOwned=false", "?isShared=true", "?isShared=false", "?isOwned=true&isShared=false", `?id=${ids.fixtureAlbum}`, "?name=parity", "?name=nope", `?assetId=${ids.admin}`, "?isOwned=yes&id=x&assetId=y"]) {
    await admin.get(`/albums${query}`);
    await user.get(`/albums${query}`);
  }
  const [{ id: asset }] = await sql`select "assetId" as id from album_asset where "albumId" = ${ids.fixtureAlbum} limit 1`;
  await admin.swap().get(`/albums?assetId=${asset}`);
  await user.swap().get(`/albums?assetId=${asset}`);
  await admin.get("/albums/statistics");
  await user.get("/albums/statistics");
  await admin.swap().get("/albums/names");
  await user.swap().get("/albums/names");
  await admin.get(`/albums/${ids.fixtureAlbum}`);
  await user.get(`/albums/${ids.fixtureAlbum}`);
  await user.swap().get(`/albums/${ids.album}`);
  await admin.get("/albums/nope");
  await admin.get("/albums/00000000-0000-4000-8000-000000000000");
  await admin.swap().get(`/albums/${ids.fixtureAlbum}/map-markers`);
  await user.get(`/albums/${ids.fixtureAlbum}/map-markers`);
  await user.get(`/albums/${ids.album}/map-markers`);
  await admin.get("/users");
  await user.swap().get("/users");
});

flow("album create", async ({ login, ids, db }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const mine = await sql`select id from asset where "ownerId" = ${ids.admin} order by id limit 6`;
  const [{ id: locked }] = await sql`select id from asset where "ownerId" = ${ids.admin} and visibility = 'locked' limit 1`;
  const theirs = await sql`select id from asset where "ownerId" = ${ids.user} order by id limit 2`;
  await admin.post("/albums", {});
  await other.post("/albums", { albumName: 5, description: 5, albumUsers: [{ userId: "x", role: "boss" }, "nope"], assetIds: ["x"] });
  await admin.post("/albums", { albumName: "Empty" });
  await other.post("/albums", { albumName: "Described", description: "hello" });
  await admin.post("/albums", { albumName: "Blank", description: "" });
  await other.post("/albums", { albumName: "Null", description: null });
  await admin.post("/albums", {
    albumName: "Full",
    albumUsers: [{ userId: ids.user, role: "viewer" }, { userId: ids.admin, role: "editor" }],
    assetIds: [...mine.map((a: { id: string }) => a.id), locked, ...theirs.map((a: { id: string }) => a.id), mine[0].id],
  });
  await other.post("/albums", { albumName: "Nobody", albumUsers: [{ userId: "00000000-0000-4000-8000-000000000000", role: "editor" }] });
  await admin.post("/albums", { albumName: "Twice", albumUsers: [{ userId: ids.user, role: "editor" }, { userId: ids.user, role: "viewer" }] });
  await admin.post("/albums", { albumName: "Form" }, { "content-type": "application/x-www-form-urlencoded" });
  const user = await login(users.user, "password", "other");
  await user.post("/albums", { albumName: "Partner", assetIds: mine.map((a: { id: string }) => a.id) });
  await db("albums", albumRows());
  await db("notifications", notificationRows());
});

flow("album update and delete", async ({ login, ids, db }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  const album = ids.fixtureAlbum;
  const [{ id: inAlbum }] = await sql`select "assetId" as id from album_asset where "albumId" = ${album} order by "assetId" limit 1`;
  const [{ id: notInAlbum }] = await sql`select id from asset where id not in (select "assetId" from album_asset) order by id limit 1`;
  await admin.patch(`/albums/${album}`, { albumName: 5, createdAt: "2024-01-01", order: "up", isActivityEnabled: "yes" });
  await admin.swap().patch(`/albums/${album}`, { createdAt: "2024-01-01T00:00:00" });
  await admin.patch(`/albums/${album}`, { albumName: "Renamed", description: "About", createdAt: "2020-02-29T12:00:00+02:00", order: "asc" });
  await admin.swap().patch(`/albums/${album}`, { description: "" });
  await admin.patch(`/albums/${album}`, { description: null, isActivityEnabled: false });
  await admin.patch(`/albums/${album}`, { albumThumbnailAssetId: notInAlbum });
  await admin.swap().patch(`/albums/${album}`, { albumThumbnailAssetId: inAlbum });
  await admin.patch(`/albums/${album}`, {});
  await user.patch(`/albums/${album}`, { albumName: "Viewer" });
  await user.swap().delete(`/albums/${album}`);
  await admin.patch("/albums/nope", {});
  await db("albums", albumRows());
  await admin.delete(`/albums/${ids.album}`);
  await admin.swap().get(`/albums/${ids.album}`);
  await admin.delete(`/albums/${ids.album}`);
  await db("albums", albumRows());
});

flow("album assets", async ({ login, ids, db }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  const album = ids.fixtureAlbum;
  const inAlbum = (await sql`select "assetId" as id from album_asset where "albumId" = ${album} order by "assetId" limit 2`).map((r: { id: string }) => r.id);
  const mine = (await sql`select id from asset where "ownerId" = ${ids.admin} and id not in (select "assetId" from album_asset) and visibility = 'timeline' order by id limit 3`).map((r: { id: string }) => r.id);
  const theirs = (await sql`select id from asset where "ownerId" = ${ids.user} and id not in (select "assetId" from album_asset) order by id limit 2`).map((r: { id: string }) => r.id);
  await admin.put(`/albums/${album}/assets`, { ids: "x" });
  await admin.swap().put(`/albums/${album}/assets`, { ids: ["x", 5] });
  await admin.put(`/albums/${album}/assets`, { ids: [...inAlbum, ...mine, ...theirs, mine[0], "00000000-0000-4000-8000-000000000000"] });
  await user.put(`/albums/${album}/assets`, { ids: theirs });
  await admin.swap().put("/albums/00000000-0000-4000-8000-000000000000/assets", { ids: mine });
  await admin.put(`/albums/${ids.album}/assets`, { ids: [] });
  await db("albums", albumRows());

  await admin.put("/albums/assets", { albumIds: "x", assetIds: [5] });
  await admin.swap().put("/albums/assets", { albumIds: [album, ids.album], assetIds: [...mine, ...theirs] });
  await admin.put("/albums/assets", { albumIds: [album, ids.album], assetIds: mine });
  await user.put("/albums/assets", { albumIds: [album], assetIds: theirs });
  await user.swap().put("/albums/assets", { albumIds: [ids.album], assetIds: theirs });
  await db("albums", albumRows());

  await admin.delete(`/albums/${album}/assets`, { ids: "x" });
  await admin.swap().delete("/albums/nope/assets", { ids: ["y"] });
  await user.delete(`/albums/${album}/assets`, { ids: inAlbum });
  await admin.delete(`/albums/${album}/assets`, { ids: [...inAlbum, mine[1], theirs[0], "00000000-0000-4000-8000-000000000000"] });
  await admin.swap().get(`/albums/${album}`);
  await db("albums", albumRows());
});

flow("album users", async ({ login, ids, db, client }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  const album = ids.album;
  await admin.put(`/albums/${album}/users`, { albumUsers: [] });
  await admin.swap().put(`/albums/${album}/users`, { albumUsers: [{ userId: "x" }, 5] });
  await admin.put(`/albums/${album}/users`, { albumUsers: [{ userId: ids.user, role: "owner" }] });
  await admin.put(`/albums/${album}/users`, { albumUsers: [{ userId: "00000000-0000-4000-8000-000000000000" }] });
  await admin.swap().put(`/albums/${album}/users`, { albumUsers: [{ userId: ids.user }] });
  await admin.put(`/albums/${album}/users`, { albumUsers: [{ userId: ids.user, role: "viewer" }, { userId: ids.admin }] });
  await user.get(`/albums/${album}`);
  await user.put(`/albums/${album}/users`, { albumUsers: [{ userId: ids.fresh }] });
  await admin.put(`/albums/${album}/user/${ids.user}`, { role: "boss" });
  await admin.put(`/albums/${album}/user/nope`, { role: "viewer" });
  await admin.swap().put(`/albums/${album}/user/${ids.user}`, { role: "viewer" });
  await admin.put(`/albums/${album}/user/${ids.admin}`, { role: "viewer" });
  await admin.put(`/albums/${album}/user/me`, { role: "viewer" });
  await user.put(`/albums/${album}/user/${ids.user}`, { role: "editor" });
  await admin.put(`/albums/${album}/user/${ids.fresh}`, { role: "editor" });
  await db("albums", albumRows());
  await user.put(`/albums/${album}/users`, { albumUsers: [{ userId: ids.fresh, role: "viewer" }] });
  await admin.delete(`/albums/${album}/user/${ids.admin}`);
  await admin.swap().delete(`/albums/${album}/user/00000000-0000-4000-8000-000000000000`);
  await user.delete(`/albums/${album}/user/${ids.fresh}`);
  const fresh = await login(users.fresh);
  await fresh.get(`/albums/${album}`);
  await fresh.swap().delete(`/albums/${album}/user/me`);
  await fresh.get(`/albums/${album}`);
  await admin.delete(`/albums/${album}/user/${ids.user}`);
  await user.get(`/albums/${album}`);
  await admin.delete(`/albums/${album}/user/x`);
  await db("albums", albumRows());
  await db("notifications", notificationRows());
  await client().get(`/albums/${album}`);
});

flow("album activities", async ({ login, ids, db }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  const album = ids.fixtureAlbum;
  const [{ id: asset }] = await sql`select "assetId" as id from album_asset where "albumId" = ${album} order by "assetId" limit 1`;
  await admin.post("/activities", {});
  await admin.swap().post("/activities", { albumId: album, type: "comment" });
  await admin.post("/activities", { albumId: album, type: "like", comment: "hi" });
  await admin.post("/activities", { albumId: "x", type: "comment", comment: "  " });
  await admin.post("/activities", { albumId: album, type: "comment", comment: 5 });
  const comment = await admin.post("/activities", { albumId: album, type: "comment", comment: "First!" });
  await user.post("/activities", { albumId: album, type: "comment", comment: "Nice", assetId: asset });
  await admin.swap().post("/activities", { albumId: album, type: "like" });
  await admin.post("/activities", { albumId: album, type: "like" });
  const like = await user.post("/activities", { albumId: album, type: "like", assetId: asset });
  await user.swap().post("/activities", { albumId: album, type: "like", assetId: asset });
  await user.post("/activities", { albumId: ids.album, type: "like" });
  for (const query of ["", "&type=like", "&type=comment", "&level=album", "&level=asset", `&assetId=${asset}`, `&userId=${ids.user}`, "&type=love"]) {
    await admin.get(`/activities?albumId=${album}${query}`);
    await user.swap().get(`/activities?albumId=${album}${query}`);
  }
  await admin.get("/activities");
  await admin.get(`/activities/statistics?albumId=${album}`);
  await user.swap().get(`/activities/statistics?albumId=${album}&assetId=${asset}`);
  await user.get(`/activities/statistics?albumId=${ids.album}`);
  await user.delete(`/activities/${comment.data.id}`);
  await admin.swap().delete(`/activities/${like.data.id}`);
  await admin.delete("/activities/nope");
  await admin.patch(`/albums/${album}`, { isActivityEnabled: false });
  await user.post("/activities", { albumId: album, type: "comment", comment: "Closed" });
  await db("activities", sql`select "userId", "assetId", comment, "isLiked" from activity order by "createdAt"`);
});

const linkRows = () =>
  sql`select l.type, l.description, l.password, l."userId", l."albumId", l."allowUpload", l."allowDownload", l."showExif", l.slug,
        l."expiresAt" is not null as expires, length(l.key) as "keyLength",
        (select json_agg(a."assetId" order by a."assetId") from shared_link_asset a where a."sharedLinkId" = l.id) as assets
      from shared_link l order by l.slug nulls last, l.description nulls last, l.type`;

const assetsOf = async (query: Promise<{ id: string }[]>) => (await query).map((row) => row.id);

flow("shared link management", async ({ login, ids, db }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const mine = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and visibility = 'timeline' and "deletedAt" is null order by id limit 4`);
  const [locked] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and visibility = 'locked' order by id limit 1`);
  const [partner] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.user} and visibility = 'timeline' and "deletedAt" is null order by id limit 1`);
  const zero = "00000000-0000-4000-8000-000000000000";

  await admin.post("/shared-links", {});
  await other.post("/shared-links", { type: "ALBUM" });
  await admin.post("/shared-links", { type: "ALBUM", assetIds: ["x"], albumId: "y" });
  await other.post("/shared-links", { type: "INDIVIDUAL", albumId: ids.fixtureAlbum, description: 5, expiresAt: "2024-01-01" });
  await admin.post("/shared-links", { type: "INDIVIDUAL", assetIds: [], allowDownload: "yes", spaceId: zero });
  await admin.post("/shared-links", { type: "ALBUM", albumId: zero });
  await other.post("/shared-links", { type: "INDIVIDUAL", assetIds: [mine[0], locked] });
  await admin.post("/shared-links", { type: "INDIVIDUAL", assetIds: [zero] });
  await admin.post("/shared-links", { type: "ALBUM", albumId: ids.fixtureAlbum, spaceId: zero });
  const album = await admin.post("/shared-links", {
    type: "ALBUM",
    albumId: ids.fixtureAlbum,
    description: "Holidays",
    slug: "holidays",
    expiresAt: "2099-01-01T12:30:00.123456+02:00",
  });
  await other.post("/shared-links", { type: "ALBUM", albumId: ids.fixtureAlbum, slug: "holidays" });
  await admin.post("/shared-links", { type: "ALBUM", albumId: ids.fixtureAlbum, description: "", password: "", slug: "", showMetadata: false, allowUpload: false });
  const single = await other.post("/shared-links", { type: "INDIVIDUAL", assetIds: [mine[0], partner], password: "secret", allowDownload: false });
  await admin.post("/shared-links", { type: "INDIVIDUAL", assetIds: [mine[1], mine[1]] });

  for (const query of ["", `?albumId=${ids.fixtureAlbum}`, `?id=${single.data.id}`, "?albumId=x", `?albumId=${zero}`]) {
    await admin.get(`/shared-links${query}`);
    await other.get(`/shared-links${query}`);
  }
  await admin.get(`/shared-links/${album.data.id}`);
  await other.get(`/shared-links/${single.data.id}`);
  await admin.get("/shared-links/nope");
  await admin.get(`/shared-links/${zero}`);
  const user = await login(users.user, "password", "other");
  await user.get(`/shared-links/${album.data.id}`);
  await user.get("/shared-links");

  await admin.patch(`/shared-links/${album.data.id}`, { expiresAt: "x", slug: 1 });
  await other.patch(`/shared-links/${album.data.id}`, { description: null, password: "pw" });
  await admin.patch(`/shared-links/${album.data.id}`, { slug: "holidays", expiresAt: null, showMetadata: false, allowUpload: true });
  await admin.patch(`/shared-links/${single.data.id}`, { slug: "holidays" });
  await other.patch(`/shared-links/${single.data.id}`, { description: "", password: null, expiresAt: "2030-05-05T05:05Z" });
  await user.patch(`/shared-links/${album.data.id}`, {});
  await db("links", linkRows());

  await admin.put(`/shared-links/${album.data.id}/assets`, { assetIds: [mine[2]] });
  await admin.put(`/shared-links/${single.data.id}/assets`, { assetIds: "x" });
  await other.put(`/shared-links/${single.data.id}/assets`, { assetIds: [mine[0], mine[2], locked, partner, zero, mine[3]] });
  await admin.put(`/shared-links/${single.data.id}/assets`, { assetIds: [] });
  await admin.get(`/shared-links/${single.data.id}`);
  await other.delete(`/shared-links/${single.data.id}/assets`, { assetIds: [mine[2], zero, mine[2]] });
  await admin.delete(`/shared-links/${single.data.id}/assets`, { assetIds: [] });
  await admin.delete(`/shared-links/${album.data.id}/assets`, { assetIds: [mine[0]] });
  await db("links", linkRows());

  await user.delete(`/shared-links/${album.data.id}`);
  await other.delete(`/shared-links/${album.data.id}`);
  await admin.delete(`/shared-links/${album.data.id}`);
  await admin.delete("/shared-links/nope");
  await db("links", linkRows());
});

flow("shared link visitors", async ({ login, ids, client }) => {
  const admin = await login(users.admin);
  const mine = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and visibility = 'timeline' and "deletedAt" is null and id in (select "assetId" from asset_file) order by id limit 3`);
  const [inAlbum] = await assetsOf(sql`select a.id from asset a join album_asset aa on aa."assetId" = a.id where aa."albumId" = ${ids.fixtureAlbum} and a.visibility = 'timeline' and a."deletedAt" is null order by a.id limit 1`);
  const [outside] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and id not in (select "assetId" from album_asset) and visibility = 'timeline' order by id limit 1`);
  const open = await admin.post("/shared-links", { type: "ALBUM", albumId: ids.fixtureAlbum, slug: "visit-open" });
  const hidden = await admin.post("/shared-links", { type: "ALBUM", albumId: ids.fixtureAlbum, showMetadata: false });
  const locked = await admin.post("/shared-links", { type: "INDIVIDUAL", assetIds: mine, password: "secret" });
  const expired = await admin.post("/shared-links", { type: "ALBUM", albumId: ids.fixtureAlbum, expiresAt: "2099-01-01T00:00:00Z" });
  await sql`update shared_link set "expiresAt" = now() - interval '1 hour' where id = ${expired.data.id}`;

  const visitor = client();
  const key = (link: { data: { key: string } }) => `key=${link.data.key}`;
  await visitor.get(`/shared-links/me?${key(open)}`);
  await visitor.swap().get("/shared-links/me", { "x-immich-share-slug": "visit-open" });
  await visitor.get("/shared-links/me?slug=nope");
  await visitor.get(`/shared-links/me?${key(expired)}`);
  await visitor.get("/shared-links/me?key=AAAA");
  await visitor.get("/shared-links/me");
  await admin.get("/shared-links/me");
  await visitor.get(`/users/me?${key(open)}`);
  await visitor.get(`/albums?${key(open)}`);
  await visitor.post(`/shared-links/login?${key(open)}`, { password: "x" });
  await visitor.get(`/shared-links/me?${key(hidden)}`);

  await visitor.get(`/shared-links/me?${key(locked)}`);
  await visitor.post(`/shared-links/login?${key(locked)}`, {});
  await visitor.post(`/shared-links/login?${key(locked)}`, { password: "wrong" });
  await visitor.post(`/shared-links/login?${key(locked)}`, { password: "secret" });
  await visitor.swap().get(`/shared-links/me?${key(locked)}`);
  await visitor.swap().post(`/shared-links/login?${key(locked)}`, { password: "secret" });
  await visitor.get(`/shared-links/me?${key(locked)}`);

  for (const link of [open, hidden]) {
    await visitor.get(`/albums/${ids.fixtureAlbum}?${key(link)}`);
    await visitor.swap().get(`/albums/${ids.album}?${key(link)}`);
    await visitor.get(`/albums/${ids.fixtureAlbum}/map-markers?${key(link)}`);
    await visitor.get(`/timeline/buckets?albumId=${ids.fixtureAlbum}&${key(link)}`);
    const buckets = await visitor.swap().get(`/timeline/buckets?albumId=${ids.fixtureAlbum}&withCoordinates=true&${key(link)}`);
    const first = buckets.data?.[0]?.timeBucket;
    if (first) await visitor.get(`/timeline/bucket?albumId=${ids.fixtureAlbum}&timeBucket=${first}&withCoordinates=true&${key(link)}`);
    await visitor.get(`/timeline/buckets?${key(link)}`);
    await visitor.get(`/assets/${inAlbum}/thumbnail?${key(link)}`);
    await visitor.swap().get(`/assets/${outside}/thumbnail?${key(link)}`);
    await visitor.get(`/assets/${inAlbum}/thumbnail?size=preview&${key(link)}`);
    await visitor.get(`/assets/${inAlbum}/original?${key(link)}`);
  }
  await visitor.get(`/assets/${mine[0]}/thumbnail?${key(locked)}`);
  await visitor.get(`/assets/${inAlbum}/thumbnail?${key(locked)}`);
  await visitor.get(`/timeline/buckets?${key(locked)}`);
});

flow("downloads", async ({ login, ids, client }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const mine = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and visibility = 'timeline' and "deletedAt" is null order by id limit 5`);
  const [live] = await assetsOf(sql`select id from asset where "livePhotoVideoId" is not null limit 1`);
  const [locked] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and visibility = 'locked' limit 1`);
  const [partner] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.user} and visibility = 'timeline' and "deletedAt" is null order by id limit 1`);
  const zero = "00000000-0000-4000-8000-000000000000";

  await admin.post("/download/info", {});
  await other.post("/download/info", { archiveSize: 0, assetIds: "x" });
  await admin.post("/download/info", { archiveSize: 1.5, albumId: "y" });
  await admin.post("/download/info", { assetIds: [] });
  await other.post("/download/info", { assetIds: [...mine, live] });
  await admin.post("/download/info", { assetIds: [...mine, live], archiveSize: 900 });
  await admin.post("/download/info", { assetIds: [locked] });
  await admin.post("/download/info", { assetIds: [partner, zero] });
  await admin.post("/download/info", { assetIds: [partner] });
  await other.post("/download/info", { albumId: ids.fixtureAlbum });
  await admin.post("/download/info", { albumId: ids.fixtureAlbum, archiveSize: 20000 });
  await user.post("/download/info", { albumId: ids.fixtureAlbum });
  await user.post("/download/info", { albumId: ids.album });
  await admin.post("/download/info", { userId: ids.admin, archiveSize: 50000 });
  await other.post("/download/info", { userId: ids.user });
  await admin.post("/download/info", { spaceId: zero });

  await admin.post("/download/archive", {});
  await other.post("/download/archive", { assetIds: "a,b", edited: "yes" });
  await admin.post("/download/archive", { assetIds: [...mine, live], archiveName: "photos" });
  await other.post("/download/archive", { assetIds: [mine[0], mine[0]] });
  const same = await assetsOf(sql`select id from asset where "originalFileName" like 'IMG_SAME.%' and "ownerId" = ${ids.admin} and "deletedAt" is null order by id limit 4`);
  await admin.post("/download/archive", { assetIds: same, edited: true, archiveName: "même nom (1)" });
  await other.post("/download/archive", `assetIds=${mine.slice(0, 3).join(",")}&archiveName=form&edited=true`, { "content-type": "application/x-www-form-urlencoded" });
  await admin.post("/download/archive", { assetIds: [partner] });
  await admin.post("/download/archive", { assetIds: [locked] });
  await admin.post("/download/archive", { assetIds: [] });

  await admin.get(`/assets/${mine[0]}/original`);
  await other.get(`/assets/${mine[0]}/original?download=true`);
  await admin.get(`/assets/${mine[1]}/original?edited=true&download=false`);
  await admin.get(`/assets/${mine[1]}/original?download=yes`);
  await other.get(`/assets/${mine[1]}/original`, { range: "bytes=0-9" });
  await admin.get(`/assets/${partner}/original`);
  await admin.get(`/assets/${locked}/original`);
  await user.get(`/assets/${mine[0]}/original`);
  await admin.get("/assets/nope/original");

  const link = await admin.post("/shared-links", { type: "ALBUM", albumId: ids.fixtureAlbum });
  const blocked = await admin.post("/shared-links", { type: "ALBUM", albumId: ids.fixtureAlbum, allowDownload: false });
  const visitor = client();
  await visitor.post(`/download/info?key=${link.data.key}`, { albumId: ids.fixtureAlbum, archiveSize: 30000 });
  await visitor.swap().post(`/download/info?key=${blocked.data.key}`, { albumId: ids.fixtureAlbum });
  await visitor.post(`/download/info?key=${link.data.key}`, { albumId: ids.album });
  await visitor.post(`/download/info?key=${link.data.key}`, { userId: ids.admin });
  const info = await visitor.post(`/download/info?key=${link.data.key}`, { albumId: ids.fixtureAlbum });
  const archive = info.data?.archives?.[0]?.assetIds ?? [];
  await visitor.swap().post(`/download/archive?key=${link.data.key}`, { assetIds: archive.slice(0, 6), archiveName: "shared" });
  await visitor.post(`/download/archive?key=${blocked.data.key}`, { assetIds: archive.slice(0, 2) });
  await visitor.post(`/download/archive?key=${link.data.key}`, { assetIds: [mine.find((id: string) => !archive.includes(id))] });

  await sql`insert into user_metadata ("userId", key, value) values (${ids.admin}, 'preferences', ${{ download: { includeEmbeddedVideos: true } }})
    on conflict ("userId", key) do update set value = excluded.value`;
  await admin.post("/download/info", { assetIds: [live] });
});

const assetRows = (ids: string[]) =>
  sql`select a.id, a."isFavorite", a.visibility, a."livePhotoVideoId", a."duplicateId", a.status, a."deletedAt" is not null as deleted,
        e.description, e.rating, e.latitude, e.longitude, e.city, e.state, e.country, e."timeZone",
        to_char(e."dateTimeOriginal" at time zone 'UTC', 'YYYY-MM-DD HH24:MI:SS') as "dateTimeOriginal",
        (select array_agg(p order by p) from unnest(e."lockedProperties") p) as locked,
        (select count(*) from album_asset aa where aa."assetId" = a.id)::int as albums
      from asset a left join asset_exif e on e."assetId" = a.id where a.id in ${sql(ids)} order by a.id`;
const auditRows = () =>
  sql`select (select count(*) from shared_space_asset_audit)::int as direct, (select count(*) from shared_space_album_asset_audit)::int as album,
        (select count(*) from shared_space_library_asset_audit)::int as library`;
// gallery's paused queues drop the sidecar and trash jobs its api queues, imora queues none.
const settle = () => drainQueues();

flow("asset viewer", async ({ login, ids, client }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const zero = "00000000-0000-4000-8000-000000000000";
  const [withPeople] = await assetsOf(sql`select f."assetId" as id from asset_face f join person p on p."personGroupId" = f."personGroupId" where p.name = 'Alice' order by f."assetId" limit 1`);
  const [hiddenFace] = await assetsOf(sql`select f."assetId" as id from asset_face f join person p on p."personGroupId" = f."personGroupId" where p."isHidden" order by f."assetId" limit 1`);
  const [stacked] = await assetsOf(sql`select id from asset where "stackId" is not null and "deletedAt" is null order by id limit 1`);
  const [live] = await assetsOf(sql`select id from asset where "livePhotoVideoId" is not null limit 1`);
  const [tagged] = await assetsOf(sql`select "assetId" as id from tag_asset order by "assetId" limit 1`);
  const [locked] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and visibility = 'locked' order by id limit 1`);
  const [trashed] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and "deletedAt" is not null order by id limit 1`);
  const [partner] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.user} and visibility = 'timeline' and "deletedAt" is null order by id limit 1`);
  const [video] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and type = 'VIDEO' and visibility = 'timeline' and "deletedAt" is null order by id limit 1`);
  const [{ id: stack }] = await sql`select id from stack order by id limit 1`;
  const [ocr] = await assetsOf(sql`select "assetId" as id from asset_ocr order by "assetId" limit 1`);
  const people = await sql`select "personGroupId" as id, name from person order by name`;

  for (const id of [withPeople, stacked, live, tagged, trashed, partner, video]) await admin.get(`/assets/${id}`);
  await other.get(`/assets/${locked}`);
  await admin.get(`/assets/${hiddenFace}`);
  await user.get(`/assets/${hiddenFace}`);
  await user.swap().get(`/assets/${withPeople}`);
  await user.get(`/assets/${locked}`);
  await admin.get("/assets/nope");
  await admin.get(`/assets/${zero}`);
  await admin.get(`/assets/${withPeople}?spaceId=${zero}`);
  await other.get(`/assets/${withPeople}?spaceId=nope`);
  await admin.get(`/assets/${withPeople}?spaceId=`);

  const link = await admin.post("/shared-links", { type: "ALBUM", albumId: ids.fixtureAlbum });
  const bare = await admin.post("/shared-links", { type: "ALBUM", albumId: ids.fixtureAlbum, showMetadata: false });
  const visitor = client();
  await visitor.get(`/assets/${hiddenFace}?key=${link.data.key}`);
  await visitor.swap().get(`/assets/${hiddenFace}?key=${bare.data.key}`);
  await visitor.get(`/assets/${partner}?key=${link.data.key}`);
  await visitor.get(`/assets/${hiddenFace}/ocr?key=${link.data.key}`);

  await admin.get(`/assets/${ocr}/ocr`);
  await other.get(`/assets/${withPeople}/ocr`);
  await admin.get(`/assets/${trashed}/ocr`);
  await user.get(`/assets/${ocr}/ocr`);
  await admin.get(`/stacks/${stack}`);
  await other.get(`/stacks/${zero}`);
  await user.get(`/stacks/${stack}`);
  await admin.get("/stacks/nope");

  await admin.get(`/assets/${video}/video/playback`);
  await other.get(`/assets/${video}/video/playback`, { range: "bytes=2-9" });
  await admin.get(`/assets/${withPeople}/video/playback`);
  await visitor.get(`/assets/${video}/video/playback?key=${link.data.key}`);
  for (const person of people) {
    await admin.get(`/people/${person.id}/thumbnail`);
    await user.get(`/people/${person.id}/thumbnail`);
  }
  await other.get("/people/nope/thumbnail");
  await admin.get(`/people/${zero}/thumbnail`);
});

flow("asset updates", async ({ login, ids, db, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const mine = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and type = 'IMAGE' and visibility = 'timeline' and "deletedAt" is null and "livePhotoVideoId" is null and "stackId" is null order by id limit 8`);
  const [inAlbum] = await assetsOf(sql`select a.id from asset a join album_asset aa on aa."assetId" = a.id where a."ownerId" = ${ids.admin} and a.visibility = 'timeline' and a."deletedAt" is null order by a.id limit 1`);
  const videos = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and type = 'VIDEO' and visibility = 'timeline' and "deletedAt" is null order by id limit 2`);
  const [theirs] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.user} and visibility = 'timeline' and "deletedAt" is null order by id limit 1`);
  const touched = [...mine, inAlbum, ...videos, theirs];

  await admin.put(`/assets/${mine[0]}`, { latitude: 10 });
  await other.put(`/assets/${mine[0]}`, { rating: 0 });
  await admin.put(`/assets/${mine[0]}`, { rating: 7, latitude: 100, longitude: 5 });
  await admin.put(`/assets/${mine[0]}`, { rating: 1.5, visibility: "x", isFavorite: "y" });
  await other.put(`/assets/${mine[0]}`, { rating: null, livePhotoVideoId: "x", latitude: 1 });
  await admin.put(`/assets/${mine[0]}`, { rating: 1e300, description: 5 });
  await admin.put("/assets/nope", {});

  await admin.put(`/assets/${mine[0]}`, { isFavorite: true, rating: 4, description: "Sunset" });
  await other.put(`/assets/${mine[1]}`, { dateTimeOriginal: "2021-06-01T10:30:00+02:00", latitude: 48.8566, longitude: 2.3522 });
  await admin.put(`/assets/${mine[2]}`, { dateTimeOriginal: "2021-06-01T10:30:00", latitude: 0.5, longitude: -30.25, rating: null });
  await admin.patch(`/assets/${mine[3]}`, { visibility: "archive", isFavorite: false });
  await other.put(`/assets/${inAlbum}`, { visibility: "locked" });
  await admin.put(`/assets/${mine[4]}`, { visibility: "hidden" });
  await admin.put(`/assets/${mine[4]}`, { visibility: "timeline" });
  await admin.put(`/assets/${mine[5]}`, {});
  await admin.put(`/assets/${mine[5]}`, { livePhotoVideoId: videos[0] });
  await other.put(`/assets/${mine[5]}`, { livePhotoVideoId: null });
  await admin.put(`/assets/${mine[6]}`, { livePhotoVideoId: mine[7] });
  await admin.put(`/assets/${mine[6]}`, { livePhotoVideoId: "00000000-0000-4000-8000-000000000000" });
  await user.put(`/assets/${mine[0]}`, { rating: 2 });
  await admin.put(`/assets/${theirs}`, { isFavorite: true });
  await settle();
  await db("assets", assetRows(touched));
  await db("audit", auditRows());

  await admin.put("/assets", {});
  await other.put("/assets", { ids: [mine[0]], dateTimeRelative: 5, dateTimeOriginal: "x" });
  await admin.put("/assets", { ids: ["x"], dateTimeRelative: 1.5, rating: 0 });
  await admin.put("/assets", { ids: [mine[0]], duplicateId: 5, timeZone: 3, dateTimeRelative: 1e300 });
  await admin.put("/assets", { ids: mine.slice(0, 3), isFavorite: true, rating: 2 });
  await other.patch("/assets", { ids: mine.slice(2, 5), dateTimeRelative: 90, timeZone: "Europe/Paris" });
  await admin.put("/assets", { ids: [mine[5], mine[6]], latitude: 35.6762, longitude: 139.6503, description: "Tokyo" });
  await admin.put("/assets", { ids: [mine[7]], dateTimeOriginal: "2020-02-29T12:00:00-05:30", duplicateId: null });
  await admin.put("/assets", { ids: [mine[0], theirs], visibility: "archive" });
  await other.put("/assets", { ids: [mine[0], mine[1]], visibility: "archive" });
  await admin.put("/assets", { ids: [] });
  await user.put("/assets", { ids: [mine[0]], isFavorite: true });
  await settle();
  await db("assets", assetRows(touched));
  await db("audit", auditRows());
  run.record("jobs self", await queuedJobs(run.self));
  run.record("jobs other", await queuedJobs(run.other));
});

flow("asset trash", async ({ login, ids, db, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const mine = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and visibility = 'timeline' and "deletedAt" is null order by id limit 4`);
  const [trashed] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and status = 'trashed' order by id limit 1`);
  const [theirs] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.user} and "deletedAt" is null order by id limit 1`);
  // a throwaway asset with its own file, gallery's worker deletes files for good.
  const [template] = await sql`select * from asset where id = ${mine[3]}`;
  const doomed = crypto.randomUUID();
  const original = `${MEDIA}/fixtures/${doomed}-original.png`;
  await Bun.write(original, png);
  Bun.spawnSync(["chown", "immich:immich", original]);
  await sql`insert into asset ${sql({ ...template, id: doomed, originalPath: original, checksum: Buffer.from(doomed.replaceAll("-", ""), "hex"), stackId: null, livePhotoVideoId: null, updateId: undefined, duplicateId: null })}`;

  await admin.delete("/assets", { ids: "x", force: 1 });
  await other.delete("/assets", { ids: [theirs] });
  await admin.delete("/assets", { ids: [mine[0], mine[1]] });
  await other.delete("/assets", { ids: [] });
  await user.delete("/assets", { ids: [mine[2]] });
  await admin.delete("/assets", { ids: [doomed], force: true });
  await settle();
  await db("assets", sql`select id = ${doomed} as doomed, status, "deletedAt" is not null as deleted from asset where id in ${sql([...mine, trashed, theirs, doomed])} order by id`);

  await admin.post("/trash/restore/assets", {});
  await other.post("/trash/restore/assets", { ids: [] });
  await admin.post("/trash/restore/assets", { ids: [mine[0], trashed, mine[2]] });
  await other.post("/trash/restore/assets", { ids: [theirs] });
  await admin.post("/trash/restore/assets", { ids: ["x"] });
  await db("assets", sql`select status, "deletedAt" is not null as deleted from asset where id in ${sql([...mine, trashed, theirs])} order by id`);
  run.record("jobs self", await queuedJobs(run.self));
  run.record("jobs other", await queuedJobs(run.other));
});

flow("stacks", async ({ login, client, ids, db }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const stacks = await sql`select id, "primaryAssetId" from stack where "ownerId" = ${ids.admin} order by id limit 3`;
  const [s1, s2, s3] = stacks as { id: string; primaryAssetId: string }[];
  const children = (stack: { id: string; primaryAssetId: string }) =>
    assetsOf(sql`select id from asset where "stackId" = ${stack.id} and id <> ${stack.primaryAssetId} order by id`);
  const [c1] = await children(s1);
  const [c2] = await children(s2);
  const loose = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and "stackId" is null and "deletedAt" is null and visibility = 'timeline' and "livePhotoVideoId" is null order by id limit 5`);
  const [theirs] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.user} and "deletedAt" is null order by id limit 1`);
  const every = [...new Set([...loose, theirs, c1, c2, s1.primaryAssetId, s2.primaryAssetId, s3.primaryAssetId])];
  const membership = () =>
    db("membership", sql`select a.id, s."primaryAssetId" from asset a left join stack s on s.id = a."stackId" where a.id in ${sql(every)} order by a.id`);

  await admin.get("/stacks");
  await other.get(`/stacks?primaryAssetId=${s1.primaryAssetId}`);
  await admin.get(`/stacks?primaryAssetId=${loose[0]}`);
  await admin.get("/stacks?primaryAssetId=x");
  await admin.get(`/stacks?primaryAssetId=${s1.primaryAssetId}&primaryAssetId=${s2.primaryAssetId}`);
  await user.get("/stacks");
  await admin.get(`/stacks/${s1.id}`);
  await user.get(`/stacks/${s1.id}`);
  await admin.get("/stacks/x");
  await admin.get("/stacks/00000000-0000-4000-8000-000000000000");

  for (const body of [{}, [], { assetIds: [] }, { assetIds: ["x"] }, { assetIds: "" }, { assetIds: "a" }, { assetIds: "abc" }, { assetIds: 5 }, { assetIds: { length: 1 } }, { assetIds: [1] }, { assetIds: [loose[0]] }]) {
    await admin.post("/stacks", body);
  }
  await admin.post("/stacks", { assetIds: [loose[0], theirs] });
  await user.post("/stacks", { assetIds: [loose[0], loose[1]] });
  const created = await admin.post("/stacks", { assetIds: [loose[0], loose[1]] });
  // a primary that joins takes its whole stack along, a child is only moved.
  const merged = await other.post("/stacks", { assetIds: [loose[2], s1.primaryAssetId] });
  await admin.post("/stacks", { assetIds: [loose[3], c2] });
  await admin.post("/stacks", { assetIds: [loose[4], loose[4]] });
  await membership();

  const id = merged.data.id;
  await admin.put(`/stacks/${id}`, { primaryAssetId: c1 });
  await other.patch(`/stacks/${id}`, {});
  await admin.put(`/stacks/${id}`, { primaryAssetId: loose[0] });
  await admin.put(`/stacks/${id}`, { primaryAssetId: "x" });
  await admin.put(`/stacks/${id}`, { primaryAssetId: null });
  await admin.put(`/stacks/${id}`, []);
  await user.put(`/stacks/${id}`, { primaryAssetId: c1 });
  await admin.put("/stacks/00000000-0000-4000-8000-000000000000", {});

  await admin.delete(`/stacks/${id}/assets/${c1}`);
  await admin.delete(`/stacks/${id}/assets/${loose[1]}`);
  await admin.delete(`/stacks/${created.data.id}/assets/${loose[2]}`);
  await admin.delete(`/stacks/${id}/assets/x`);
  await admin.delete(`/stacks/x/assets/${c1}`);
  await user.delete(`/stacks/${id}/assets/${loose[2]}`);
  await other.delete(`/stacks/${id}/assets/${loose[2]}`);
  await admin.get(`/stacks/${id}`);
  await membership();

  const { data: reader } = await admin.post("/api-keys", { name: "reader", permissions: ["stack.read"] });
  const keyed = client("other").apiKey(reader.secret);
  await keyed.get(`/stacks/${id}`);
  await keyed.post("/stacks", { assetIds: [loose[0], loose[1]] });
  await keyed.delete(`/stacks/${id}`);

  await admin.delete("/stacks", { ids: ["x"] });
  await admin.delete("/stacks", {});
  await user.delete("/stacks", { ids: [s2.id] });
  await admin.delete(`/stacks/${s3.id}`);
  await user.delete(`/stacks/${id}`);
  await other.delete("/stacks", { ids: [s2.id, created.data.id] });
  await admin.delete(`/stacks/${s3.id}`);
  await admin.get("/stacks");
  await membership();
});

flow("socket stack events", async ({ login, listen, ids }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  const self = await listen(admin);
  const other = await listen(admin, "other");
  const bystander = await listen(user, "other");
  const loose = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and "stackId" is null and "deletedAt" is null and visibility = 'timeline' order by id limit 3`);

  const { data } = await admin.post("/stacks", { assetIds: loose });
  await self.take("after create");
  await other.take("after create");
  await bystander.take("after create");
  await admin.put(`/stacks/${data.id}`, { primaryAssetId: loose[1] });
  await self.take("after update");
  await admin.delete(`/stacks/${data.id}/assets/${loose[0]}`);
  await self.take("after removing an asset");
  await admin.delete(`/stacks/${data.id}`);
  await self.take("after delete");
  await admin.delete("/stacks", { ids: [] });
  await self.take("after an empty bulk delete");
});

flow("trash empty and restore", async ({ login, client, ids, db, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const mine = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and visibility = 'timeline' and "deletedAt" is null order by id limit 6`);
  const trashRows = () => sql`select status, "deletedAt" is not null as deleted from asset where "ownerId" = ${ids.admin} and status <> 'active' order by id`;
  const duplicates = () => sql`select count(*)::int as n from asset_duplicate_checksum where "ownerId" = ${ids.admin}`;

  await client().post("/trash/empty");
  await client("other").post("/trash/restore");
  const { data: reader } = await admin.post("/api-keys", { name: "reader", permissions: ["asset.read"] });
  await client("other").apiKey(reader.secret).post("/trash/empty");
  const { data: deleter } = await admin.post("/api-keys", { name: "deleter", permissions: ["asset.delete"] });

  // the user's trash is empty, the counts are zero.
  await user.post("/trash/empty");
  await user.swap().post("/trash/restore");

  await admin.delete("/assets", { ids: mine.slice(0, 3) });
  // restoring everything also drops the duplicate tombstones of what came back.
  const [{ checksum }] = await sql`select checksum from asset where id = ${mine[0]}`;
  await sql`insert into asset_duplicate_checksum ("assetId", "ownerId", checksum) values (${mine[0]}, ${ids.admin}, ${checksum}) on conflict do nothing`;
  await other.post("/trash/restore", { ignored: true });
  await db("restored", trashRows());
  await db("tombstones", duplicates());

  await admin.delete("/assets", { ids: mine.slice(3, 6) });
  await client().apiKey(deleter.secret).post("/trash/empty");
  await db("emptied", trashRows());
  await other.post("/trash/empty");
  await other.post("/trash/restore");
  await db("after", trashRows());
  run.record("jobs self", await queuedJobs(run.self));
  run.record("jobs other", await queuedJobs(run.other));
});

// people. fixtures hold named, favourite, unnamed, pet, hidden and identity-less people plus suggestions.
const personId = async (name: string) =>
  (await sql`select "personGroupId" as id from person where name = ${name} order by "personGroupId" limit 1`)[0]?.id as string;
const unnamedPeople = async (owner: string) =>
  assetsOf(sql`select p."personGroupId" as id from person p where p.name = '' and p."ownerId" = ${owner}
    order by (select count(*) from asset_face f where f."personGroupId" = p."personGroupId") desc, p."personGroupId"`);
const facesOf = async (person: string) =>
  assetsOf(sql`select f.id from asset_face f where f."personGroupId" = ${person} and f."deletedAt" is null order by f."assetId", f.id`);
const peopleRows = () =>
  sql`select p.name, p."birthDate"::text as "birthDate", p."isHidden", p."isFavorite", p.color, p.type, p.species,
        p."ownerId", p."thumbnailPath" <> '' as thumbnail,
        (select count(*)::int from asset_face f where f."personGroupId" = p."personGroupId" and f."deletedAt" is null) as faces,
        (select count(*)::int from asset_face f where f."personGroupId" = p."personGroupId" and f."deletedAt" is not null) as "deletedFaces",
        (select array_agg(f."assetId"::text order by f."assetId") from asset_face f where f.id = p."faceAssetId") as "featureAsset",
        p."identityId" is not null as identity,
        (select count(*)::int from face_identity_face l where l."identityId" = p."identityId") as links,
        (select count(*)::int from face_identity_face l where l."identityId" = p."identityId" and l.source = 'manual') as manual,
        (select count(*)::int from person o where o."identityId" = p."identityId") as "sharing"
      from person p order by p.name, p."ownerId", p.type, faces desc`;
const identityRows = () =>
  sql`select i.type, (select count(*)::int from face_identity_face l where l."identityId" = i.id) as links,
        (select count(*)::int from person p where p."identityId" = i.id) as people,
        (select string_agg(p.name, ',' order by p.name) from person p where p."identityId" = i.id) as names,
        i."representativeFaceId" is not null as representative
      from face_identity i order by names nulls first, links desc, people desc`;
const verdictRows = () =>
  sql`select p.name, v.status, v.source, v.distance, v."identityId" = p."identityId" as "sameIdentity", v."actorId" is not null as actor,
        f."assetId", f."personGroupId" is not null as assigned
      from face_person_verdict v left join person p on p."personGroupId" = v."personGroupId"
      join asset_face f on f.id = v."assetFaceId" order by f."assetId", p.name, v.status`;
const groupCount = () => sql`select count(*)::int as groups from person_group`;

flow("people lists", async ({ login, ids }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const carol = await personId("Carol");
  const [carolFace] = await facesOf(carol);
  for (const query of [
    "", "?withHidden=true", "?withHidden=false&size=2", "?size=2&page=2", "?size=3&page=9", "?type=pet", "?type=person&withHidden=true",
    `?closestPersonId=${carol}`, `?closestAssetId=${carolFace}`, `?closestPersonId=${ids.admin}`,
    "?withSharedSpaces=true", "?withSharedSpaces=true&withHidden=true", "?withSharedSpaces=true&size=2&page=2",
    "?withSharedSpaces=true&size=2&page=99", "?withSharedSpaces=true&type=pet", "?withSharedSpaces=true&type=person&withHidden=true",
    "?type=animal", "?size=0", "?size=1001", "?page=0", "?page=abc&size=x", "?withHidden=yes", "?closestAssetId=nope",
  ]) {
    await admin.get(`/people${query}`);
  }
  for (const query of ["", "?withSharedSpaces=true", `?closestPersonId=${carol}`, "?closestAssetId=x"]) {
    await other.get(`/people/statistics${query}`);
    await admin.get(`/people/face-statistics${query}`);
  }
  for (const query of ["", "?name=", "?name=car", "?name=CAR&withHidden=true", "?name=eve&withHidden=true", "?name=eve",
    "?name=car&withSharedSpaces=true", "?name=e&withSharedSpaces=true&withHidden=true", "?name=zzz", "?name=car&withHidden=maybe"]) {
    await admin.get(`/search/person${query}`);
  }
  const user = await login(users.user, "password", "other");
  await user.get("/people?withSharedSpaces=true&withHidden=true");
  await user.get("/people/statistics");
  await user.get("/search/person?name=bob&withSharedSpaces=true");
});

flow("people details", async ({ login, client }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const people = await assetsOf(sql`select "personGroupId" as id from person order by name, "ownerId"`);
  for (const id of people) {
    await admin.get(`/people/${id}`);
    await other.get(`/people/${id}/statistics`);
    await admin.get(`/people/${id}/faces?size=3`);
  }
  const carol = await personId("Carol");
  const faces = await facesOf(carol);
  await admin.get(`/people/${carol}/faces?page=2&size=4`);
  await admin.get(`/people/${carol}/faces?size=101`);
  await admin.get("/people/not-a-uuid");
  await admin.get("/people/00000000-0000-4000-8000-000000000000");
  await admin.get("/people/00000000-0000-4000-8000-000000000000/statistics");
  for (const face of faces.slice(0, 2)) await admin.get(`/people/${carol}/faces/${face}/thumbnail`);
  await other.get(`/people/${carol}/faces/${(await facesOf(await personId("Alice")))[0]}/thumbnail`);
  await admin.get(`/people/${carol}/faces/nope/thumbnail`);
  await admin.get(`/people/nope/faces/${faces[0]}/thumbnail`);
  await admin.get(`/people/${carol}/thumbnail`);

  const [faceAsset] = await assetsOf(sql`select f."assetId" as id from asset_face f join person p on p."personGroupId" = f."personGroupId"
    where p.name = 'Carol' order by f."assetId" limit 1`);
  const [hiddenAsset] = await assetsOf(sql`select f."assetId" as id from asset_face f join person p on p."personGroupId" = f."personGroupId"
    where p.name = 'Eve' order by f."assetId" limit 1`);
  const [unassignedAsset] = await assetsOf(sql`select "assetId" as id from asset_face where "personGroupId" is null order by "assetId" limit 1`);
  for (const asset of [faceAsset, hiddenAsset, unassignedAsset]) await admin.get(`/faces?id=${asset}`);
  await admin.get("/faces");
  await admin.get("/faces?id=bad");
  const user = await login(users.user, "password", "other");
  await user.get(`/faces?id=${faceAsset}`);
  await user.get(`/people/${carol}`);
  await user.get(`/people/${carol}/thumbnail`);
  await client().get(`/people/${carol}`);
});

flow("people edits", async ({ login, ids, db, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const snapshot = async (label: string) => {
    await db(`${label} people`, peopleRows());
    await db(`${label} groups`, groupCount());
    await db(`${label} identities`, identityRows());
    run.record(`${label} jobs self`, await queuedJobs(run.self));
    run.record(`${label} jobs other`, await queuedJobs(run.other));
  };

  await admin.post("/people", {});
  await other.post("/people", { name: "Frank", birthDate: "1970-01-01", isHidden: false, isFavorite: true, color: "12ab34" });
  await admin.post("/people", { name: 1, birthDate: "2999-01-01", color: "blue", isHidden: "no" });
  await admin.post("/people", { birthDate: "not a date" });
  await admin.post("/people", { birthDate: null, color: null, name: "Grace" });
  await snapshot("created");

  const carol = await personId("Carol");
  const dana = await personId("Dana");
  const eve = await personId("Eve");
  const [danaAsset] = await assetsOf(sql`select "assetId" as id from asset_face where "personGroupId" = ${dana} order by "assetId" offset 1 limit 1`);
  await admin.put(`/people/${carol}`, { name: "Carol B", birthDate: "1995-06-07", color: "#abc" });
  await other.patch(`/people/${dana}`, { featureFaceAssetId: danaAsset, isHidden: true });
  await admin.put(`/people/${dana}`, { featureFaceAssetId: ids.admin });
  await admin.put(`/people/${eve}`, { isHidden: false, birthDate: null, isFavorite: true });
  await admin.put(`/people/${eve}`, { birthDate: "2999-12-31" });
  await admin.put("/people/00000000-0000-4000-8000-000000000000", { name: "x" });
  await admin.put("/people", { people: [{ id: carol, name: "Carol C", color: "#000" }, { id: ids.admin, name: "nobody" }, { id: eve }] });
  await admin.put("/people", { people: [{ name: "missing id" }] });
  await snapshot("updated");

  const faces = await facesOf(carol);
  await other.put(`/people/${carol}/representative-face`, { assetFaceId: faces[2] });
  await admin.put(`/people/${carol}/representative-face`, { assetFaceId: (await facesOf(dana))[0] });
  await admin.put(`/people/${carol}/representative-face`, { assetFaceId: "nope" });

  const [created] = await assetsOf(sql`select "personGroupId" as id from person where name = 'Grace'`);
  const [danaFace] = await facesOf(dana);
  const [danaFaceAsset] = await assetsOf(sql`select "assetId" as id from asset_face where id = ${danaFace}`);
  await admin.put(`/people/${created}/reassign`, { data: [{ personId: dana, assetId: danaFaceAsset }] });
  await other.put(`/people/${eve}/reassign`, { data: [{ personId: carol, assetId: ids.admin }] });
  await admin.put(`/people/${eve}/reassign`, { data: [{ personId: "x" }] });
  const [unassigned] = await assetsOf(sql`select id from asset_face where "personGroupId" is null order by "assetId" limit 1`);
  await other.put(`/faces/${unassigned}`, { id: unassigned });
  await admin.put(`/faces/${carol}`, { id: unassigned });
  await admin.put(`/faces/${carol}`, { id: (await facesOf(eve))[0] });
  await snapshot("reassigned");

  const [asset] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and visibility = 'timeline' and "deletedAt" is null order by id limit 1`);
  await admin.post("/faces", { personId: created, assetId: asset, imageWidth: 1000, imageHeight: 800, x: 10, y: 20, width: 100, height: 120 });
  await other.post("/faces", { personId: eve, assetId: asset, imageWidth: 1000, imageHeight: 800, x: 1, y: 2, width: 3, height: 4 });
  await admin.post("/faces", { personId: carol, assetId: asset, imageWidth: 1.5, x: "1" });
  await admin.get(`/faces?id=${asset}`);
  const carolFaces = await facesOf(carol);
  await admin.delete(`/faces/${carolFaces[0]}`, { force: false });
  await other.delete(`/faces/${carolFaces[1]}`, { force: true });
  await admin.delete(`/faces/${carolFaces[2]}`, {});
  await snapshot("faces");

  await admin.delete(`/people/${created}`);
  await other.delete("/people", { ids: [eve, ids.admin] });
  await admin.delete("/people", { ids: [eve] });
  await admin.delete("/people", { ids: [] });
  const user = await login(users.user, "password", "other");
  await user.put(`/people/${carol}`, { name: "hijack" });
  await user.delete(`/people/${carol}`);
  await snapshot("deleted");
});

flow("people merges", async ({ login, ids, db, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const snapshot = async (label: string) => {
    await db(`${label} people`, peopleRows());
    await db(`${label} groups`, groupCount());
    await db(`${label} identities`, identityRows());
    await db(`${label} verdicts`, verdictRows());
    run.record(`${label} jobs self`, await queuedJobs(run.self));
    run.record(`${label} jobs other`, await queuedJobs(run.other));
  };
  const [carol, caroline, dana, alice, bob] = await Promise.all(["Carol", "Caroline", "Dana", "Alice", "Bob"].map(personId));
  const [big, small] = await unnamedPeople(ids.admin);

  await admin.post("/people/merge", { ids: [carol] });
  await admin.post("/people/merge", { ids: [carol, carol] });
  await admin.post("/people/merge", { ids: Array.from({ length: 21 }, () => carol) });
  await admin.post(`/people/${carol}/merge`, { ids: [] });
  await admin.post(`/people/${carol}/merge`, { ids: [carol] });
  await other.post(`/people/${carol}/merge`, { ids: [bob, "00000000-0000-4000-8000-000000000000"] });
  await admin.post(`/people/${ids.admin}/merge`, { ids: [caroline] });
  await admin.post("/people/merge", { ids: [carol, caroline] });
  await snapshot("merged");

  await other.post(`/people/${dana}/merge`, { ids: [small] });
  await admin.post("/people/merge", { ids: [alice, big] });
  await snapshot("merged across identities");

  await admin.post("/people/same-person", { target: { type: "person", id: carol }, sources: [] });
  await admin.post("/people/same-person", { target: { type: "space-person", id: carol }, sources: [{ type: "person", id: dana }] });
  await admin.post("/people/same-person", { target: { type: "person", id: carol }, sources: [{ type: "space-person", id: dana, spaceId: ids.admin }] });
  await admin.post("/people/same-person", { target: { type: "person", id: carol }, sources: [{ type: "person", id: bob }] });
  await other.post("/people/same-person", { target: { type: "person", id: carol }, sources: [{ type: "person", id: dana }, { type: "person", id: carol }] });
  await snapshot("same person");

  await admin.post("/people/detach-profile", { profile: { type: "person", id: alice } });
  await other.post("/people/detach-profile", { profile: { type: "person", id: carol } });
  await admin.post("/people/detach-profile", { profile: { type: "person", id: bob } });
  await admin.post("/people/detach-profile", { profile: { type: "space-person", id: carol } });
  await admin.post("/people/detach-profile", { profile: {} });
  await snapshot("detached");
});

flow("face suggestions", async ({ login, ids, db, config, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const carol = await personId("Carol");
  const [first, second, third, near, rejected] = await assetsOf(sql`select v."assetFaceId" as id from face_person_verdict v
    order by v.status = 'rejected', v.distance < 0.5, v.distance`);
  await admin.get(`/people/${carol}/face-suggestions`);
  await other.get(`/people/${carol}/face-suggestions?size=1&page=2`);
  await admin.get(`/people/${carol}/face-suggestions?size=0`);
  await admin.get(`/people/${await personId("Alice")}/face-suggestions`);
  await admin.post(`/people/${carol}/face-suggestions/${first}/confirm`);
  await other.post(`/people/${carol}/face-suggestions/${first}/confirm`);
  await admin.post(`/people/${carol}/face-suggestions/${near}/confirm`);
  await admin.post(`/people/${carol}/face-suggestions/${second}/reject`);
  await other.post(`/people/${carol}/face-suggestions/${third}/ignore`);
  await admin.post(`/people/${carol}/face-suggestions/${rejected}/dismiss`);
  await admin.post(`/people/${carol}/face-suggestions/nope/confirm`);
  await admin.get(`/people/${carol}/face-suggestions`);
  await db("verdicts", verdictRows());
  await db("people", peopleRows());
  run.record("jobs self", await queuedJobs(run.self));
  run.record("jobs other", await queuedJobs(run.other));
  const user = await login(users.user, "password", "other");
  await user.get(`/people/${carol}/face-suggestions`);
  await config((c) => (c.machineLearning.facialRecognition.suggestions = { enabled: false, maxDistance: 0.7 }));
  await admin.get(`/people/${carol}/face-suggestions`);
  await admin.post(`/people/${carol}/face-suggestions/${third}/confirm`);
});

flow("person timeline", async ({ login, ids }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const [carol, dana, alice] = await Promise.all(["Carol", "Dana", "Alice"].map(personId));
  const base = `/timeline/buckets?withSharedSpaces=true`;
  for (const people of [[`person:${carol}`], [carol], [`person:${carol}`, `person:${alice}`], [`person:${dana}`], [`person:${ids.admin}`], [`space-person:${carol}`]]) {
    const query = people.map((p) => `personIds=${encodeURIComponent(p)}`).join("&");
    await admin.get(`${base}&${query}`);
    await other.get(`/timeline/buckets?${query}`);
  }
  const owned = `/timeline/buckets?userId=${ids.admin}&visibility=timeline&withSharedSpaces=true&withPartners=true`;
  const { data } = await admin.get(`${owned}&personIds=person:${carol}`);
  await other.get(`${owned}&personIds=${carol}&personIds=person:${dana}`);
  for (const bucket of Array.isArray(data) ? data.slice(0, 2) : []) {
    await other.get(`/timeline/bucket?userId=${ids.admin}&visibility=timeline&withSharedSpaces=true&personIds=person:${carol}&timeBucket=${bucket.timeBucket}`);
  }
});

// search. the mock provider answers clip text encoding like the machine learning server.

const embeddedAssets = () =>
  assetsOf(sql`select a.id from asset a join smart_search s on s."assetId" = a.id where a."deletedAt" is null and a.visibility = 'timeline' order by a.id limit 2`);
const unembeddedAsset = async () =>
  (await assetsOf(sql`select a.id from asset a left join smart_search s on s."assetId" = a.id where s."assetId" is null and a."deletedAt" is null and a.visibility = 'timeline' order by a.id limit 1`))[0];

flow("search metadata", async ({ login, ids }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const [some] = await assetsOf(sql`select id from asset where "deletedAt" is null order by id limit 1`);
  const hex = (await sql`select encode(checksum, 'hex') as id from asset where id = ${some}`)[0].id;
  const carol = await personId("Carol");
  for (const body of [
    {}, { size: 5 }, { size: 5, page: 2 }, { size: 3, page: 999 }, { size: 4, order: "asc" },
    { city: "Paris", withExif: true, size: 5 }, { city: null, size: 3 }, { city: "", size: 3 }, { country: "Japan", make: "FUJIFILM", rating: 3 },
    { rating: null, size: 3, withExif: true }, { state: "Kyoto", model: "X-T5", lensModel: "XF18-55mmF2.8-4 R LM OIS", size: 3 },
    { isFavorite: true, type: "VIDEO" }, { visibility: "archive" }, { visibility: "hidden", withDeleted: true, size: 5 },
    { visibility: "locked" }, { trashedAfter: "2019-01-01T00:00:00Z" }, { trashedBefore: "2030-01-01T00:00:00.000+02:00", size: 3 },
    { isOffline: false, size: 3 }, { isOffline: true },
    { takenAfter: "2020-01-01T00:00:00Z", takenBefore: "2021-01-01T12:30:00.123456Z" }, { createdAfter: "2026-01-10T00:00:00Z", size: 3 },
    { createdBefore: "2026-01-02T00:00:00Z" }, { updatedAfter: "2000-01-01T00:00:00Z", size: 2 }, { updatedBefore: "2000-01-01T00:00:00Z" },
    { description: "café" }, { description: "100%" }, { description: "  fun_  " }, { originalFileName: "img_same", size: 5 },
    { originalFileName: "_1" }, { originalPath: "fixtures", size: 2 }, { ocr: "imora café" }, { ocr: "line 3" },
    { tagIds: [ids.parentTag] }, { tagIds: [ids.childTag] }, { tagIds: [ids.parentTag, ids.childTag] }, { tagIds: null, size: 3 }, { tagIds: [] , size: 2 },
    { albumIds: [ids.fixtureAlbum], size: 5 }, { albumIds: [ids.fixtureAlbum, ids.album] }, { albumIds: [ids.admin] },
    { personIds: [ids.personA], size: 5 }, { personIds: [ids.personA, ids.personB] }, { personIds: [ids.personA, ids.personA] },
    { personIds: [`person:${carol}`], size: 5 }, { personIds: [ids.personA], withSharedSpaces: true, size: 5 },
    { personIds: [`person:${ids.admin}`] }, { personIds: [`space-person:${carol}`] },
    { withPeople: true, size: 3 }, { withStacked: false, size: 5 }, { isMotion: true }, { isMotion: false, size: 2 },
    { isEncoded: false, size: 2 }, { isEncoded: true }, { isNotInAlbum: true, size: 3 }, { isInAlbum: true, size: 3 },
    { isNotInAlbum: true, albumIds: [ids.fixtureAlbum], size: 3 },
    { checksum: hex }, { checksum: `${hex.slice(0, 7)}zz` }, { checksum: "AAECAwQFBgcICQoLDA0ODxAREhM=" }, { checksum: "" },
    { id: some }, { libraryId: null, size: 2 }, { libraryId: ids.admin }, { ownerId: ids.user, size: 3 }, { encodedVideoPath: "x" },
    { spaceId: ids.admin }, { spacePersonIds: [ids.admin] }, { spaceId: ids.admin, withSharedSpaces: true },
    { withDeleted: true, withSharedSpaces: true }, { withSharedSpaces: true, size: 3 },
    { filter: {} }, { filter: { isFavorite: { eq: true } } }, { orderBy: { field: "rating" } }, { cursor: "abc" },
    { filter: {}, city: "Paris" }, { size: 0 }, { page: 0 }, { type: "x" },
  ]) {
    await admin.post("/search/metadata", body);
  }
  await other.post("/search/metadata", { withExif: true, withPeople: true, size: 10, page: 3 });
  const user = await login(users.user, "password", "other");
  await user.post("/search/metadata", { size: 5 });
  await user.post("/search/metadata", { albumIds: [ids.fixtureAlbum], size: 5 });
  await user.post("/search/metadata", { visibility: "locked" });
});

flow("search statistics and random", async ({ login, ids, client }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  for (const body of [
    {}, { isFavorite: true }, { visibility: "locked" }, { visibility: "hidden" }, { albumIds: [ids.fixtureAlbum] }, { personIds: [ids.personA] },
    { description: "café" }, { withDeleted: true }, { trashedAfter: "2000-01-01T00:00:00Z" }, { tagIds: null }, { filter: {} }, { size: 3 },
    { spaceId: ids.admin }, { city: "Kyoto", rating: 2 },
  ]) {
    await other.post("/search/statistics", body);
  }
  for (const body of [{}, { size: 3 }, { size: 5, city: "Paris" }, { size: 1000, visibility: "archive" }, { visibility: "locked" }, { filter: {} },
    { albumIds: [ids.fixtureAlbum], size: 4 }, { withPeople: true, size: 2 }, { size: 1001 }, { personIds: [ids.personA] }]) {
    await admin.post("/search/random", body);
  }
  const { data } = await admin.post("/api-keys", { name: "reader", permissions: ["asset.read"] });
  const reader = client().apiKey(data.secret);
  await reader.post("/search/statistics", {});
  await reader.swap().post("/search/random", { size: 1 });
});

flow("search large assets", async ({ login, ids }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  for (const query of ["", "?size=3", "?size=3&minFileSize=12000", "?minFileSize=999999999", "?size=0", "?size=1001", "?size=abc",
    "?minFileSize=-1", "?minFileSize=1.5", "?isFavorite=true", "?city=Paris&size=2", "?city=Paris&city=Kyoto", "?visibility=archive&size=2",
    "?visibility=locked", `?ownerId=${ids.user}&size=2`, "?personIds=x", "?withExif=true", `?libraryId=${ids.admin}`]) {
    await other.post(`/search/large-assets${query}`);
  }
  await admin.post("/search/large-assets?size=2", { size: 900 });
});

flow("smart search", async ({ login, ids, config }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const [embedded] = await embeddedAssets();
  const missing = await unembeddedAsset();
  const carol = await personId("Carol");
  for (const body of [
    { query: "beach" }, { query: "a cat on a mountain", size: 5 }, { query: "  city lights  ", size: 3, page: 2 }, { query: "beach", size: 4, page: 400 },
    { query: "mountain", order: "asc", size: 5 }, { query: "mountain", order: "desc", size: 5, page: 2 }, { query: "cat", withExif: true, size: 2 },
    { query: "beach", city: "Paris", rating: 2, size: 5 }, { query: "beach", rating: null, size: 3 }, { query: "beach", tagIds: null, size: 3 },
    { query: "beach", tagIds: [ids.parentTag] }, { query: "cat", personIds: [ids.personA, ids.personB] }, { query: "cat", personIds: [`person:${carol}`] },
    { query: "cat", personIds: [`person:${ids.admin}`] }, { query: "city", albumIds: [ids.fixtureAlbum], size: 5 }, { query: "city", albumIds: [ids.admin] },
    { query: "beach", visibility: "archive" }, { query: "beach", visibility: "locked" }, { query: "beach", language: "fr", size: 2 },
    { query: "beach", isFavorite: true, type: "IMAGE", size: 3 }, { query: "beach", takenAfter: "2022-01-01T00:00:00Z", size: 3 },
    { query: "beach", isNotInAlbum: true, size: 2 }, { query: "beach", withSharedSpaces: true, size: 2 }, { query: "beach", spaceId: ids.admin },
    { query: "beach", withDeleted: true, withSharedSpaces: true }, { query: "beach", spacePersonIds: [ids.admin] },
    { queryAssetId: embedded, size: 5 }, { queryAssetId: missing }, { queryAssetId: ids.admin }, { query: "" }, {}, { query: "   " },
    { query: "beach", filter: {} }, { query: "beach", size: 0 },
  ]) {
    await admin.post("/search/smart", body);
  }
  await other.post("/search/smart", { query: "beach", withExif: true, size: 10 });
  await config((c) => (c.machineLearning.clip.maxDistance = 0.9));
  await admin.post("/search/smart", { query: "beach", size: 5 });
  await admin.post("/search/smart", { query: "beach", order: "asc", size: 5 });
  await config((c) => (c.machineLearning.clip.enabled = false));
  await other.post("/search/smart", { query: "beach" });
});

flow("smart search facets", async ({ login, ids, config }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const [embedded] = await embeddedAssets();
  const carol = await personId("Carol");
  for (const body of [
    { query: "beach" }, { query: "cat", country: "France" }, { query: "cat", country: "France", city: "Paris" }, { query: "cat", country: null },
    { query: "mountain", make: "Apple", model: "iPhone 16 Pro" }, { query: "mountain", rating: 3 }, { query: "mountain", rating: null },
    { query: "beach", type: "VIDEO" }, { query: "beach", isFavorite: false }, { query: "beach", isInAlbum: true }, { query: "beach", isNotInAlbum: true },
    { query: "beach", takenAfter: "2021-01-01T00:00:00Z", takenBefore: "2024-01-01T00:00:00Z" }, { query: "beach", personIds: [ids.personA] },
    { query: "beach", personIds: [`person:${carol}`] }, { query: "beach", tagIds: [ids.parentTag] }, { query: "beach", tagIds: null },
    { query: "beach", albumIds: [ids.fixtureAlbum] }, { queryAssetId: embedded }, { query: "beach", personIds: [`person:${ids.admin}`] },
    { query: "beach", spaceId: ids.admin }, { query: "beach", withSharedSpaces: true }, {}, { query: "beach", visibility: "locked" },
  ]) {
    await admin.post("/search/smart/facets", body);
  }
  await config((c) => (c.machineLearning.clip.maxDistance = 0.9));
  await other.post("/search/smart/facets", { query: "cat" });
});

flow("explore and places", async ({ login }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  await admin.get("/search/explore");
  await other.get("/search/cities");
  for (const query of ["?name=paris", "?name=PARÍS", "?name=kyo", "?name=reykjavik", "?name=", "", "?name=a&name=b", "?name=zzzzzz"]) {
    await admin.get(`/search/places${query}`);
  }
  const user = await login(users.user, "password", "other");
  await user.get("/search/explore");
  await user.get("/search/cities");
});

flow("search suggestions", async ({ login, ids }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const carol = await personId("Carol");
  for (const query of [
    "?type=country", "?type=country&includeNull=true", "?type=state&country=France", "?type=city", "?type=city&country=Japan",
    "?type=city&state=Kyoto", "?type=camera-make", "?type=camera-model&make=Apple", "?type=camera-lens-model&model=X-T5",
    "?type=camera-make&isFavorite=true", "?type=city&rating=3", `?type=country&personIds=${ids.personA}`, `?type=country&personIds=person:${carol}`,
    `?type=country&tagIds=${ids.parentTag}`, "?type=country&mediaType=VIDEO", "?type=country&takenAfter=2022-01-01T00:00:00Z",
    "?type=country&takenBefore=2021-01-01T00:00:00Z", `?type=city&albumId=${ids.fixtureAlbum}`, `?type=city&albumId=${ids.admin}`,
    "?type=country&isNotInAlbum=true", "?type=country&isInAlbum=true", `?type=make&ownerId=${ids.user}`, `?type=country&ownerId=${ids.user}`,
    "?type=country&withSharedSpaces=true", `?type=country&spaceId=${ids.admin}`, "?type=nope", "",
  ]) {
    await admin.get(`/search/suggestions${query}`);
  }
  for (const query of ["", "?takenAfter=2022-01-01T00:00:00Z", "?takenBefore=2021-01-01T00:00:00Z", "?withSharedSpaces=true", `?spaceId=${ids.admin}`]) {
    await other.get(`/search/suggestions/tags${query}`);
  }
  for (const query of [
    "", "?country=France", "?country=France&city=Paris", "?make=Apple", `?personIds=${ids.personA}`, `?personIds=person:${carol}`,
    `?tagIds=${ids.childTag}`, "?rating=4", "?mediaType=IMAGE", "?isFavorite=true", "?isFavorite=false", "?isInAlbum=true", "?isNotInAlbum=true",
    `?albumId=${ids.fixtureAlbum}`, `?albumId=${ids.fixtureAlbum}&country=Japan`, "?takenAfter=2023-01-01T00:00:00Z",
    `?ownerId=${ids.user}`, "?withSharedSpaces=true", `?spaceId=${ids.admin}`, "?rating=0",
  ]) {
    await admin.get(`/search/suggestions/filters${query}`);
  }
  const user = await login(users.user, "password", "other");
  await user.get("/search/suggestions?type=country");
  await user.get(`/search/suggestions/filters?albumId=${ids.fixtureAlbum}`);
  await user.get("/search/suggestions/tags");
});

// memories. gallery's nightly job wrote the fixtures, the flows read and edit them.

const memoryRows = () =>
  sql`select m.id, m."ownerId", m.type, m.data, m."isSaved", m."memoryAt", m."seenAt", m."showAt", m."hideAt", m."deletedAt",
        m."createdAt" = m."updatedAt" as untouched,
        coalesce((select array_agg(ma."assetId" order by ma."assetId") from memory_asset ma where ma."memoriesId" = m.id), '{}') as assets
      from memory m order by m."memoryAt", m.id`;
const memoryIds = async (where = sql`true`) =>
  (await sql`select id from memory where ${where} order by "memoryAt", id`).map((row: { id: string }) => row.id);

flow("notifications", async ({ login, client, ids, db, config, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const notificationRows = () =>
    sql`select u.email, n.title, n.level, n.type, n.description, n.data, n."readAt" is not null as read, n."deletedAt" is not null as deleted
      from notification n join "user" u on u.id = n."userId" where n.title like 'flow %' order by n.title`;

  await admin.post("/admin/notifications", { userId: ids.admin, title: "flow a", description: "World", data: { albumId: "x", n: 1 } });
  await other.post("/admin/notifications", { userId: ids.user, title: "flow b", level: "warning", type: "SystemMessage", readAt: null });
  await admin.post("/admin/notifications", { userId: ids.admin, title: "flow c", description: null, level: "error" });
  await user.post("/admin/notifications", { userId: ids.user, title: "flow not admin" });
  await admin.post("/admin/notifications", { level: "x", type: "y", title: 1, description: 2, data: [], readAt: "z", userId: "u" });
  await other.post("/admin/notifications", {});
  const { data: reader } = await admin.post("/api-keys", { name: "reader", permissions: ["notification.read"] });
  await client("other").apiKey(reader.secret).post("/admin/notifications", { userId: ids.admin, title: "flow key" });
  await client("other").apiKey(reader.secret).get("/notifications?unread=true");
  await db("created", notificationRows());

  await admin.get("/notifications");
  for (const query of ["?unread=true", "?unread=false", "?level=error", "?type=Custom", "?level=info&type=Custom&unread=true", "?unread=maybe&level=x&id=y", "?type=AlbumInvite"]) {
    await other.get(`/notifications${query}`);
  }
  await user.get("/notifications");
  const [a, c] = (await sql`select id from notification where title in ('flow a', 'flow c') order by title`).map((row: { id: string }) => row.id);

  await admin.get(`/notifications/${a}`);
  await user.get(`/notifications/${a}`);
  await other.get("/notifications/x");
  await admin.put(`/notifications/${a}`, { readAt: "2026-01-02T03:04:05.678Z" });
  await other.put(`/notifications/${a}`, { readAt: null });
  await admin.put(`/notifications/${a}`, {});
  await admin.put(`/notifications/${a}`, { readAt: "yesterday" });
  await user.put(`/notifications/${a}`, { readAt: null });
  await other.put("/notifications", { ids: [a, c], readAt: "2026-01-02T03:04:05+02:00" });
  await admin.put("/notifications", { ids: [] });
  await admin.put("/notifications", { ids: ["x", 1], readAt: 5 });
  await admin.put("/notifications", { ids: [a] });
  await user.put("/notifications", { ids: [a], readAt: null });
  await db("updated", notificationRows());
  await admin.get("/notifications?unread=true");

  await other.delete(`/notifications/${c}`);
  await admin.get(`/notifications/${c}`);
  await other.put(`/notifications/${c}`, { readAt: null });
  await user.delete(`/notifications/${a}`);
  await admin.delete("/notifications", { ids: [] });
  await admin.delete("/notifications", { ids: ["x"] });
  await user.delete("/notifications", { ids: [a] });
  await other.delete("/notifications", { ids: [a] });
  await admin.get("/notifications");
  await db("deleted", notificationRows());

  // the email templates, with samples, custom templates and the stored ones.
  const custom = `Hi {displayName} & {recipientName} <b>{albumName}</b> from {senderName} at {baseUrl}/{albumId}, {unknown} {{password}} {username}\nsecond {line}${"é".repeat(90)}`;
  for (const name of ["welcome", "album-invite", "album-update", "test", "nope"]) {
    await admin.post(`/admin/notifications/templates/${name}`, { template: "" });
    await other.post(`/admin/notifications/templates/${name}`, { template: custom });
  }
  await config((c) => {
    c.server.externalDomain = "https://photos.example.com";
    c.templates.email.welcomeTemplate = "Welcome {displayName}, sign in as {username} with {password}.";
    c.templates.email.albumInviteTemplate = "{senderName} invited {recipientName} to {albumName}";
  });
  for (const name of ["welcome", "album-invite", "album-update"]) await admin.post(`/admin/notifications/templates/${name}`, { template: "" });
  await admin.post("/admin/notifications/templates/welcome", {});
  await other.post("/admin/notifications/templates/welcome", { template: 1 });
  await user.post("/admin/notifications/templates/welcome", { template: "" });

  // test emails: a refused connection, then the mock provider's smtp sink.
  await fetch(`${oidc}/smtp/messages?clear`);
  const smtp = { enabled: true, from: "Imora Flow <noreply@imora.local>", replyTo: "replies@imora.local", transport: { host: "127.0.0.1", port: 1, username: "", password: "", ignoreCert: false, secure: false } };
  await admin.post("/admin/notifications/test-email", smtp);
  await other.post("/admin/notifications/test-email", { ...smtp, transport: { ...smtp.transport, port: 10025 } });
  await admin.post("/admin/notifications/test-email", { ...smtp, transport: { ...smtp.transport, port: 10025, username: "user", password: "secret" } });
  await admin.post("/admin/notifications/test-email", {});
  await other.post("/admin/notifications/test-email", { ...smtp, from: 1, transport: { host: 2 } });
  await user.post("/admin/notifications/test-email", smtp);
  run.record("mails", await (await fetch(`${oidc}/smtp/messages?clear`)).json());
});

flow("memories read", async ({ login, ids, client, config }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const today = new Date().toISOString().slice(0, 10);
  const lastWeek = new Date(Date.now() - 9 * 86_400_000).toISOString().slice(0, 10);
  for (const query of [
    "", "?order=desc&isUpcoming=false", "?order=asc", "?order=random", "?isUpcoming=true", "?isUpcoming=false&isSaved=true",
    "?isSaved=false", "?isTrashed=true", "?type=rule", "?type=on_this_day&order=asc", `?for=${today}`, `?for=${lastWeek}`,
    `?for=${today}&isUpcoming=true`, "?size=2", "?size=2&page=2", "?size=3&page=99", "?page=2", "?size=1&order=asc",
    "?for=2024-13-01&size=0&page=1.5&order=x&type=y&id=nope&isSaved=yes", "?for=2024-01-01T00:00:00Z&size=", "?size=99999999999999999",
    "?isUpcoming=1&isTrashed=TRUE", "?for=2024-02-29", "?for=2023-02-29",
  ]) {
    await admin.get(`/memories${query}`);
    if (!query.includes("random")) await other.get(`/memories/statistics${query}`);
  }
  const [first, second] = await memoryIds(sql`"ownerId" = ${ids.admin} and "deletedAt" is null`);
  const [trashed] = await memoryIds(sql`"deletedAt" is not null`);
  const [theirs] = await memoryIds(sql`"ownerId" = ${ids.user}`);
  for (const id of [first, second, trashed, theirs, ids.admin, "nope"]) {
    await admin.get(`/memories/${id}`);
    await other.get(`/memories?id=${id}`);
  }
  // the other user reads their own, and the admin's through the partner share.
  const user = await login(users.user, "password", "other");
  await user.get("/memories");
  await user.get("/memories/statistics");
  await user.get(`/memories/${theirs}`);
  await user.get(`/memories/${first}`);
  // type switches: the admin turns one off, the user turns another off.
  await config((c) => (c.memories = { ...c.memories, types: { recent_trip: false }, birthday: false }));
  await admin.get("/memories");
  await sql`insert into user_metadata ("userId", key, value) values (${ids.admin}, 'preferences', ${{ memories: { types: { on_this_day: false } } }})
    on conflict ("userId", key) do update set value = excluded.value`;
  await admin.get("/memories?order=asc");
  await other.get("/memories/statistics");
  const { data } = await admin.post("/api-keys", { name: "viewer", permissions: ["memory.read"] });
  const viewer = client().apiKey(data.secret);
  await viewer.get("/memories?size=1");
  await viewer.swap().get("/memories/statistics");
  await viewer.get(`/memories/${first}`);
});

flow("memories write", async ({ login, ids, db }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const mine = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and visibility = 'timeline' and "deletedAt" is null order by "localDateTime", id limit 4`);
  const [theirs] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.user} and "deletedAt" is null order by id limit 1`);
  const [locked] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and visibility = 'locked' and "deletedAt" is null order by id limit 1`);
  for (const body of [
    {}, { type: "on_this_day", data: {}, memoryAt: "2024-01-01T00:00:00Z" }, { type: "on_this_day", data: { year: 99 }, memoryAt: "2024-01-01T00:00:00Z" },
    { type: "on_this_day", data: [1], memoryAt: "2024", assetIds: ["x"], isSaved: 1, seenAt: null }, { type: "rule", data: null, memoryAt: 5 },
    { type: "on_this_day", data: { year: 2000 }, memoryAt: "2024" }, { type: "nope", data: {}, memoryAt: "2024-01-01T00:00:00Z" },
  ]) {
    await admin.post("/memories", body);
  }
  const created = await admin.post("/memories", {
    type: "on_this_day",
    data: { year: 2023, extra: { nested: [1, 2.5, "x"] } },
    memoryAt: "2023-09-27T12:34:56.789123+02:00",
    assetIds: [mine[1], mine[0], mine[1], theirs, locked, ids.admin],
    showAt: "2026-01-01T00:00:00Z",
    hideAt: "2030-01-01T00:00:00Z",
  });
  const rule = await other.post("/memories", {
    type: "rule",
    data: { ruleId: "recent_trip", title: "Custom title", subtitle: 3, context: { placeLabel: "Paris" } },
    memoryAt: "2026-09-01T00:00:00.000Z",
    isSaved: true,
    seenAt: "2026-09-02T10:00:00Z",
  });
  const empty = await admin.post("/memories", { type: "rule", data: {}, memoryAt: "2026-08-31T00:00:00Z", assetIds: [] });
  const id = created.data?.id ?? ids.admin;
  const ruleId = rule.data?.id ?? ids.admin;
  await admin.get(`/memories/${id}`);
  await other.get(`/memories/${ruleId}`);
  await admin.get(`/memories/${empty.data?.id ?? ids.admin}`);

  for (const body of [{}, { isSaved: "x", foo: 1 }, { seenAt: null }, { isSaved: true }, { seenAt: "2026-09-26T08:00:00.5Z" },
    { memoryAt: "2020-02-29T23:59:59+01:00", isSaved: false }]) {
    await admin.put(`/memories/${id}`, body);
  }
  await other.patch(`/memories/${ruleId}`, { isSaved: false });
  await admin.put(`/memories/${ids.admin}`, { isSaved: true });

  await admin.put(`/memories/${id}/assets`, { ids: [mine[2], mine[0], theirs, locked, mine[2]] });
  await other.put(`/memories/${id}/assets`, { ids: [] });
  await admin.put(`/memories/${id}/assets`, { ids: ["x"] });
  await admin.delete(`/memories/${id}/assets`, { ids: [mine[0], mine[3], theirs] });
  await other.delete(`/memories/${id}/assets`, { ids: [mine[3]] });
  await admin.put(`/memories/${ids.admin}/assets`, { ids: [mine[0]] });

  // someone else's memory: reading goes through, editing does not.
  const user = await login(users.user, "password", "other");
  await user.put(`/memories/${id}`, { isSaved: true });
  await user.put(`/memories/${id}/assets`, { ids: [theirs] });
  await user.delete(`/memories/${id}/assets`, { ids: [mine[1]] });
  await user.delete(`/memories/${id}`);
  await db("memories after edits", memoryRows());

  await admin.delete(`/memories/${ruleId}`);
  await other.delete(`/memories/${ruleId}`);
  await admin.delete(`/memories/nope`);
  await admin.get("/memories?order=asc");
  await db("memories after delete", memoryRows());
});

// the mobile sync stream: a first sync, acks, what changed since, partner backfills and resets.
const ALL_SYNC_TYPES = [
  "AuthUsersV1", "UsersV1", "PartnersV1", "AssetsV2", "StacksV1", "PartnerAssetsV2", "PartnerStacksV1", "AlbumAssetsV2",
  "AlbumsV1", "AlbumsV2", "AlbumUsersV1", "AlbumToAssetsV1", "AssetExifsV1", "AlbumAssetExifsV1", "AssetOcrV1",
  "PartnerAssetExifsV1", "PeopleV1", "AssetFacesV2", "UserMetadataV1", "AssetMetadataV1", "AssetEditsV1", "MemoriesV1",
  "MemoryToAssetsV1",
];
const SPACE_SYNC_TYPES = [
  "SharedSpacesV1", "SharedSpaceMembersV1", "SharedSpaceAssetsV1", "SharedSpaceAssetExifsV1", "SharedSpaceToAssetsV1",
  "LibrariesV1", "LibraryAssetsV1", "LibraryAssetExifsV1", "SharedSpaceLibrariesV1", "SharedSpaceAlbumsV1",
  "SharedSpaceAlbumLinksV1", "SharedSpaceAlbumFoldersV1", "SharedSpaceAlbumToAssetsV1", "SharedSpaceAlbumAssetsV1",
  "SharedSpaceAlbumAssetExifsV1", "SharedSpaceAlbumHiddensV1",
];
// the last ack of each type in a stream, what the app sends back.
const lastAcks = (lines: any[]) => {
  const byType = new Map<string, string>();
  for (const line of lines ?? []) byType.set(line.ack.split("|")[0], line.ack);
  return [...byType.values()];
};
const checkpointRows = () =>
  sql`select c.type, c.ack from session_sync_checkpoint c join session s on s.id = c."sessionId" join "user" u on u.id = s."userId"
      where u.email = 'user@imora.local' order by c.type`;

flow("sync stream", async ({ login, client, db, ids }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  const other = user.swap();
  const { data: key } = await admin.post("/api-keys", { name: "sync", permissions: ["all"] });
  await client().apiKey(key.secret).post("/sync/stream", { types: ["AssetsV2"] });
  await client().apiKey(key.secret).get("/sync/ack");

  // a deprecated type after one that already wrote lines leaves gallery's response hanging, so
  // only a deprecated type that comes first is compared.
  for (const body of [undefined, {}, { types: "AssetsV2" }, { types: ["Nope", 5], reset: "yes" }, { types: ["AssetsV1"] }, { types: [] }]) {
    await user.post("/sync/stream", body);
  }
  const upstream = await user.post("/sync/stream", { types: ALL_SYNC_TYPES });
  const fork = await other.post("/sync/stream", { types: [...ALL_SYNC_TYPES, ...SPACE_SYNC_TYPES] });

  for (const body of [undefined, { acks: "x" }, { acks: [1] }, { acks: ["Nope|x"] }, { acks: [] }]) {
    await user.post("/sync/ack", body);
  }
  await user.post("/sync/ack", { acks: lastAcks(fork.data) });
  await other.get("/sync/ack");
  await db("checkpoints after acks", checkpointRows());
  await user.post("/sync/stream", { types: [...ALL_SYNC_TYPES, ...SPACE_SYNC_TYPES] });

  // changes since the acks, and a partner whose photos backfill.
  const [owner] = await sql`select id from "user" where email = 'user@imora.local'`;
  const [adminUser] = await sql`select id from "user" where email = 'admin@imora.local'`;
  const [asset] = await sql`select id from asset where "ownerId" = ${owner.id} and "deletedAt" is null order by id limit 1`;
  await other.put(`/assets/${asset.id}`, { isFavorite: true, description: "synced" });
  const { data: album } = await other.post("/albums", { albumName: "Sync", assetIds: [asset.id] });
  await sql`insert into partner ("sharedById", "sharedWithId", "inTimeline") values (${adminUser.id}, ${owner.id}, true) on conflict do nothing`;
  await sql`update person set name = 'Synced' where "ownerId" = ${owner.id} and "personGroupId" = (select "personGroupId" from person where "ownerId" = ${owner.id} order by "personGroupId" limit 1)`;
  const changed = await user.post("/sync/stream", { types: [...ALL_SYNC_TYPES, ...SPACE_SYNC_TYPES] });
  await other.post("/sync/ack", { acks: lastAcks(changed.data) });
  await other.delete(`/albums/${album.id}`);
  await user.post("/sync/stream", { types: ALL_SYNC_TYPES });

  // resets: a delete of some acks, a reset ack, a pending reset, and a complete ack too old to trust.
  await other.delete("/sync/ack", { types: ["AssetV2", "Nope"] });
  await other.delete("/sync/ack", { types: ["AssetV2", "UserV1"] });
  await db("checkpoints after a partial delete", checkpointRows());
  await user.post("/sync/ack", { acks: ["AssetV2|x", "SyncResetV1", "Nope"] });
  await db("checkpoints after a reset ack", checkpointRows());
  await sql`update session set "isPendingSyncReset" = true where "userId" = ${owner.id}`;
  await other.post("/sync/stream", { types: ["UsersV1"] });
  await other.post("/sync/stream", { types: ["UsersV1"], reset: true });
  await user.post("/sync/ack", { acks: ["SyncCompleteV1|01890000-0000-7000-8000-000000000000"] });
  await other.post("/sync/stream", { types: ["UsersV1"] });
  await user.delete("/sync/ack");
  await db("checkpoints after deleting all", checkpointRows());
  await sql`delete from partner where "sharedById" = ${adminUser.id} and "sharedWithId" = ${owner.id}`;
  void ids;
});

// a gallery session for setup steps nobody compares, gallery alone serves shared spaces. rows one
// statement creates share a millisecond and get uuid v7 ids in no set order, so every step creates
// one row per user and waits a little after it.
async function galleryAs(email: string) {
  const login = await fetch(`${servers.gallery}/api/auth/login`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ email, password: "password" }),
  });
  const { accessToken } = await login.json();
  return async (method: string, path: string, body?: unknown) => {
    const response = await fetch(`${servers.gallery}/api${path}`, {
      method,
      headers: { authorization: `Bearer ${accessToken}`, "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const text = await response.text();
    await Bun.sleep(5);
    if (!response.ok) throw new Error(`setup ${method} ${path}: ${response.status} ${text}`);
    return text ? JSON.parse(text) : undefined;
  };
}

const spaceCheckpointRows = () =>
  sql`select u.email, c.type, c.ack from session_sync_checkpoint c join session s on s.id = c."sessionId" join "user" u on u.id = s."userId"
      order by u.email, s."createdAt", c.type`;

flow("sync spaces", async ({ login, db, ids, expect }) => {
  const owner = await galleryAs(users.admin);
  const member = await galleryAs(users.user);
  const step = async (query: Promise<unknown>) => {
    await query;
    await Bun.sleep(5);
  };
  const pick = async (query: Promise<any[]>) => (await query).map((row) => row.id as string);
  const assets = (ownerId: string, visibility: string, trashed: boolean, limit: number) =>
    pick(sql`select id from asset where "ownerId" = ${ownerId} and visibility = ${visibility} and ("deletedAt" is not null) = ${trashed}
      and type = 'IMAGE' order by id limit ${limit}`);
  const mine = await assets(ids.admin, "timeline", false, 8);
  const [archived] = await assets(ids.admin, "archive", false, 1);
  const [hidden] = await assets(ids.admin, "hidden", false, 1);
  const [locked] = await assets(ids.admin, "locked", false, 1);
  const [trashed] = await assets(ids.admin, "timeline", true, 1);
  const theirs = await assets(ids.user, "timeline", false, 3);
  // videos carry a duration, which the space and library asset streams write as `HH:MM:SS.ffffff`.
  const videos = await pick(sql`select id from asset where "ownerId" = ${ids.admin} and type = 'VIDEO' and visibility = 'timeline'
    and "deletedAt" is null order by id limit 2`);
  await step(sql`update asset set duration = 363723004 where id = ${videos[1]}`);
  const missing = (lines: any, types: string[]) => types.filter((type) => !lines?.some?.((line: any) => line.type === type));
  const expectTypes = (label: string, lines: any, types: string[]) => expect(`${label} has every type`, !missing(lines, types).length, missing(lines, types));

  // libraries have no api here, their rows and assets go in directly.
  const library = async (name: string, ownerId: string, assetIds: string[]) => {
    const [row] = await sql`insert into library (name, "ownerId", "importPaths", "exclusionPatterns") values (${name}, ${ownerId}, '{}', '{}') returning id`;
    await Bun.sleep(5);
    for (const id of assetIds) await step(sql`update asset set "libraryId" = ${row.id} where id = ${id}`);
    return row.id as string;
  };
  const laterLibrary = await library("Later", ids.admin, [mine[7]]);
  const sharedLibrary = await library("Shared", ids.admin, [mine[6], archived, hidden, locked, trashed, videos[1]]);
  await library("Own", ids.user, [theirs[2]]);
  // the library exif backfill replays rows up to the newest exif the user synced.
  await owner("PUT", `/assets/${mine[6]}`, { description: "in a library" });

  const album = async (name: string, assetIds: string[]) => {
    const { id } = await owner("POST", "/albums", { albumName: name });
    for (const assetId of assetIds) await owner("PUT", `/albums/${id}/assets`, { ids: [assetId] });
    return id as string;
  };
  const laterAlbum = await album("Later album", [mine[5]]);
  const spaceAlbum = await album("Space album", [mine[0], mine[3]]);
  const doomedAlbum = await album("Doomed", [mine[4]]);

  // a space the user only joins later, older than what the user syncs first so it backfills.
  const { id: laterSpace } = await owner("POST", "/shared-spaces", { name: "Later" });
  await owner("POST", `/shared-spaces/${laterSpace}/assets`, { assetIds: [mine[5]] });
  await owner("PUT", `/shared-spaces/${laterSpace}/libraries`, { libraryId: laterLibrary });
  await owner("PUT", `/shared-spaces/${laterSpace}/albums/${laterAlbum}`);
  await owner("POST", `/shared-spaces/${laterSpace}/album-folders`, { name: "Later folder" });

  // the owner's space, the user an editor in it, with direct assets, a library, folders and albums.
  const { id: space } = await owner("POST", "/shared-spaces", { name: "Sync", description: "spaces" });
  await owner("POST", `/shared-spaces/${space}/members`, { userId: ids.user, role: "editor" });
  for (const id of [mine[0], mine[1], mine[2], archived, hidden, videos[0]]) await owner("POST", `/shared-spaces/${space}/assets`, { assetIds: [id] });
  await owner("PUT", `/shared-spaces/${space}/libraries`, { libraryId: sharedLibrary });
  const { id: folder } = await owner("POST", `/shared-spaces/${space}/album-folders`, { name: "Trips" });
  const { id: nested } = await owner("POST", `/shared-spaces/${space}/album-folders`, { name: "Summer", parentId: folder });
  await owner("PUT", `/shared-spaces/${space}/albums/${spaceAlbum}?folderId=${folder}`);
  await owner("PUT", `/shared-spaces/${space}/albums/${doomedAlbum}`);
  await member("PATCH", `/shared-spaces/${space}/albums/${spaceAlbum}/me/timeline`, { showInTimeline: false });
  await step(sql`insert into album_space_asset ("albumId", "assetId", "spaceId", "addedById") values (${spaceAlbum}, ${theirs[0]}, ${space}, ${ids.user})`);

  // the user's own space, with fresh as a viewer.
  const { id: theirSpace } = await member("POST", "/shared-spaces", { name: "Theirs" });
  await member("POST", `/shared-spaces/${theirSpace}/members`, { userId: ids.fresh });
  await member("POST", `/shared-spaces/${theirSpace}/assets`, { assetIds: [theirs[1]] });

  // first streams: everything is new, entities without upsert checkpoints only store a backfill one.
  const types = { types: SPACE_SYNC_TYPES };
  const adminSync = await login(users.admin);
  const userSync = await login(users.user, "password", "other");
  const freshSync = await login(users.fresh);
  const adminFirst = await adminSync.post("/sync/stream", types);
  const userFirst = await userSync.swap().post("/sync/stream", types);
  const freshFirst = await freshSync.post("/sync/stream", types);
  expectTypes("the owner's first stream", adminFirst.data, [
    "SharedSpaceV1", "SharedSpaceMemberV1", "SharedSpaceAssetCreateV1", "SharedSpaceToAssetV1", "SharedSpaceAssetExifCreateV1",
    "LibraryV1", "SharedSpaceLibraryV1", "LibraryAssetCreateV1", "LibraryAssetExifCreateV1", "SharedSpaceAlbumV1",
    "SharedSpaceAlbumFolderV1", "SharedSpaceAlbumLinkV1", "SharedSpaceAlbumToAssetV1", "SharedSpaceAlbumAssetCreateV1",
    "SharedSpaceAlbumAssetExifCreateV1",
  ]);
  expectTypes("the member's first stream", userFirst.data, ["SharedSpaceV1", "SharedSpaceAlbumHiddenV1", "LibraryAssetCreateV1"]);
  expectTypes("fresh's first stream", freshFirst.data, ["SharedSpaceV1", "SharedSpaceAssetCreateV1"]);
  const durations = (lines: any) => (lines ?? []).map((line: any) => line.data?.duration).filter(Boolean);
  expect("videos keep a duration", durations(adminFirst.data).includes("101:02:03.004000"), durations(adminFirst.data));
  await db("checkpoints after the first streams", spaceCheckpointRows());
  await adminSync.swap().post("/sync/ack", { acks: lastAcks(adminFirst.data) });
  await userSync.post("/sync/ack", { acks: lastAcks(userFirst.data) });
  await freshSync.post("/sync/ack", { acks: lastAcks(freshFirst.data) });
  const again = await userSync.post("/sync/stream", types);
  expect("a stream after its acks only completes", again.data?.length === 1, again.data);

  // updates, creates, deletes, purges, and a space the user joins, which backfills.
  await owner("PATCH", `/shared-spaces/${space}`, { name: "Synced" });
  await owner("POST", `/shared-spaces/${space}/assets`, { assetIds: [mine[4]] });
  await owner("PUT", `/assets/${mine[0]}`, { isFavorite: true, description: "in a space" });
  await owner("DELETE", "/assets", { ids: [mine[1]] });
  await owner("DELETE", `/shared-spaces/${space}/assets`, { assetIds: [mine[2]] });
  await owner("PUT", `/assets/${mine[3]}`, { visibility: "hidden" });
  await owner("PUT", `/assets/${archived}`, { visibility: "hidden" });
  await owner("PATCH", `/shared-spaces/${space}/members/${ids.user}`, { role: "viewer" });
  await owner("PATCH", `/shared-spaces/${space}/album-folders/${folder}`, { name: "Travels" });
  await owner("DELETE", `/shared-spaces/${space}/album-folders/${nested}`);
  await member("PATCH", `/shared-spaces/${space}/albums/${spaceAlbum}/me/timeline`, { showInTimeline: true });
  await owner("DELETE", `/albums/${spaceAlbum}/assets`, { ids: [mine[0]] });
  await step(sql`delete from album_space_asset where "albumId" = ${spaceAlbum} and "assetId" = ${theirs[0]}`);
  await step(sql`update album set "deletedAt" = now() where id = ${doomedAlbum}`);
  await owner("DELETE", `/shared-spaces/${space}/libraries/${sharedLibrary}`);
  await step(sql`delete from asset where id = ${theirs[2]}`);
  await member("DELETE", `/shared-spaces/${theirSpace}/members/${ids.fresh}`);
  await owner("POST", `/shared-spaces/${laterSpace}/members`, { userId: ids.user, role: "editor" });

  const adminSecond = await adminSync.post("/sync/stream", types);
  const userSecond = await userSync.post("/sync/stream", types);
  const freshSecond = await freshSync.swap().post("/sync/stream", types);
  expectTypes("the owner's second stream", adminSecond.data, [
    "SharedSpaceV1", "SharedSpaceAssetUpdateV1", "SharedSpaceAssetCreateV1", "SharedSpaceToAssetDeleteV1", "SharedSpaceAssetExifUpdateV1",
    "SharedSpaceLibraryDeleteV1", "SharedSpaceAlbumFolderDeleteV1", "SharedSpaceAlbumToAssetDeleteV1",
  ]);
  expectTypes("the member's second stream", userSecond.data, [
    "SharedSpaceMemberBackfillV1", "SharedSpaceAssetBackfillV1", "SharedSpaceToAssetBackfillV1", "SharedSpaceAssetExifBackfillV1",
    "LibraryDeleteV1", "LibraryAssetBackfillV1", "LibraryAssetExifBackfillV1", "SharedSpaceLibraryBackfillV1", "SharedSpaceAlbumLinkBackfillV1",
    "SharedSpaceAlbumFolderBackfillV1", "SharedSpaceAlbumHiddenDeleteV1", "SharedSpaceAlbumToAssetBackfillV1",
    "SharedSpaceAlbumAssetBackfillV1", "SharedSpaceAlbumAssetExifBackfillV1", "SharedSpaceAlbumDeleteV1", "SharedSpaceAssetUpdateV1",
  ]);
  expectTypes("fresh's second stream", freshSecond.data, ["SharedSpaceDeleteV1"]);

  // an ack in the middle of each backfill resumes it after that row.
  const firstBackfills = new Map<string, string>();
  for (const line of userSecond.data ?? []) {
    if (/Backfill/.test(line.type) && !firstBackfills.has(line.type)) firstBackfills.set(line.type, line.ack);
  }
  await userSync.swap().post("/sync/ack", { acks: [...firstBackfills.values()] });
  const resumed = await userSync.post("/sync/stream", types);
  await userSync.post("/sync/ack", { acks: lastAcks(resumed.data) });
  await adminSync.post("/sync/ack", { acks: lastAcks(adminSecond.data) });
  await db("checkpoints after the backfills", spaceCheckpointRows());
  await userSync.swap().post("/sync/stream", types);

  // a deleted space, then a fresh session that syncs everything, and the owner's too. the album goes
  // first, a cascade revoking both albums at once would order their audit rows at random.
  await owner("DELETE", `/shared-spaces/${space}/albums/${spaceAlbum}`);
  await owner("DELETE", `/shared-spaces/${space}`);
  await userSync.post("/sync/stream", types);
  await adminSync.swap().post("/sync/stream", types);
  const newSession = await login(users.user, "password", "other");
  await newSession.post("/sync/stream", { types: [...ALL_SYNC_TYPES, ...SPACE_SYNC_TYPES] });
  await (await login(users.admin)).post("/sync/stream", types);
});

// admin settings, accounts and preferences.

const userRows = () =>
  sql`select email, name, "isAdmin", "shouldChangePassword", "storageLabel", "quotaSizeInBytes", "quotaUsageInBytes", status,
        "deletedAt" is not null as deleted, "avatarColor", "pinCode" is not null as "hasPin", password = '' as "emptyPassword",
        password is null as "noPassword", "oauthId"
      from "user" order by email`;
const configRow = () => sql`select value from system_metadata where key = 'system-config'`;
const preferenceRows = () => sql`select u.email, m.value from user_metadata m join "user" u on u.id = m."userId" where m.key = 'preferences' order by u.email`;

flow("system config", async ({ login, client, config, db }) => {
  // gallery caches the config, the runner resets it after a flow that touched it.
  await config((c) => c);
  const admin = await login(users.admin);
  const other = admin.swap();
  const { data: current } = await admin.get("/system-config");
  await other.get("/system-config/defaults");
  const user = await login(users.user, "password", "other");
  await user.get("/system-config");
  await user.put("/system-config", current);
  const { data: key } = await admin.post("/api-keys", { name: "reader", permissions: ["systemConfig.read"] });
  const reader = client().apiKey(key.secret);
  await reader.get("/system-config");
  await reader.swap().put("/system-config", current);

  const edit = (patch: (c: any) => void) => {
    const next = structuredClone(current);
    patch(next);
    return next;
  };
  for (const body of [
    undefined, {}, [], "x",
    edit((c) => (c.ffmpeg.crf = 99)),
    edit((c) => Object.assign(c.backup.database, { cronExpression: "0 0 0 1 13 *", keepLastAmount: 0 })),
    edit((c) => Object.assign(c.oauth, { issuerUrl: "notaurl", defaultStorageQuota: 1.5, tokenEndpointAuthMethod: "x" })),
    edit((c) => Object.assign(c.nightlyTasks, { startTime: "25:00", generateMemories: "yes" })),
    edit((c) => (c.map.lightStyle = "")),
    edit((c) => (c.machineLearning.urls = [])),
    edit((c) => (c.memories.types = { a: "x" })),
    edit((c) => (c.ffmpeg.realtime.resolutions = ["p480", 480, 999])),
    edit((c) => (c.classification.categories = [{ name: "a", prompts: ["x"], similarity: 0.5, action: "tag", enabled: true }, { name: "a", prompts: ["y"], similarity: 0.4, action: "tag", enabled: true }])),
    edit((c) => (c.integrityChecks.checksumFiles.percentageLimit = 2)),
    edit((c) => delete c.ffmpeg),
    edit((c) => (c.machineLearning.petRecognition.modelName = "nope")),
    edit((c) => (c.machineLearning.clip.modelName = "ViT-B-32__nope")),
    edit((c) => Object.assign(c.machineLearning.facialRecognition, { maxDistance: 0.8, suggestions: { enabled: true, maxDistance: 0.6 } })),
    edit((c) => (c.storageTemplate.template = "{{y}}/{{nope}}")),
    edit((c) => (c.storageTemplate.template = "{{#if}}")),
    edit((c) => Object.assign(c.notifications.smtp, { enabled: true, transport: { ...c.notifications.smtp.transport, host: "127.0.0.1", port: 1 } })),
  ]) {
    await admin.put("/system-config", body);
  }
  await db("config unchanged by failures", configRow());

  await admin.put("/system-config", current);
  await db("config after saving it unchanged", configRow());
  await other.put("/system-config", edit((c) => {
    Object.assign(c.oauth, { buttonText: "Sign in with SSO", autoLaunch: true, defaultStorageQuota: null });
    Object.assign(c.server, { loginPageMessage: "Hello", externalDomain: "https://Photos.Example.com:443/some/path/", publicUsers: false });
    c.memories.types = { recent_trip: false, themed: true };
    Object.assign(c.trash, { enabled: false, days: 10 });
    Object.assign(c.ffmpeg, { crf: "20", temporalAQ: "true", acceptedVideoCodecs: [] });
    c.image.thumbnail.progressive = "false";
    c.storageTemplate.template = "{{y}}/{{#if album}}{{album}}{{else}}Other/{{MM}}{{/if}}/{{filename}}";
    c.backup.database.cronExpression = "@daily";
    c.machineLearning.clip.modelName = "immich-app/ViT-B-16__openai";
    Object.assign(c.machineLearning.facialRecognition, { maxDistance: 0.8, suggestions: { enabled: false, maxDistance: 0.7 } });
    c.extra = { ignored: true };
    c.oauth.unknown = 1;
  }));
  await db("config after edits", configRow());
  await admin.get("/system-config");
  await other.get("/server/config");
  await admin.get("/server/features");
  await admin.put("/system-config", edit((c) => (c.oauth.accountManagementUrl = undefined)));
  await db("config back to defaults where equal", configRow());
});

// gallery's newer config routes: the admin view, the views narrowed for users and visitors, and the
// two admin actions next to them.
flow("config views", async ({ login, client, config, db, run }) => {
  await config((c) => c);
  const admin = await login(users.admin);
  const other = admin.swap();
  const visitor = client();
  const { data: current } = await admin.get("/admin/config");
  await other.get("/admin/config/defaults");
  await visitor.get("/public/config");
  await visitor.swap().get("/public/config/defaults");
  await visitor.get("/config");
  await visitor.apiKey("nope").get("/public/config");
  const user = await login(users.user, "password", "other");
  await user.get("/config");
  await user.swap().get("/config/defaults");
  await user.get("/admin/config");
  await user.put("/admin/config", current);
  await user.post("/admin/auth/unlink-all");
  await user.post("/classification/scan");

  const key = async (permissions: string[]) => client().apiKey((await admin.post("/api-keys", { name: "config", permissions })).data.secret);
  const systemReader = await key(["systemConfig.read"]);
  await systemReader.get("/admin/config");
  const adminReader = await key(["adminConfig.read"]);
  await adminReader.get("/admin/config");
  await adminReader.swap().put("/admin/config", current);
  await adminReader.get("/config");
  const userReader = await key(["userConfig.read"]);
  await userReader.get("/config");
  await userReader.swap().get("/config/defaults");
  const unlinker = await key(["adminAuth.unlinkAll"]);
  await unlinker.swap().post("/classification/scan");

  const edit = (patch: (c: any) => void) => {
    const next = structuredClone(current);
    patch(next);
    return next;
  };
  for (const body of [undefined, {}, "x", edit((c) => (c.ffmpeg.crf = 99)), edit((c) => (c.server.publicUsers = "maybe"))]) {
    await admin.put("/admin/config", body);
  }
  await db("config unchanged by failures", configRow());
  await other.put("/admin/config", edit((c) => {
    Object.assign(c.oauth, { enabled: true, buttonText: "Sign in with SSO", autoLaunch: true, issuerUrl: "http://127.0.0.1:1/" });
    Object.assign(c.server, { loginPageMessage: "Hello", publicUsers: false });
    Object.assign(c.trash, { enabled: false, days: 12 });
    c.theme.customCss = "body { color: red; }";
    c.map.enabled = false;
    c.passwordLogin.enabled = true;
    c.ffmpeg.realtime = { enabled: true, videoCodecs: ["hevc"], resolutions: [1080] };
    c.nightlyTasks.generateMemories = false;
  }));
  await db("config after edits", configRow());
  await admin.get("/config");
  await other.get("/public/config");
  await visitor.get("/public/config");
  await user.get("/config");
  await admin.put("/admin/config", current);

  await sql`update "user" set "oauthId" = 'linked-' || email`;
  await unlinker.post("/admin/auth/unlink-all");
  await db("oauth ids after unlink all", userRows());
  await sql`update "user" set "oauthId" = 'linked-' || email`;
  await other.post("/admin/auth/unlink-all");
  await db("oauth ids unlinked again", userRows());
  await admin.post("/classification/scan");
  await other.post("/classification/scan");
  run.record("jobs self", await queuedJobs(run.self));
  run.record("jobs other", await queuedJobs(run.other));
});

flow("account and preferences", async ({ login, ids, db }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  await admin.get("/users/me/preferences");
  for (const body of [
    {}, { memories: { duration: 0 } }, { albums: { defaultAssetOrder: "x" } }, { people: 1 }, { download: { archiveSize: 1.5 } },
    { memories: { types: { themed: "no" } } }, { avatar: { color: "x" } },
    { memories: { duration: 7, types: { themed: false, made_up: true } }, people: { minimumFaces: 2, sidebarWeb: true }, avatar: { color: "red" },
      download: { archiveSize: 1073741824 }, recentlyAdded: { sidebarWeb: true }, sharedLinks: { sidebarWeb: true }, extra: { x: 1 } },
    { memories: { duration: 5 }, people: { minimumFaces: 3 } },
  ]) {
    await admin.put("/users/me/preferences", body);
  }
  await other.patch("/users/me/preferences", { tags: { enabled: true } });
  await other.get("/users/me/preferences");
  await admin.put("/users/me/preferences", "x");
  await db("preferences", preferenceRows());

  for (const body of [
    { name: "Renamed" }, { email: "USER@imora.local" }, { email: "nope" }, { avatarColor: "x" }, { avatarColor: "red", name: "" },
    { avatarColor: null }, { email: "Admin2@Imora.Local" }, { password: "" }, { name: 5 },
  ]) {
    await admin.put("/users/me", body);
  }
  await other.patch("/users/me", { email: "admin@imora.local", name: "Admin" });
  await admin.put("/users/me", {});
  const user = await login(users.user, "password", "other");
  await user.put("/users/me", { password: "changed-password" });
  await login(users.user, "changed-password", "other");
  await db("users after account edits", userRows());

  for (const query of ["", "?isFavorite=true", "?isTrashed=true", "?visibility=archive", "?visibility=locked", "?visibility=x", "?isFavorite=yes"]) {
    await other.get(`/assets/statistics${query}`);
  }
  await user.get("/assets/statistics");
});

flow("admin statistics", async ({ login, ids, client }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  await admin.get("/server/statistics");
  await user.get("/server/statistics");
  // the disk figures move between two requests, only refusals are compared.
  await client().get("/server/storage");
  const { data: key } = await admin.post("/api-keys", { name: "reader", permissions: ["server.about"] });
  await client().apiKey(key.secret).get("/server/storage");

  const today = new Date().toISOString().slice(0, 10);
  for (const query of [
    "", `?from=2020-01-01&to=${today}`, `?to=${today}&type=Taken`, "?from=2030-01-02&to=2030-01-01", "?type=nope",
    "?from=2024-02-30", "?from=nope&to=2024-01-01", "?to=2024-13-01", "?from=2024-01-01",
  ]) {
    await admin.get(`/users/me/calendar-heatmap${query}`);
    await admin.get(`/admin/users/${ids.user}/calendar-heatmap${query}`);
  }
  await user.get(`/admin/users/${ids.admin}/calendar-heatmap`);
  await admin.get("/admin/users/00000000-0000-4000-8000-000000000000/calendar-heatmap");
  await admin.get("/admin/users/nope/calendar-heatmap");

  for (const direction of ["toS3", "toDisk", "", "nope"]) await admin.get(`/storage-migration/estimate?direction=${direction}`);
  await admin.get("/storage-migration/estimate");
  await user.get("/storage-migration/estimate?direction=toS3");
  await admin.get("/storage-migration/status");
  for (const body of [
    {}, { direction: "toS3" }, { direction: "toS3", fileTypes: {} }, { direction: "toDisk", fileTypes: { originals: false } },
    { direction: "nope", fileTypes: { originals: 1 }, concurrency: 30, deleteSource: "x" }, { direction: "toS3", fileTypes: {}, concurrency: 0 },
  ]) {
    await admin.post("/storage-migration/start", body);
  }
  await user.post("/storage-migration/start", { direction: "toS3", fileTypes: {} });
  await admin.post("/storage-migration/rollback/00000000-0000-4000-8000-000000000000");
  await admin.post("/storage-migration/rollback/nope");
});

flow("admin users", async ({ login, ids, client, db }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  for (const query of ["", "?withDeleted=true", `?id=${ids.user}`, "?withDeleted=x", "?id=nope"]) {
    await admin.get(`/admin/users${query}`);
  }
  const user = await login(users.user, "password", "other");
  await user.get("/admin/users");
  await user.post("/admin/users", { email: "x@imora.local", password: "x", name: "x" });
  const { data: key } = await admin.post("/api-keys", { name: "reader", permissions: ["adminUser.read"] });
  const reader = client().apiKey(key.secret);
  await reader.get("/admin/users");
  await reader.swap().post("/admin/users", { email: "x@imora.local", password: "x", name: "x" });

  for (const body of [
    {}, { email: "nope", password: 1, name: null }, { email: "admin@imora.local", password: "x", name: "Dup" },
    { email: "pin@imora.local", password: "x", name: "Pin", pinCode: "12", quotaSizeInBytes: -1, avatarColor: "x" },
    { email: "Oauth@Imora.Local", password: "", name: "No Password" },
  ]) {
    await admin.post("/admin/users", body);
  }
  const created = await other.post("/admin/users", {
    email: "New@Imora.Local", password: "secret", name: "New", avatarColor: "green", pinCode: "123456",
    storageLabel: "new.user/label", quotaSizeInBytes: 1000, shouldChangePassword: false, notify: true, isAdmin: false,
  });
  const id = created.data?.id ?? ids.admin;
  await admin.get(`/admin/users/${id}`);
  await admin.get("/admin/users/00000000-0000-4000-8000-000000000000");
  await admin.get("/admin/users/nope");

  for (const body of [
    { name: "Renamed", email: "user@imora.local" }, { storageLabel: "admin" }, { isAdmin: true, email: "nope" },
    { pinCode: null, avatarColor: null, storageLabel: "", quotaSizeInBytes: 5000, shouldChangePassword: true, password: "other" },
    { storageLabel: "..", quotaSizeInBytes: null, pinCode: "654321", isAdmin: true }, {},
  ]) {
    await admin.put(`/admin/users/${id}`, body);
  }
  await other.patch(`/admin/users/${ids.admin}`, { isAdmin: false });
  await other.patch(`/admin/users/${ids.admin}`, { isAdmin: true, name: "Admin" });
  await admin.put(`/admin/users/${ids.user}`, { quotaSizeInBytes: 1 });
  await db("users after admin edits", userRows());

  await admin.get(`/admin/users/${ids.admin}/sessions`);
  await admin.get(`/admin/users/${id}/sessions`);
  for (const query of ["", "?isFavorite=true", "?isTrashed=true", "?visibility=hidden"]) {
    await other.get(`/admin/users/${ids.admin}/statistics${query}`);
  }
  await admin.get(`/admin/users/${ids.user}/preferences`);
  await admin.put(`/admin/users/${ids.user}/preferences`, { memories: { enabled: false }, people: { minimumFaces: 0 } });
  await admin.put(`/admin/users/${ids.user}/preferences`, { memories: { enabled: false } });
  await other.get(`/admin/users/${ids.user}/preferences`);

  await admin.delete(`/admin/users/${ids.admin}`);
  await admin.delete(`/admin/users/${id}`, { force: "yes" });
  await admin.delete(`/admin/users/${id}`);
  await admin.delete(`/admin/users/${id}`);
  await admin.get(`/admin/users/${id}`);
  await admin.put(`/admin/users/${id}`, { name: "Ghost" });
  await admin.get(`/admin/users/${id}/preferences`);
  await admin.put(`/admin/users/${id}/preferences`, { memories: { enabled: false } });
  await other.get("/admin/users?withDeleted=true");
  await db("users after delete", userRows());
  await admin.post(`/admin/users/${id}/restore`);
  await admin.delete(`/admin/users/${ids.user}`, { force: true });
  await db("users after force delete", userRows());
  await db("albums of deleted users", sql`select "albumName", "deletedAt" is not null as deleted from album order by "albumName"`);
  await other.post(`/admin/users/${ids.user}/restore`);
  await admin.post("/admin/users/00000000-0000-4000-8000-000000000000/restore");
  await db("users after restore", userRows());
});

// realtime socket.

flow("map markers", async ({ login, client, ids }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const [person] = await sql`select "personGroupId" as id from person where "ownerId" = ${ids.admin} and name <> '' order by id limit 1`;
  const [tag] = await sql`select id from tag where "userId" = ${ids.admin} order by id limit 1`;
  const [album] = await sql`select "albumId" as id from album_user where "userId" = ${ids.admin} and role = 'owner' order by "albumId" limit 1`;

  for (const query of [
    "", "?isArchived=true", "?isArchived=false&isFavorite=true", "?isFavorite=false",
    "?fileCreatedAfter=2022-01-01T00:00:00Z&fileCreatedBefore=2024-06-30T00:00:00.000Z",
    "?withPartners=true", "?withSharedAlbums=true", "?withSharedSpaces=true&isFavorite=true",
    "?isArchived=maybe", "?fileCreatedAfter=2022", "?withPartners=1",
  ]) {
    await admin.get(`/map/markers${query}`);
  }
  await user.get("/map/markers?withSharedAlbums=true&withPartners=true");
  await client().get("/map/markers");

  for (const query of [
    "?lat=48.85&lon=2.35", "?lat=45.83&lon=1.26", "?lat=0&lon=0", "?lat=64.14&lon=-21.94", "?lat=-33.9&lon=151.2",
    "", "?lat=a&lon=1", "?lat=91&lon=-181", "?lat=&lon=1.5", "?lat=1e1&lon= 7 ", "?lat=1&lat=2&lon=0",
  ]) {
    await other.get(`/map/reverse-geocode${query}`);
  }

  for (const query of [
    "", `?personIds=${person.id}`, `?personIds=person:${person.id}`, `?personIds=person:${person.id}&withSharedSpaces=true`,
    `?tagIds=${tag.id}`, "?make=Apple", "?model=iPhone%2016%20Pro", "?lensModel=x", "?rating=3", "?rating=2.5", "?rating=0", "?rating=x",
    "?type=VIDEO", "?type=IMAGE&isFavorite=true", "?takenAfter=2021-01-01T00:00:00Z&takenBefore=2023-01-01T00:00:00Z",
    "?isNotInAlbum=true", "?isInAlbum=true", "?originalFileName=img_1", "?description=a", "?ocr=hello",
    "?city=Paris", "?country=France", "?state=Capital%20Region", `?ownerId=${ids.user}`, `?ownerId=${ids.admin}`,
    `?albumId=${album.id}`, `?albumId=${album.id}&spaceId=${album.id}`, "?withSharedSpaces=true",
    "?type=x&isFavorite=yes", "?personIds=x", "?takenAfter=2024",
  ]) {
    await admin.get(`/gallery/map/markers${query}`);
  }
  await user.get(`/gallery/map/markers?albumId=${album.id}`);
  const { data } = await admin.post("/api-keys", { name: "map", permissions: ["map.read", "map.search"] });
  const keyed = client("other").apiKey(data.secret);
  await keyed.get("/map/markers");
  await keyed.get("/map/reverse-geocode?lat=1&lon=1");
  await keyed.get("/gallery/map/markers");
});

flow("ml health", async ({ login, client }) => {
  const admin = await login(users.admin);
  await admin.get("/server/ml-health");
  await admin.swap().get("/server/ml-health");
  await client().get("/server/ml-health");
  const { data } = await admin.post("/api-keys", { name: "about", permissions: ["server.about"] });
  await client("other").apiKey(data.secret).get("/server/ml-health");
  const { data: none } = await admin.post("/api-keys", { name: "none", permissions: ["asset.read"] });
  await client().apiKey(none.secret).get("/server/ml-health");
});

flow("duplicates", async ({ login, client, ids, db, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const mine = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and "deletedAt" is null and visibility = 'timeline' and "stackId" is null and "livePhotoVideoId" is null order by id limit 12`);
  const [theirs] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.user} and "deletedAt" is null and "stackId" is null order by id limit 1`);
  const groups = ["d0000000-0000-4000-8000-000000000001", "d0000000-0000-4000-8000-000000000002", "d0000000-0000-4000-8000-000000000003", "d0000000-0000-4000-8000-000000000004", "d0000000-0000-4000-8000-000000000005"];
  const [g1, g2, g3, g4, g5] = groups;
  const place = (members: string[], group: string) => sql`update asset set "duplicateId" = ${group} where id in ${sql(members)}`;
  await place(mine.slice(0, 3), g1);
  await place(mine.slice(3, 5), g2);
  await place(mine.slice(5, 7), g3);
  await place(mine.slice(7, 8), g4);
  await place(mine.slice(8, 10), g5);
  // what a resolve merges into the keeper.
  await sql`update asset set "isFavorite" = true, visibility = 'archive' where id = ${mine[1]}`;
  await sql`update asset_exif set rating = 4, description = ${"sunset\nbeach"}, latitude = 48.85, longitude = 2.35 where "assetId" = ${mine[1]}`;
  await sql`update asset_exif set rating = 2, description = ${"beach\r\nfamily "}, latitude = 48.85, longitude = 2.35, "fileSizeInByte" = 999999 where "assetId" = ${mine[2]}`;
  await sql`update asset_exif set latitude = 1, longitude = 2 where "assetId" = ${mine[3]}`;
  const [album] = await sql`select "albumId" as id from album_user where "userId" = ${ids.admin} and role = 'owner' order by "albumId" limit 1`;
  await sql`insert into album_asset ("albumId", "assetId") values (${album.id}, ${mine[1]}) on conflict do nothing`;
  const [tag] = await sql`select id from tag where "userId" = ${ids.admin} order by id limit 1`;
  if (tag) await sql`insert into tag_asset ("tagId", "assetId") values (${tag.id}, ${mine[2]}) on conflict do nothing`;
  const state = () => db("assets", sql`select a.id, a."duplicateId", a."isFavorite", a.visibility, a.status, a."deletedAt" is not null as deleted, e.rating, e.description, e.latitude, e.longitude, e.tags, e."lockedProperties" from asset a join asset_exif e on e."assetId" = a.id where a.id in ${sql([...mine, theirs])} order by a.id`);

  await admin.get("/duplicates");
  // listing clears singleton groups by id across every owner, so the user's photo joins afterwards.
  await user.get("/duplicates");
  await sql`update asset set "duplicateId" = ${g5} where id = ${theirs}`;
  await state();

  for (const body of [{}, { groups: [] }, { groups: "ab" }, { groups: [{}] }, { groups: [{ duplicateId: "x", keepAssetIds: "a", trashAssetIds: [1] }] }]) {
    await admin.post("/duplicates/resolve", body);
  }
  await user.post("/duplicates/resolve", { groups: [{ duplicateId: g1, keepAssetIds: [], trashAssetIds: [] }] });
  await admin.post("/duplicates/resolve", {
    groups: [
      { duplicateId: g1, keepAssetIds: [mine[0]], trashAssetIds: [mine[1], mine[2]] },
      { duplicateId: g2, keepAssetIds: [mine[3]], trashAssetIds: [mine[3], mine[4]] },
      { duplicateId: g3, keepAssetIds: [mine[5]], trashAssetIds: [] },
      { duplicateId: g5, keepAssetIds: [mine[8], mine[9]], trashAssetIds: [theirs] },
    ],
  });
  await state();
  run.record("album", await sql`select count(*)::int as n from album_asset where "albumId" = ${album.id} and "assetId" = ${mine[0]}`);
  run.record("tombstones", await sql`select "ownerId" = ${ids.admin} as mine, "assetId" = ${mine[0]} as keeper from asset_duplicate_checksum where "ownerId" = ${ids.admin} order by 1, 2`);
  await other.post("/duplicates/resolve", { groups: [{ duplicateId: g2, keepAssetIds: [mine[3]], trashAssetIds: [mine[4]] }] });
  await admin.get("/duplicates");

  await admin.delete(`/duplicates/${g5}`);
  await user.delete(`/duplicates/${g5}`);
  await admin.delete("/duplicates/x");
  await admin.delete("/duplicates", { ids: [] });
  await admin.delete("/duplicates", { ids: ["x"] });
  await admin.delete("/duplicates", { ids: [g3, g4] });
  await admin.get("/duplicates");
  await state();
  const { data: reader } = await admin.post("/api-keys", { name: "dups", permissions: ["duplicate.read"] });
  const keyed = client("other").apiKey(reader.secret);
  await keyed.get("/duplicates");
  await keyed.delete(`/duplicates/${g5}`);
  run.record("jobs self", await queuedJobs(run.self));
  run.record("jobs other", await queuedJobs(run.other));
});

flow("asset files", async ({ login, client, ids, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const [asset] = await assetsOf(sql`select a.id from asset a where a."ownerId" = ${ids.admin} and a."deletedAt" is null and a.visibility = 'timeline' and exists (select from asset_file f where f."assetId" = a.id and f.type = 'preview') order by a.id limit 1`);
  const [locked] = await assetsOf(sql`select a.id from asset a where a."ownerId" = ${ids.admin} and a.visibility = 'locked' and exists (select from asset_file f where f."assetId" = a.id) order by a.id limit 1`);
  const [shared] = await assetsOf(sql`select aa."assetId" as id from album_asset aa join album_user au on au."albumId" = aa."albumId" where au."userId" = ${ids.user} order by 1 limit 1`);
  const files = await sql`select id, type from asset_file where "assetId" = ${asset} order by type`;
  const preview = files.find((f: { type: string }) => f.type === "preview")!.id;
  const thumbnail = files.find((f: { type: string }) => f.type === "thumbnail")?.id;
  const [lockedFile] = locked ? await sql`select id from asset_file where "assetId" = ${locked} order by id limit 1` : [];

  for (const query of [`?assetId=${asset}`, `?assetId=${asset}&type=preview`, `?assetId=${asset}&type=thumbnail&isEdited=false&isProgressive=false&isTransparent=true`, "?assetId=x", "", `?assetId=${asset}&type=nope&isEdited=maybe`]) {
    await admin.get(`/asset-files${query}`);
  }
  if (shared) await user.get(`/asset-files?assetId=${shared}`);
  await user.get(`/asset-files?assetId=${asset}`);
  await admin.get(`/asset-files/${preview}`);
  await user.get(`/asset-files/${preview}`);
  await admin.get("/asset-files/x");
  await admin.get("/asset-files/00000000-0000-4000-8000-000000000000");
  if (lockedFile) await admin.get(`/asset-files/${lockedFile.id}`);
  // the fixture's preview gets a real file, so the download is sent.
  const [{ path }] = await sql`select path from asset_file where id = ${preview}`;
  await Bun.write(path, png);
  Bun.spawnSync(["chown", "immich:immich", path]);
  await admin.get(`/asset-files/${preview}/download`);
  await other.get(`/asset-files/${preview}/download`, undefined, { "if-none-match": "*" });
  await user.get(`/asset-files/${preview}/download`);
  const { data: key } = await admin.post("/api-keys", { name: "files", permissions: ["assetFile.read"] });
  const keyed = client("other").apiKey(key.secret);
  await keyed.get(`/asset-files/${preview}`);
  await keyed.get(`/asset-files/${preview}/download`);
  await keyed.delete(`/asset-files/${preview}`);

  const [sidecar] = await sql`insert into asset_file ("assetId", type, path) values (${asset}, 'sidecar', ${`${MEDIA}/fixtures/side.xmp`}) returning id`;
  await admin.delete(`/asset-files/${sidecar.id}`);
  await user.delete(`/asset-files/${preview}`);
  if (thumbnail) await admin.delete(`/asset-files/${thumbnail}`);
  await admin.get(`/asset-files?assetId=${asset}`);
  run.record("jobs self", await queuedJobs(run.self));
  run.record("jobs other", await queuedJobs(run.other));
});

flow("hls", async ({ login, client, ids, config, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const [video] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and type = 'VIDEO' and "deletedAt" is null order by id limit 1`);
  const none = "00000000-0000-4000-8000-000000000000";
  const base = `/assets/${video}/video/stream`;
  // real time transcoding is off by default.
  await admin.get(`${base}/main.m3u8`);
  await admin.get("/assets/x/video/stream/main.m3u8");
  await user.get(`${base}/main.m3u8`);
  await config((c) => (c.ffmpeg.realtime = { enabled: true, videoCodecs: ["h264", "hevc"], resolutions: [480, 720] }));
  // the fixtures have no keyframe index, so the metadata is not ready.
  await admin.get(`${base}/main.m3u8`);
  await other.get(`${base}/main.m3u8`, { "if-none-match": "*" });
  await client("other").get(`${base}/main.m3u8`, { "x-immich-share-key": ids.openLink });
  await admin.get(`${base}/${none}/0/playlist.m3u8`);
  await other.get(`${base}/${none}/0/playlist.m3u8`, { "x-immich-hls-pos": "2.5" });
  for (const [variant, pos] of [["x", "1"], ["-1", "-1"], ["1.5", "abc"], ["0", "-0.5"], ["0", "1e3"]]) {
    await admin.get(`${base}/${none}/${variant}/playlist.m3u8`, { "x-immich-hls-pos": pos });
  }
  await admin.get(`/assets/x/video/stream/nope/-1/playlist.m3u8`);
  await admin.get(`${base}/${none}/0/seg_1.m4s`);
  await admin.get(`${base}/${none}/0/init.mp4`, { "x-immich-hls-msn": "3" });
  for (const [name, msn] of [["seg.ts", "0"], ["init.mp4", "1.5"], ["seg_1.m4s", "-2"], ["seg_x.m4s", "abc"], ["../init.mp4", "0"]]) {
    await admin.get(`${base}/${none}/0/${name}`, { "x-immich-hls-msn": msn });
  }
  await admin.get(`/assets/x/video/stream/y/z/seg_1.m4s`);
  await user.get(`${base}/${none}/0/seg_1.m4s`);
  await admin.delete(`${base}/${none}`);
  await admin.delete(`${base}/main.m3u8`);
  await admin.delete(`${base}/x`);
  await user.delete(`${base}/${none}`);
  const { data: key } = await admin.post("/api-keys", { name: "hls", permissions: ["asset.read"] });
  const keyed = client("other").apiKey(key.secret);
  await keyed.get(`${base}/main.m3u8`);
  await keyed.delete(`${base}/${none}`);
  run.record("jobs self", await queuedJobs(run.self));
});

flow("face repair", async ({ login, client, ids, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  await sql`delete from face_repair_scan`;
  const none = "00000000-0000-4000-8000-000000000000";
  const [person] = await sql`select "personGroupId" as id, "ownerId" from person where "ownerId" = ${ids.admin} order by "personGroupId" limit 1`;
  const [face] = await sql`select f.id from asset_face f join asset a on a.id = f."assetId" where a."ownerId" = ${ids.admin} and f."deletedAt" is null order by f.id limit 1`;

  await user.get("/admin/face-repair/scan/defaults");
  await admin.get("/admin/face-repair/scan/defaults");
  await other.get("/admin/face-repair/scan/latest");
  for (const body of [{}, { dryRun: "x", ownerId: "x", minFaces: 0, voteWindow: 1.5, voteMargin: -1 }, { ownerId: ids.admin }]) {
    await admin.post("/admin/face-repair", body);
  }
  for (const body of [{ params: { maxDistance: 0, minFaces: 0, maxFlaggedFraction: 2, maxAttributionDistance: 3, largeClusterThreshold: "x" } }, { params: "x" }]) {
    await admin.post("/admin/face-repair/scan", body);
  }
  // the scan waits in the paused queue, so it stays pending.
  const { data: scan } = await admin.post("/admin/face-repair/scan", { params: { minFaces: 2, maxDistance: 0.6 } });
  run.record("scan row", await sql`select status, params, persons, totals, progress from face_repair_scan where id = ${scan.scanId ?? none}`);
  await other.post("/admin/face-repair/scan", {});
  await admin.get("/admin/face-repair/scan/latest");
  await admin.post("/admin/face-repair/resolve", { personId: person.id, stay: [face.id] });

  for (const id of [person.id, "x", none, "00000000-0000-1000-8000-000000000000"]) {
    await admin.get(`/admin/face-repair/scan/person/${id}`);
    await admin.get(`/admin/face-repair/person/${id}`);
  }
  for (const body of [{ page: 0, size: 2 }, { page: 1, size: 2, excludeFaceIds: [face.id] }, { page: -1, size: 0, excludeFaceIds: "x" }, {}]) {
    await admin.post(`/admin/face-repair/scan/person/${person.id}/cluster-faces`, body);
  }
  await admin.post("/admin/face-repair/scan/person/x/cluster-faces", { page: "x" });
  for (const query of ["", "?page=1", "?query=a", "?query=%25_", "?page=-1&query=a&query=b"]) {
    await admin.get(`/admin/face-repair/owner/${ids.admin}/people${query}`);
  }
  await admin.get("/admin/face-repair/owner/x/people");
  for (const body of [{ name: "" }, {}, { name: "Repaired" }]) await admin.post(`/admin/face-repair/owner/${ids.admin}/people`, body);
  await admin.post(`/admin/face-repair/owner/${none}/people`, { name: "Nobody" });

  for (const body of [{ persons: [{ personId: "x", suspectedOwnerIds: "y" }], faces: "z" }, { persons: [{ personId: person.id, suspectedOwnerIds: [none] }], faces: [{ assetFaceId: face.id, suspectedOwnerId: none }] }, {}]) {
    await admin.post("/admin/face-repair/decline", body);
  }
  const { data: declines } = await admin.get("/admin/face-repair/decline");
  await admin.delete("/admin/face-repair/decline", { ids: [], faces: [{ assetFaceId: "x" }] });
  await admin.delete("/admin/face-repair/decline", { ids: (declines?.declines ?? []).map((d: any) => d.id) });
  await admin.get("/admin/face-repair/decline");

  for (const query of ["", "?page=0&size=500", "?page=2&size=1"]) await admin.get(`/admin/face-repair/resolutions${query}`);
  for (const body of [{ verdictIds: ["x"], extra: 1 }, { verdictIds: [none], clusterMuteIds: [none] }, {}]) {
    await admin.post("/admin/face-repair/resolutions/remove", body);
  }
  for (const body of [{ assetFaceIds: ["00000000-0000-1000-8000-000000000000", "x"] }, { assetFaceIds: [] }, { assetFaceIds: [face.id] }]) {
    await admin.post("/admin/face-repair/unconfirm", body);
  }
  for (const body of [
    { personId: "x", moveToPerson: [{ destinationPersonId: "x", faceIds: [] }], stay: "x", entireCluster: {} },
    { personId: person.id },
    { personId: person.id, stay: [face.id], entireCluster: { destinationPersonId: person.id } },
  ]) {
    await admin.post("/admin/face-repair/resolve", body);
  }
  await sql`update face_repair_scan set status = 'failed'`;
  for (const body of [
    { personId: person.id, stay: [face.id], lock: [face.id] },
    { personId: none, moveToPerson: [{ destinationPersonId: person.id, faceIds: [face.id] }] },
    { personId: person.id, moveToPerson: [{ destinationPersonId: none, faceIds: [face.id] }] },
    { personId: person.id, stay: [face.id] },
    { personId: person.id, lock: [none] },
  ]) {
    await admin.post("/admin/face-repair/resolve", body);
  }
  await admin.get(`/admin/face-repair/faces/${face.id}/thumbnail`);
  await admin.get(`/admin/face-repair/faces/${none}/preview`);
  await admin.get("/admin/face-repair/faces/x/thumbnail");
  await user.get(`/admin/face-repair/faces/${face.id}/preview`);
  const { data: key } = await admin.post("/api-keys", { name: "repair", permissions: ["person.read"] });
  await client("other").apiKey(key.secret).get("/admin/face-repair/scan/defaults");
  run.record("jobs self", await queuedJobs(run.self));
});

flow("edited photo boxes", async ({ login, ids, run }) => {
  const admin = await login(users.admin);
  // a photo with text and faces, its size known like the editor requires.
  const [asset] = await sql`select a.id from asset a join asset_exif e on e."assetId" = a.id where a."ownerId" = ${ids.admin} and a.type = 'IMAGE' and a."deletedAt" is null
    and exists (select from asset_ocr o where o."assetId" = a.id) and exists (select from asset_face f where f."assetId" = a.id and f."deletedAt" is null) order by a.id limit 1`;
  const [person] = await sql`select "personGroupId" as id from person where "ownerId" = ${ids.admin} order by "personGroupId" limit 1`;
  if (!asset) return run.record("no fixture", true);
  await sql`update asset_exif set "exifImageWidth" = 400, "exifImageHeight" = 300, orientation = null where "assetId" = ${asset.id}`;
  await sql`update asset set width = 400, height = 300 where id = ${asset.id}`;
  await sql`update asset_face set "imageWidth" = 400, "imageHeight" = 300 where "assetId" = ${asset.id}`;
  for (const edits of [
    [{ action: "crop", parameters: { x: 40, y: 30, width: 300, height: 200 } }, { action: "rotate", parameters: { angle: 90 } }],
    [{ action: "mirror", parameters: { axis: "horizontal" } }, { action: "rotate", parameters: { angle: 270 } }],
    [{ action: "crop", parameters: { x: 0, y: 0, width: 200, height: 300 } }, { action: "mirror", parameters: { axis: "vertical" } }, { action: "rotate", parameters: { angle: 180 } }],
  ]) {
    await admin.put(`/assets/${asset.id}/edits`, { edits });
    await sql`update asset set width = ${edits[0].action === "crop" ? (edits.at(-1)?.parameters as any).angle % 180 ? edits[0].parameters.height : edits[0].parameters.width : 300}, height = 300 where id = ${asset.id}`;
    await admin.get(`/assets/${asset.id}/ocr`);
    await admin.get(`/faces?id=${asset.id}`);
    await admin.post("/faces", { assetId: asset.id, personId: person.id, imageWidth: 150, imageHeight: 200, x: 20, y: 30, width: 40, height: 50 });
    await admin.get(`/faces?id=${asset.id}`);
  }
  await admin.delete(`/assets/${asset.id}/edits`);
  await admin.get(`/assets/${asset.id}/ocr`);
  run.record("manual faces", await sql`select "imageWidth", "imageHeight", "boundingBoxX1", "boundingBoxY1", "boundingBoxX2", "boundingBoxY2" from asset_face where "assetId" = ${asset.id} and "sourceType" = 'manual' order by "boundingBoxX1", "boundingBoxY1"`);
});

flow("asset jobs, copy and metadata", async ({ login, client, ids, db, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const mine = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and "deletedAt" is null and visibility = 'timeline' and "stackId" is null order by id limit 4`);
  const [stacked] = await sql`select a.id, a."stackId" from asset a where a."ownerId" = ${ids.admin} and a."stackId" is not null and a."deletedAt" is null order by a.id limit 1`;
  const [theirs] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.user} and "deletedAt" is null order by id limit 1`);

  for (const body of [{}, { assetIds: [mine[0]], name: "nope" }, { assetIds: "x", name: "refresh-faces" }]) await admin.post("/assets/jobs", body);
  await admin.post("/assets/jobs", { assetIds: [mine[0], mine[1]], name: "refresh-faces" });
  await other.post("/assets/jobs", { assetIds: [mine[2]], name: "refresh-metadata" });
  await admin.post("/assets/jobs", { assetIds: [mine[3]], name: "regenerate-thumbnail" });
  await admin.post("/assets/jobs", { assetIds: [mine[0]], name: "transcode-video" });
  await user.post("/assets/jobs", { assetIds: [mine[0]], name: "refresh-faces" });
  await admin.post("/assets/jobs", { assetIds: [], name: "refresh-faces" });
  run.record("jobs self", await queuedJobs(run.self));
  run.record("jobs other", await queuedJobs(run.other));

  // a source with albums, a shared link, a stack, a favorite and a sidecar.
  const source = stacked.id;
  const [album] = await sql`select "albumId" as id from album_user where "userId" = ${ids.admin} and role = 'owner' order by "albumId" limit 1`;
  await sql`insert into album_asset ("albumId", "assetId") values (${album.id}, ${source}) on conflict do nothing`;
  await sql`update asset set "isFavorite" = true where id = ${source}`;
  const [{ originalPath }] = await sql`select "originalPath" from asset where id = ${source}`;
  const sidecar = `${originalPath}.xmp`;
  await Bun.write(sidecar, "<x:xmpmeta xmlns:x='adobe:ns:meta/'/>");
  Bun.spawnSync(["chown", "immich:immich", sidecar]);
  await sql`insert into asset_file ("assetId", type, path) values (${source}, 'sidecar', ${sidecar}) on conflict ("assetId", type, "isEdited") do update set path = excluded.path`;
  for (const body of [{}, { sourceId: source, targetId: source }, { sourceId: source, targetId: theirs }, { sourceId: "x", targetId: mine[0], albums: "yes" }]) await admin.put("/assets/copy", body);
  await admin.put("/assets/copy", { sourceId: source, targetId: mine[0] });
  await other.put("/assets/copy", { sourceId: source, targetId: mine[1], albums: false, sidecar: false, favorite: false });
  await admin.get("/assets/copy");
  await admin.get("/assets/jobs");
  await db("copied", sql`select a.id, a."isFavorite", a."stackId" is not null as stacked, (select count(*)::int from album_asset aa where aa."assetId" = a.id) as albums, (select count(*)::int from asset_file f where f."assetId" = a.id and f.type = 'sidecar') as sidecars from asset a where a.id in ${sql([source, mine[0], mine[1]])} order by a.id`);

  for (const body of [{}, { items: "x" }, { items: [{ key: 1, value: [] }] }, { items: [{ key: "a", value: { x: 1 } }, { key: "a", value: {} }] }, { items: [] }]) {
    await admin.put(`/assets/${mine[0]}/metadata`, body);
  }
  await admin.put(`/assets/${mine[0]}/metadata`, { items: [{ key: "mobile-app", value: { iCloudId: "abc" } }, { key: "other", value: { n: 1.5, deep: { list: [1, "b"] } } }] });
  await other.put(`/assets/${mine[0]}/metadata`, { items: [{ key: "other", value: { replaced: true } }] });
  await user.put(`/assets/${mine[0]}/metadata`, { items: [{ key: "x", value: {} }] });
  await admin.get(`/assets/${mine[0]}/metadata`);
  await user.get(`/assets/${mine[0]}/metadata`);
  await admin.get(`/assets/${mine[0]}/metadata/other`);
  await admin.get(`/assets/${mine[0]}/metadata/missing`);
  await admin.get("/assets/x/metadata/other");
  for (const body of [{ items: [{ assetId: mine[1], key: "a", value: { v: 1 } }, { assetId: mine[1], key: "a", value: {} }] }, { items: [{ assetId: "x", key: 2 }] }]) await admin.put("/assets/metadata", body);
  await admin.put("/assets/metadata", { items: [{ assetId: mine[1], key: "a", value: { v: 1 } }, { assetId: mine[2], key: "a", value: { v: 2 } }] });
  await admin.put("/assets/metadata", { items: [{ assetId: theirs, key: "a", value: {} }] });
  await admin.delete(`/assets/${mine[0]}/metadata/other`);
  await admin.delete(`/assets/${mine[0]}/metadata/missing`);
  await admin.delete("/assets/metadata", { items: [{ assetId: mine[1], key: "a" }, { assetId: mine[2], key: "zzz" }] });
  await admin.delete("/assets/metadata", { items: [] });
  await admin.get("/assets/metadata");
  await db("metadata", sql`select "assetId", key, value from asset_metadata where "assetId" in ${sql(mine)} order by "assetId", key`);
  const { data: key } = await admin.post("/api-keys", { name: "reader", permissions: ["asset.read"] });
  const keyed = client("other").apiKey(key.secret);
  await keyed.get(`/assets/${mine[0]}/metadata`);
  await keyed.put("/assets/copy", { sourceId: source, targetId: mine[1] });
  await keyed.post("/assets/jobs", { assetIds: [mine[0]], name: "refresh-faces" });
  run.record("jobs self after", await queuedJobs(run.self));
  run.record("jobs other after", await queuedJobs(run.other));
});

flow("asset edits", async ({ login, client, ids, db, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");
  const images = await assetsOf(sql`select a.id from asset a join asset_exif e on e."assetId" = a.id where a."ownerId" = ${ids.admin} and a.type = 'IMAGE' and a."deletedAt" is null and a."livePhotoVideoId" is null and e."exifImageWidth" > 100 and a."originalFileName" not ilike '%.gif' order by a.id limit 3`);
  const [video] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and type = 'VIDEO' and "deletedAt" is null order by id limit 1`);
  const [live] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and "livePhotoVideoId" is not null order by id limit 1`);
  const [theirs] = await assetsOf(sql`select id from asset where "ownerId" = ${ids.user} and type = 'IMAGE' order by id limit 1`);
  const [image] = images;

  for (const body of [
    {}, { edits: [] }, { edits: "x" },
    { edits: [{ action: "crop", parameters: { angle: 90 } }] },
    { edits: [{ action: "rotate", parameters: { angle: 45 } }] },
    { edits: [{ action: "rotate", parameters: { angle: 300 } }] },
    { edits: [{ action: "crop", parameters: {} }] },
    { edits: [{ action: "nope", parameters: { x: 1 } }] },
    { edits: [{ action: "trim", parameters: { startTime: 5, endTime: 2 } }] },
    { edits: [{ action: "rotate", parameters: { angle: 90 } }, { action: "rotate", parameters: { angle: 180 } }] },
    { edits: [{ action: "crop", parameters: { x: -1, y: 0, width: 0, height: 1.5 } }] },
    { edits: [{ action: "mirror", parameters: { axis: "diag" } }] },
    { edits: [{ parameters: null }] },
    { edits: [1, { action: "mirror", parameters: { axis: "vertical" } }] },
    { edits: [{ action: "trim", parameters: { startTime: "1", endTime: -1 } }] },
  ]) {
    await admin.put(`/assets/${image}/edits`, body);
  }

  await admin.put(`/assets/${image}/edits`, { edits: [{ action: "rotate", parameters: { angle: 90 } }, { action: "crop", parameters: { x: 0, y: 0, width: 10, height: 10 } }] });
  await admin.put(`/assets/${image}/edits`, { edits: [{ action: "crop", parameters: { x: 0, y: 0, width: 99999, height: 10 } }] });
  await admin.put(`/assets/${image}/edits`, { edits: [{ action: "trim", parameters: { startTime: 0, endTime: 1 } }] });
  await admin.put(`/assets/${image}/edits`, { edits: [{ action: "trim", parameters: { startTime: 0, endTime: 1 } }, { action: "rotate", parameters: { angle: 90 } }] });
  if (live) await admin.put(`/assets/${live}/edits`, { edits: [{ action: "rotate", parameters: { angle: 90 } }] });
  if (video) await admin.put(`/assets/${video}/edits`, { edits: [{ action: "rotate", parameters: { angle: 90 } }] });
  await user.put(`/assets/${image}/edits`, { edits: [{ action: "rotate", parameters: { angle: 90 } }] });
  await admin.put(`/assets/${theirs}/edits`, { edits: [{ action: "rotate", parameters: { angle: 90 } }] });
  await admin.put(`/assets/${image}/edits`, { edits: [{ action: "crop", parameters: { x: 1, y: 2, width: 20, height: 30, extra: true } }, { action: "rotate", parameters: { angle: 270 } }, { action: "mirror", parameters: { axis: "horizontal" } }, { action: "mirror", parameters: { axis: "vertical" } }] });
  await other.get(`/assets/${image}/edits`);
  await user.get(`/assets/${image}/edits`);
  await admin.put(`/assets/${images[1]}/edits`, { edits: [{ action: "mirror", parameters: { axis: "vertical" } }] });
  await db("edits", sql`select "assetId", sequence, action, parameters from asset_edit where "assetId" in ${sql(images)} order by "assetId", sequence`);
  await admin.delete(`/assets/${images[1]}/edits`);
  await user.delete(`/assets/${image}/edits`);
  await admin.get(`/assets/${images[1]}/edits`);
  await admin.get("/assets/x/edits");
  const { data: key } = await admin.post("/api-keys", { name: "edits", permissions: ["asset.read", "asset.edit.get"] });
  const keyed = client("other").apiKey(key.secret);
  await keyed.get(`/assets/${image}/edits`);
  await keyed.put(`/assets/${image}/edits`, { edits: [{ action: "rotate", parameters: { angle: 90 } }] });
  await keyed.delete(`/assets/${image}/edits`);
  await db("edits after", sql`select "assetId", sequence, action, parameters from asset_edit where "assetId" in ${sql(images)} order by "assetId", sequence`);
  run.record("jobs self", await queuedJobs(run.self));
  run.record("jobs other", await queuedJobs(run.other));
});

flow("socket connect", async ({ login, listen, client, ids }) => {
  const admin = await login(users.admin);
  await listen(admin);
  await listen(admin.swap(), "other");
  await listen(client());
  await listen({ "x-immich-user-token": "nope" }, "other");
  await listen({ "x-api-key": fixture.adminKey });
  const { data } = await admin.post("/api-keys", { name: "reader", permissions: ["asset.read"] });
  await listen({ "x-api-key": data.secret }, "other");
  const link = await admin.post("/shared-links", { type: "ALBUM", albumId: ids.album });
  await listen({ "x-immich-share-key": link.data.key });
  await listen({ authorization: `Bearer ${admin.cookies.get("immich_access_token")}` }, "other");

  // the last release check is sent on connect while checks are on. the setting is saved through
  // self, which must refresh the other server's cached config too.
  const config = structuredClone(fixture.config);
  // from 6.0.0 up a release reads the same from gallery's 5.7.0 and imora's 0.0.0, a major one ahead.
  for (const [release, channel] of [["v6.0.0", "stable"], ["v7.1.0", "stable"], ["v6.0.0-rc.1", "stable"], ["v6.0.0-rc.1", "releaseCandidate"], ["nope", "stable"]]) {
    await sql`insert into system_metadata (key, value) values ('version-check-state', ${{ checkedAt: "2026-09-27T01:49:00.258Z", releaseVersion: release }})
      on conflict (key) do update set value = excluded.value`;
    config.newVersionCheck = { enabled: true, channel };
    await admin.put("/system-config", config);
    await Bun.sleep(300);
    await admin.get("/server/version-check");
    await listen(admin, "self", `release ${release} ${channel}`);
    await listen(admin, "other", `release ${release} ${channel}`);
  }
  config.newVersionCheck = { enabled: false, channel: "stable" };
  await admin.put("/system-config", config);
  await Bun.sleep(300);
  await listen(admin, "other", "release checks off");
  await admin.put("/system-config", fixture.config);
});

flow("socket protocol", async ({ run, listen }) => {
  const writes: [string, string[]][] = [
    ["connect with an empty payload", ["40{}"]],
    ["unknown namespace", ["40/admin,"]],
    ["event before connect", ['42["x"]']],
    ["ping from the client", ["2"]],
    ["message without data", ["4"]],
    ["invalid json", ["40{"]],
    ["binary event before connect", ['451-["x",{"_placeholder":true,"num":0}]']],
  ];
  for (const [label, sequence] of writes) {
    for (const role of ["self", "other"] as const) {
      const listener = new Listener(run, role, { "x-api-key": fixture.adminKey });
      await listener.opened();
      for (const text of sequence) listener.send(text);
      await listener.take(label);
    }
  }
  for (const role of ["self", "other"] as const) {
    const listener = await listen({ "x-api-key": fixture.adminKey }, role);
    // gallery handles a disconnect on the next tick, so a connect in the same tcp read as the
    // disconnect finds the socket still there. real clients never send them together.
    for (const text of ['42["hello",1]', '421["x"]', "43/,5[\"y\"]", "41", "40"]) {
      listener.send(text);
      await Bun.sleep(100);
    }
    await listener.take("events, acks and a reconnect");
    listener.send("40");
    await listener.take("connect twice");
  }
});

flow("socket session events", async ({ login, listen }) => {
  const admin = await login(users.admin);
  const self = await listen(admin);
  const other = await listen(admin.swap(), "other");
  const second = await login(users.admin, "password", "other");
  const watcher = await listen(second, "other");
  await admin.post("/auth/logout");
  await self.take("after logout");
  await other.take("after logout");
  await watcher.take("after another session logs out");
});

flow("socket asset events", async ({ login, listen, ids }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  const self = await listen(admin);
  const other = await listen(admin, "other");
  const bystander = await listen(user, "other");
  const assets = await sql`select id from asset where "ownerId" = ${ids.admin} and "deletedAt" is null and visibility = 'timeline' order by "fileCreatedAt" desc, id limit 3`;
  const [a, b, c] = assets.map((row: { id: string }) => row.id);

  await admin.delete("/assets", { ids: [a, b] });
  await self.take("after trash");
  await other.take("after trash");
  await bystander.take("after trash");
  await admin.post("/trash/restore/assets", { ids: [b, a] });
  await self.take("after restore");
  await other.take("after restore");
  await admin.post("/trash/restore/assets", { ids: [] });
  await self.take("after an empty restore");
  await admin.delete("/assets", { ids: [c], force: true });
  await self.take("after a forced delete");
  await admin.swap().delete("/assets", { ids: [a] });
  await self.take("after trash on the other server");
  await admin.put("/assets", { ids: [b], isFavorite: true });
  await self.take("after a bulk update");
});

flow("socket album events", async ({ login, listen, ids }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  const owner = await listen(admin);
  const member = await listen(user, "other");
  const assets = await sql`select id from asset where "ownerId" = ${ids.admin} and "deletedAt" is null and visibility = 'timeline' order by "fileCreatedAt" desc, id limit 3`;
  const [a, b, c] = assets.map((row: { id: string }) => row.id);

  await admin.put(`/albums/${ids.album}/users`, { albumUsers: [{ userId: ids.user, role: "editor" }] });
  await owner.take("after sharing");
  await member.take("after being invited");
  await admin.put(`/albums/${ids.album}/assets`, { ids: [a, b] });
  await owner.take("after adding assets");
  await member.take("after assets were added");
  await admin.put(`/albums/${ids.album}/assets`, { ids: [a] });
  await owner.take("after adding duplicates");
  await admin.put("/albums/assets", { albumIds: [ids.album], assetIds: [c] });
  await owner.take("after adding to many albums");
  await member.take("after adding to many albums");
  await admin.delete(`/albums/${ids.album}/assets`, { ids: [a, c] });
  await owner.take("after removing assets");
  await member.take("after assets were removed");
  await admin.delete(`/albums/${ids.album}/assets`, { ids: [a] });
  await owner.take("after removing nothing");
  const created = await admin.post("/albums", { albumName: "shared", albumUsers: [{ userId: ids.user, role: "viewer" }] });
  await member.take("after being invited to a new album");
  await admin.delete(`/albums/${created.data.id}`);
  await member.take("after the album was deleted");
});

flow("socket config events", async ({ login, listen, client }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  const self = await listen(admin);
  const other = await listen(user, "other");
  const anonymous = client("other");

  const config = (await admin.get("/system-config")).data;
  config.server.loginPageMessage = "saved on self";
  await admin.put("/system-config", config);
  await self.take("after a config save");
  await other.take("after a config save");
  // the other server's cached config must follow the save right away.
  await anonymous.get("/server/config");
  config.server.loginPageMessage = "saved on other";
  await admin.swap().put("/system-config", config);
  await self.take("after a config save on the other server");
  await client().get("/server/config");
  await admin.put("/system-config", { nope: true });
  await self.take("after a rejected save");
  await admin.put("/system-config", fixture.config);
  await self.take("after restoring the config");
});


// uploads.

const SAMPLES = process.env.PARITY_SAMPLES ?? "/opt/imora-samples";
const sample = (name: string) => new Uint8Array(readFileSync(`${SAMPLES}/${name}`));
const samples = {
  jpg: "7cadbfa1-ab27-4705-b583-3125766f5422.JPG",
  jpgB: "bcc3ebfa-5026-43be-9765-a040836eb4e6.JPG",
  mov: "0bf49eaa-e53b-42c8-8fa1-a72e0b429c12.MOV",
  png: "e6114fdf-d970-48c1-b20d-29b9a92b21e7.PNG",
};

type Part = { name?: string; filename?: string; type?: string; data: string | Uint8Array; header?: string };

// a multipart body written by hand, so malformed and unusual forms can be sent as they are.
function multipart(parts: Part[], boundary = "imoraParityBoundary", end = true) {
  const chunks: Uint8Array[] = [];
  const text = (value: string) => chunks.push(new TextEncoder().encode(value));
  for (const part of parts) {
    text(`--${boundary}\r\n`);
    if (part.header !== undefined) text(part.header);
    else {
      let disposition = "Content-Disposition: form-data";
      if (part.name !== undefined) disposition += `; name="${part.name}"`;
      if (part.filename !== undefined) disposition += `; filename="${part.filename}"`;
      text(`${disposition}\r\n`);
      if (part.type) text(`Content-Type: ${part.type}\r\n`);
    }
    text("\r\n");
    chunks.push(typeof part.data === "string" ? new TextEncoder().encode(part.data) : part.data);
    text("\r\n");
  }
  if (end) text(`--${boundary}--\r\n`);
  const size = chunks.reduce((sum, chunk) => sum + chunk.length, 0);
  const body = new Uint8Array(size);
  let offset = 0;
  for (const chunk of chunks) {
    body.set(chunk, offset);
    offset += chunk.length;
  }
  return body;
}

const FORM = { "content-type": "multipart/form-data; boundary=imoraParityBoundary" };
const dates = (created = "2024-05-01T10:00:00.000Z", modified = "2024-05-02T11:30:00.000Z"): Part[] => [
  { name: "fileCreatedAt", data: created },
  { name: "fileModifiedAt", data: modified },
];
const sha1 = (bytes: Uint8Array, encoding: "hex" | "base64" = "hex") => new Bun.CryptoHasher("sha1").update(bytes).digest(encoding);

// the jobs a server queued while its queues were paused, then dropped.
async function queuedJobs(who: Who) {
  const redis = redises[who === "gallery" ? 0 : 1];
  const jobs: unknown[] = [];
  for (const queue of QUEUES) {
    for (const list of ["wait", "paused", "prioritized"]) {
      const key = `immich_bull:${queue}:${list}`;
      const type = await redis.send("TYPE", [key]);
      const ids = (type === "zset" ? await redis.send("ZRANGE", [key, "0", "-1"]) : type === "list" ? await redis.send("LRANGE", [key, "0", "-1"]) : []) as string[];
      for (const id of ids) {
        const [name, data] = (await redis.send("HMGET", [`immich_bull:${queue}:${id}`, "name", "data"])) as string[];
        const parsed = JSON.parse(data ?? "{}");
        if (Array.isArray(parsed.files)) parsed.files = parsed.files.map((file: string | null) => file?.replace(/\/[0-9a-f]{2}\/[0-9a-f]{2}\//, "/xx/xx/") ?? file);
        jobs.push({ queue, name, data: parsed });
      }
      await redis.send("DEL", [key]);
    }
  }
  return jobs.sort((a: any, b: any) => (a.queue + a.name < b.queue + b.name ? -1 : a.queue + a.name > b.queue + b.name ? 1 : 0));
}

const uploadRows = () => sql`
  select a."originalFileName", a.type, encode(a.checksum, 'base64') as checksum, a."checksumAlgorithm", a.visibility, a."isFavorite", a.duration,
    a."fileCreatedAt"::text, a."fileModifiedAt"::text, a."localDateTime"::text, a."livePhotoVideoId", a."libraryId", a."deletedAt" is not null as trashed,
    regexp_replace(a."originalPath", '/[0-9a-f]{2}/[0-9a-f]{2}/', '/xx/xx/') as path, e."fileSizeInByte",
    (select json_agg(json_build_object('key', m.key, 'value', m.value) order by m.key) from asset_metadata m where m."assetId" = a.id) as metadata,
    (select json_agg(regexp_replace(f.path, '/[0-9a-f]{2}/[0-9a-f]{2}/', '/xx/xx/')) from asset_file f where f."assetId" = a.id and f.type = 'sidecar') as sidecars,
    (select json_agg(l."sharedLinkId") from shared_link_asset l where l."assetId" = a.id) as links,
    (select json_agg(aa."albumId") from album_asset aa where aa."assetId" = a.id) as albums
  from asset a left join asset_exif e on e."assetId" = a.id
  where a."libraryId" is null and a."originalPath" like '%/upload/upload/%'
  order by a."createdAt", a."originalFileName"`;

// what was written to disk for each uploaded asset: size and the modification time gallery sets.
async function uploadFiles() {
  const rows = await sql`select "originalPath" as path from asset where "originalPath" like '%/upload/upload/%' order by "createdAt", "originalFileName"`;
  const sidecars = await sql`select f.path from asset_file f join asset a on a.id = f."assetId" where f.type = 'sidecar' and a."originalPath" like '%/upload/upload/%' order by a."createdAt"`;
  return [...rows, ...sidecars].map(({ path }: { path: string }) => {
    try {
      const stat = statSync(path);
      return { size: stat.size, mtime: stat.mtime.getTime() };
    } catch {
      return "missing";
    }
  });
}

flow("asset uploads", async ({ login, client, db, run, expect, ids }) => {
  const admin = await login(users.admin);
  const user = await login(users.user);
  const jpg = sample(samples.jpg);
  const mov = sample(samples.mov);
  const file = (name = "photo.jpg", data: Uint8Array = jpg, field = "assetData"): Part => ({ name: field, filename: name, type: "image/jpeg", data });

  await client().post("/assets", multipart([...dates(), file()]), FORM);
  await admin.get("/server/media-types");
  await client().get("/server/media-types");

  // what reaches the pipes when the body is not multipart.
  await admin.post("/assets", {});
  await admin.post("/assets", { fileCreatedAt: "2024-01-01T00:00:00.000Z", fileModifiedAt: "2024-01-01T00:00:00.000Z" });
  await admin.post("/assets", "{bad", { "content-type": "application/json" });
  await admin.post("/assets", "fileCreatedAt=x", { "content-type": "application/x-www-form-urlencoded" });
  await admin.call("POST", "/assets");
  await admin.post("/assets", "plain", { "content-type": "text/plain" });

  // multer and busboy.
  await admin.post("/assets", multipart(dates()), FORM);
  await admin.post("/assets", multipart([...dates(), { name: "sidecarData", filename: "a.xmp", data: "<x/>" }]), FORM);
  await admin.post("/assets", multipart([...dates(), file("notes.txt")]), FORM);
  await admin.post("/assets", multipart([...dates(), file("photo.jpg", jpg, "photo")]), FORM);
  await admin.post("/assets", multipart([...dates(), file(), file("again.jpg")]), FORM);
  await admin.post("/assets", multipart([...dates(), file("empty.jpg", new Uint8Array())]), FORM);
  await admin.post("/assets", multipart([...dates(), file()]), { "content-type": "multipart/form-data" });
  await admin.post("/assets", multipart([...dates(), file()]), { "content-type": "multipart/mixed; boundary=imoraParityBoundary" });
  await admin.post("/assets", multipart([...dates(), file()]), { "content-type": "multipart/form-data;" });
  await admin.post("/assets", multipart([...dates(), file()], "imoraParityBoundary", false), FORM);
  await admin.post("/assets", multipart([{ header: "Broken header\r\n", data: "x" }]), FORM);
  await admin.post("/assets", multipart([{ header: "Content-Disposition: form-data\r\n", data: "x" }, ...dates(), file()]), FORM);
  await admin.post("/assets", multipart([...dates(), { name: "x", data: "a".repeat(1024 * 1024 + 1) }, file()]), FORM);
  await admin.post("/assets", multipart([...dates(), { filename: "noname.jpg", data: jpg }]), FORM);
  await admin.post("/assets", multipart([...dates(), { name: "assetData", filename: "", data: jpg }]), FORM);

  // the body pipe, after multer stored the file.
  await admin.post("/assets", multipart([file()]), FORM);
  await admin.post("/assets", multipart([...dates("2024-13-01", "yesterday"), file()]), FORM);
  for (const [name, value] of [
    ["duration", "-1"], ["duration", "1.5"], ["duration", "abc"], ["isFavorite", "yes"], ["visibility", "gone"],
    ["livePhotoVideoId", "x"], ["metadata", "not json"], ["metadata", '[{"key":1,"value":[]}]'], ["metadata", '{"key":"a"}'],
  ]) {
    await admin.post("/assets", multipart([...dates(), { name, data: value }, file()]), FORM);
  }
  await admin.post("/assets", multipart([...dates(), { name: "filename", data: "a.jpg" }, { name: "filename", data: "b.jpg" }, file()]), FORM);
  await admin.post("/assets", multipart([...dates(), { name: "filename", data: "renamed.txt" }, file()]), FORM);

  // successful uploads.
  const created = await admin.post("/assets", multipart([
    ...dates("2024-05-01T12:00:00+02:00", "2024-05-02T08:15:30.123Z"),
    { name: "isFavorite", data: "true" },
    { name: "visibility", data: "archive" },
    { name: "duration", data: "0" },
    { name: "metadata", data: JSON.stringify([{ key: "mobile-app", value: { iCloudId: "abc" } }]) },
    file("ignored.jpg"),
    { name: "sidecarData", filename: "photo.xmp", type: "application/xml", data: "<x:xmpmeta xmlns:x='adobe:ns:meta/'/>" },
  ]), FORM);
  expect("the upload is created", created.status === 201, created.data);
  await admin.post("/assets", multipart([...dates(), { name: "filename", data: "Holiday.JPG" }, file("second name.jpg", sample(samples.jpgB))]), FORM);
  await admin.post("/assets", multipart([...dates(), { name: "filename", data: "sidecar.JPG" }, file("x.jpg", mov.slice(20000, 30000)), { name: "sidecarData", filename: "x.xmp", data: "<x/>" }]), FORM);
  await admin.post("/assets", multipart([...dates(), file("second name.jpg")]), FORM);
  await admin.swap().post("/assets", multipart([...dates(), file("third.jpg")]), FORM);
  await user.post("/assets", multipart([...dates(), file("café über.jpg")]), FORM);
  await user.post("/assets", multipart([...dates(), { header: `Content-Disposition: form-data; name="assetData"; filename*=UTF-8''%E6%97%A5%E6%9C%AC.jpg\r\n`, data: sample(samples.jpgB) }]), FORM);

  // duplicates, by header before the body is read, then by checksum.
  await admin.post("/assets", new TextEncoder().encode("garbage"), { ...FORM, "x-immich-checksum": sha1(jpg) });
  await admin.post("/assets", new TextEncoder().encode("garbage"), { ...FORM, "x-immich-checksum": sha1(jpg, "base64") });
  await admin.post("/assets", multipart([...dates(), file()]), { ...FORM, "x-immich-checksum": "0000" });
  await user.post("/assets", multipart([...dates(), file("again.jpg")]), { ...FORM, "x-immich-checksum": sha1(jpg).toUpperCase() });

  // live photos.
  const video = await admin.post("/assets", multipart([...dates(), { name: "assetData", filename: "motion.mov", type: "video/quicktime", data: mov }, { name: "duration", data: "1500" }]), FORM);
  await admin.post("/assets", multipart([...dates(), { name: "livePhotoVideoId", data: "11111111-1111-4111-8111-111111111111" }, file("still.jpg", sample(samples.jpgB))]), FORM);
  await admin.post("/assets", multipart([...dates(), { name: "livePhotoVideoId", data: created.data.id }, file("still.jpg", sample(samples.jpgB))]), FORM);
  await user.post("/assets", multipart([...dates(), { name: "livePhotoVideoId", data: video.data.id }, file("still.jpg", mov.slice(0, 5000))]), FORM);
  await admin.post("/assets", multipart([...dates(), { name: "livePhotoVideoId", data: video.data.id }, file("still.jpg", sample(samples.jpgB))]), FORM);
  await admin.get(`/assets/${video.data.id}`);

  // quota.
  await admin.put(`/admin/users/${ids.fresh}`, { quotaSizeInBytes: 1000 });
  const fresh = await login(users.fresh);
  await fresh.post("/assets", multipart([...dates(), file("big.jpg")]), FORM);

  // shared links.
  const withUpload = await admin.post("/shared-links", { type: "ALBUM", albumId: ids.fixtureAlbum, allowUpload: true });
  const withoutUpload = await admin.post("/shared-links", { type: "ALBUM", albumId: ids.fixtureAlbum, allowUpload: false });
  const individual = await admin.post("/shared-links", { type: "INDIVIDUAL", assetIds: [created.data.id], allowUpload: true });
  const visitor = client();
  await visitor.post(`/assets?key=${withoutUpload.data.key}`, multipart([...dates(), file("visitor.jpg", mov.slice(100, 9000))]), FORM);
  await visitor.post(`/assets?key=${withoutUpload.data.key}`, multipart(dates()), FORM);
  await visitor.post(`/assets?key=${withUpload.data.key}`, multipart([...dates(), file("visitor.jpg", mov.slice(100, 9000))]), FORM);
  await visitor.post(`/assets?key=${individual.data.key}`, multipart([...dates(), file("visitor.jpg", mov.slice(9000, 20000))]), FORM);
  await visitor.post(`/assets?key=${individual.data.key}`, multipart([...dates(), file("visitor.jpg", mov.slice(100, 9000))]), FORM);
  await visitor.post(`/assets/bulk-upload-check?key=${withUpload.data.key}`, { assets: [] });

  // bulk upload checks.
  await admin.delete("/assets", { ids: [created.data.id] });
  const check = [
    { id: "hex", checksum: sha1(jpg) },
    { id: "base64", checksum: sha1(jpg, "base64") },
    { id: "trashed", checksum: sha1(jpg) },
    { id: "unknown", checksum: "ff".repeat(20) },
    { id: "odd", checksum: "abc" },
    { id: "bad", checksum: "zz" },
  ];
  await admin.post("/assets/bulk-upload-check", { assets: check });
  await user.post("/assets/bulk-upload-check", { assets: check });
  await admin.post("/assets/bulk-upload-check", { assets: [] });
  await admin.post("/assets/bulk-upload-check", {});
  await admin.post("/assets/bulk-upload-check", { assets: [{ id: 1 }, "x"] });
  await client().post("/assets/bulk-upload-check", { assets: [] });

  await db("uploaded assets", uploadRows());
  await db("usage", sql`select email, "quotaUsageInBytes" from "user" order by email`);
  run.record("files", await uploadFiles());
  run.record("jobs self", await queuedJobs(run.self));
  run.record("jobs other", await queuedJobs(run.other));
});

flow("profile images", async ({ login, client, db, run, ids }) => {
  const admin = await login(users.admin);
  const user = await login(users.user);
  const png = sample(samples.png);
  const jpg = sample(samples.jpg);

  await client().post("/users/profile-image", multipart([{ name: "file", filename: "me.jpg", data: jpg }]), FORM);
  await user.post("/users/profile-image", multipart([{ name: "file", filename: "me.txt", data: jpg }]), FORM);
  await user.post("/users/profile-image", multipart([{ name: "avatar", filename: "me.jpg", data: jpg }]), FORM);
  await user.post("/users/profile-image", multipart([]), FORM);
  await user.post("/users/profile-image", {});
  await user.post("/users/profile-image", multipart([{ name: "file", filename: "broken.jpg", data: new TextEncoder().encode("not an image") }]), FORM);
  await user.delete("/users/profile-image");

  const first = await user.post("/users/profile-image", multipart([{ name: "file", filename: "me.jpg", data: jpg }]), FORM);
  run.record("first path", String(first.data.profileImagePath).replace(/\/[^/]+$/, "/<file>"));
  await user.swap().post("/users/profile-image", multipart([{ name: "file", filename: "me.PNG", data: png }]), FORM);
  await user.get(`/users/${ids.user}/profile-image`);
  await admin.get(`/users/${ids.user}/profile-image`);
  await user.get("/users/me");
  await db("profile", sql`select email, regexp_replace("profileImagePath", '[0-9a-f-]{36}', 'x', 'g') as path, "profileChangedAt" > now() - interval '1 minute' as changed from "user" order by email`);
  await user.delete("/users/profile-image");
  await user.delete("/users/profile-image");
  await user.get(`/users/${ids.user}/profile-image`);
  run.record("jobs self", await queuedJobs(run.self));
  run.record("jobs other", await queuedJobs(run.other));
});

// runner.

async function runFlow(flow: Flow, self: Who, other: Who) {
  await drainQueues(60_000, true);
  if (flow.from === "empty") await restore("empty");
  else await restore("base");
  // the stored release check reaches every socket, 6.0.0 reads the same from gallery's 5.7.0 and imora's 0.0.0.
  await sql`update system_metadata set value = jsonb_set(value, '{releaseVersion}', '"v6.0.0"') where key = 'version-check-state'`;
  const run = new Run(self, other);

  let configDirty = false;
  const ctx: Ctx = {
    run,
    ids: fixture.ids,
    client: (role = "self") => new Client(run, role),
    async login(email, password = "password", role = "self", headers = {}) {
      const client = new Client(run, role);
      const response = await client.post("/auth/login", { email, password }, headers);
      if (response.status !== 201) run.failures.push(`login ${email} on ${client.server}: ${response.status} ${response.text}`);
      return client;
    },
    async authorize(client, redirectUri = `${web}/auth/login`, body = {}) {
      const { data } = await client.post("/oauth/authorize", { redirectUri, ...body });
      return data.url;
    },
    async oauth(hint, client = new Client(run, "self"), redirectUri = `${web}/auth/login`, role?: "self" | "other") {
      if (role) client = new Client(run, role);
      const url = new URL(await ctx.authorize(client, redirectUri));
      url.searchParams.set("login_hint", hint);
      const callbackUrl = (await fetch(url, { redirect: "manual" })).headers.get("location")!;
      const response = await client.post("/oauth/callback", { url: callbackUrl });
      return { client, callbackUrl, response };
    },
    async config(patch) {
      const config = structuredClone(fixture.config);
      patch(config);
      configDirty = true;
      await admin("PUT", "/system-config", config);
    },
    async db(label, query) {
      run.record(`db ${label}`, await query);
    },
    expect(label, condition, detail) {
      if (!condition) run.failures.push(`${label}: ${JSON.stringify(detail)?.slice(0, 300)}`);
    },
    async listen(source, role = "self", label = "connect") {
      const headers: Record<string, string> =
        source instanceof Client
          ? {
              ...source.headers,
              ...(source.cookies.size ? { cookie: [...source.cookies].map(([k, v]) => `${k}=${v}`).join("; ") } : {}),
            }
          : source;
      const listener = new Listener(run, role, headers);
      await listener.opened();
      listener.send("40");
      await listener.take(label);
      return listener;
    },
  };

  try {
    await flow.body(ctx);
  } catch (error) {
    run.failures.push(`threw: ${(error as Error).stack}`);
  }
  for (const listener of run.listeners) listener.ws.close();
  await drainQueues();
  if (configDirty) {
    await restore("base");
    await admin("PUT", "/system-config", fixture.config);
  }
  return run;
}

// integrity reports and a user by id. the reports point at an asset, an asset file, and at files in
// a folder of their own, so deleting one trashes, forgets or removes the right thing.
flow("integrity reports and users by id", async ({ login, client, ids, db, run }) => {
  const admin = await login(users.admin);
  const other = admin.swap();
  const user = await login(users.user, "password", "other");

  await admin.get(`/users/${ids.user}`);
  await user.get(`/users/${ids.admin}`);
  await other.get("/users/00000000-0000-4000-8000-000000000000");
  await other.get("/users/nope");
  const { data: limited } = await admin.post("/api-keys", { name: "limited", permissions: ["asset.read"] });
  await client("other").apiKey(limited.secret).get(`/users/${ids.admin}`);
  await client().apiKey(limited.secret).get("/admin/integrity/summary");

  const dir = `${MEDIA}/upload/integrity-api`;
  mkdirSync(dir, { recursive: true });
  writeFileSync(`${dir}/stray.jpg`, "stray bytes");
  writeFileSync(`${dir}/kept.jpg`, "kept bytes");
  const uid = Number(Bun.spawnSync(["id", "-u", "immich"]).stdout.toString());
  if (process.getuid?.() === 0) for (const path of [dir, `${dir}/stray.jpg`, `${dir}/kept.jpg`]) chownSync(path, uid, uid);
  const mine = await assetsOf(sql`select id from asset where "ownerId" = ${ids.admin} and "deletedAt" is null and visibility = 'timeline' order by id limit 3`);
  const [file] = await sql`select id, path from asset_file where "assetId" = ${mine[2]} order by id limit 1`;
  const [original] = await sql`select "originalPath" as path from asset where id = ${mine[0]}`;
  const report = async (type: string, path: string, assetId: string | null = null, fileAssetId: string | null = null) =>
    (await sql`insert into integrity_report (type, path, "assetId", "fileAssetId") values (${type}, ${path}, ${assetId}, ${fileAssetId}) returning id`)[0].id as string;
  const stray = await report("untracked_file", `${dir}/stray.jpg`);
  const gone = await report("untracked_file", `${dir}/gone.jpg`);
  const kept = await report("untracked_file", `${dir}/kept.jpg`);
  const missingAsset = await report("missing_file", original.path, mine[0]);
  const missingFile = await report("missing_file", file.path, null, file.id);
  const mismatch = await report("checksum_mismatch", `${dir}/kept.jpg`, mine[1]);

  await admin.get("/admin/integrity/summary");
  await user.get("/admin/integrity/summary");
  for (const type of ["untracked_file", "missing_file", "checksum_mismatch"]) {
    await other.get(`/admin/integrity/report?type=${type}`);
    await admin.get(`/admin/integrity/report/${type}/csv`);
  }
  await admin.get("/admin/integrity/report?type=nope&cursor=x");
  await admin.get("/admin/integrity/report");
  await admin.get("/admin/integrity/report?type=untracked_file&limit=1");
  await other.get(`/admin/integrity/report?type=untracked_file&cursor=${gone}`);
  await other.get("/admin/integrity/report?type=untracked_file&cursor=nope");
  await admin.get("/admin/integrity/report/nope/csv");

  await admin.get(`/admin/integrity/report/${stray}/file`);
  await other.get(`/admin/integrity/report/${kept}/file`);
  await admin.get("/admin/integrity/report/0195f0a1-2b3c-7d4e-8f90-123456789abc/file");
  await admin.get(`/admin/integrity/report/${ids.admin}/file`);
  await user.get(`/admin/integrity/report/${stray}/file`);

  await admin.delete(`/admin/integrity/report/${stray}`);
  run.record("stray on disk", existsSync(`${dir}/stray.jpg`));
  await other.delete(`/admin/integrity/report/${gone}`);
  await admin.delete(`/admin/integrity/report/${missingAsset}`);
  await other.delete(`/admin/integrity/report/${missingFile}`);
  await admin.delete(`/admin/integrity/report/${mismatch}`);
  await admin.delete("/admin/integrity/report/0195f0a1-2b3c-7d4e-8f90-123456789abc");
  await admin.delete(`/admin/integrity/report/${ids.admin}`);
  run.record("kept on disk", existsSync(`${dir}/kept.jpg`));
  await db("reports", sql`select type, replace(path, ${dir}, '<dir>') as path, "assetId", "fileAssetId" from integrity_report order by type, path`);
  await db("assets", sql`select id, status, "deletedAt" is not null as trashed from asset where id in ${sql(mine)} order by id`);
  await db("file", sql`select count(*)::int as n from asset_file where id = ${file.id}`);

  await sql`update "user" set "deletedAt" = now() where id = ${ids.user}`;
  await admin.get(`/users/${ids.user}`);
});

// the server's mode, from each of the two servers, once both answer again.
async function waitForMode(maintenance: boolean) {
  for (let i = 0; i < 240; i++) {
    const modes = await Promise.all(
      Object.values(servers).map((url) =>
        fetch(`${url}/api/server/config`)
          .then((r) => (r.ok ? r.json() : undefined))
          .then((config) => config && !!config.maintenanceMode)
          .catch(() => undefined),
      ),
    );
    if (modes.every((mode) => mode === maintenance)) return;
    await Bun.sleep(500);
  }
  throw new Error(`the servers did not come back ${maintenance ? "in" : "out of"} maintenance mode`);
}

// maintenance mode: the routes of a running server, then the maintenance server both restart into,
// its token taken from the cookie of one server and used on the other.
flow("maintenance mode", async ({ login, client, run, db }) => {
  const admin = await login(users.admin);
  const user = await login(users.user, "password", "other");
  const anon = client();
  await anon.get("/admin/maintenance/status");
  await anon.swap().post("/admin/maintenance/login", {});
  await anon.post("/admin/maintenance/login", { token: 5 });
  await admin.get("/admin/maintenance/detect-install");
  await user.get("/admin/maintenance/detect-install");
  await admin.post("/admin/maintenance", {});
  await admin.swap().post("/admin/maintenance", { action: "restore_database" });
  await admin.post("/admin/maintenance", { action: "x", restoreBackupFilename: 5 });
  await user.post("/admin/maintenance", { action: "start" });
  await admin.post("/admin/maintenance", { action: "end" });

  try {
    await admin.post("/admin/maintenance", { action: "start" });
    await waitForMode(true);
    await db("mode", sql`select value - 'secret' as value, length(value->>'secret') as secret from system_metadata where key = 'maintenance-mode'`);
    const token = admin.cookies.get("immich_maintenance_token")!;
    const visitor = client();
    for (const path of ["/server/config", "/server/ping", "/server/version", "/server/version-history", "/server/features", "/users/me", "/admin/maintenance/status"]) {
      await visitor.get(path);
    }
    await visitor.swap().get("/admin/maintenance/detect-install");
    await visitor.post("/admin/maintenance", { action: "end" });
    await visitor.post("/admin/maintenance/login", {});
    await visitor.post("/admin/maintenance/login", { token: "nope" });
    await visitor.swap().post("/admin/maintenance/login", { token });
    await visitor.get("/admin/maintenance/status");
    await visitor.post("/admin/maintenance", { action: "nope" });
    await visitor.post("/admin/maintenance", { action: "restore_database" });
    await visitor.swap().post("/admin/maintenance", { action: "start" });
    await Bun.sleep(500);
    await visitor.get("/admin/maintenance/status");
    const cookie = client();
    cookie.cookies.set("immich_maintenance_token", token);
    await cookie.post("/admin/maintenance/login", {});
    await cookie.swap().post("/admin/maintenance", { action: "end" });
  } finally {
    await waitForMode(false).catch(async () => {
      await sql`update system_metadata set value = '{"isMaintenanceMode":false}' where key = 'maintenance-mode'`;
      for (const who of ["gallery", "imora"]) Bun.spawnSync(["systemctl", "restart", `imora-parity-${who}`]);
      await waitForMode(false);
    });
  }
  await db("ended", sql`select value from system_metadata where key = 'maintenance-mode'`);
  await client().get("/admin/maintenance/status");
});

// paths where two normalized values differ, with key order reported on its own.
function compare(gallery: unknown, imora: unknown, path = "", out: string[] = []) {
  const show = (value: unknown) => JSON.stringify(value)?.slice(0, 400);
  if (gallery && imora && typeof gallery === "object" && typeof imora === "object" && Array.isArray(gallery) === Array.isArray(imora)) {
    const g = Object.keys(gallery);
    const i = Object.keys(imora);
    for (const key of new Set([...g, ...i])) {
      compare((gallery as any)[key], (imora as any)[key], `${path}.${key}`, out);
    }
    const shared = g.filter((key) => i.includes(key));
    if (!Array.isArray(gallery) && shared.join() !== i.filter((key) => g.includes(key)).join()) {
      out.push(`${path || "."} key order\n        gallery: ${g.join(",")}\n        imora:   ${i.join(",")}`);
    }
  } else if (JSON.stringify(gallery) !== JSON.stringify(imora)) {
    out.push(`${path || "."}\n        gallery: ${show(gallery)}\n        imora:   ${show(imora)}`);
  }
  return out;
}

// runs `a` (gallery as self) and `b` (imora as self) mirror each other, so a self
// step of `a` and an other step of `b` both come from gallery.
function diff(a: Run, b: Run) {
  const problems: string[] = [];
  const length = Math.max(a.entries.length, b.entries.length);
  for (let i = 0; i < length; i++) {
    const left = a.entries[i];
    const right = b.entries[i];
    const label = left?.label ?? right?.label ?? "";
    if (left?.label !== right?.label) {
      problems.push(`#${i + 1} steps diverge: ${left?.label} / ${right?.label}`);
      break;
    }
    const [gallery, imora] = label.startsWith("other") ? [right?.value, left?.value] : [left?.value, right?.value];
    const paths = compare(gallery, imora);
    if (paths.length) problems.push(`#${i + 1} ${label}\n      ${paths.join("\n      ")}`);
  }
  return problems;
}

await bootstrap();

let failed = 0;
const contract = new Set<string>();
for (const flow of flows) {
  if (filter && !flow.name.includes(filter)) continue;
  const a = await runFlow(flow, "gallery", "imora");
  const b = await runFlow(flow, "imora", "gallery");
  const problems = [
    ...a.failures.map((f) => `gallery first: ${f}`),
    ...b.failures.map((f) => `imora first: ${f}`),
    ...diff(a, b),
  ];
  for (const violation of [...a.contract, ...b.contract]) contract.add(violation);
  console.log(`${problems.length ? "FAIL" : "ok  "} ${flow.name} (${a.entries.length} steps)`);
  if (process.env.VERBOSE) {
    for (const entry of a.entries) {
      const value = entry.value as { status?: number; body?: { message?: string }; frames?: unknown[] };
      if (value?.frames) console.log(`      ${entry.label} ${JSON.stringify(value).slice(0, 260)}`);
      else if (value?.status === undefined) console.log(`      ${entry.label} ${JSON.stringify(value).slice(0, 1200)}`);
      else console.log(`      ${entry.label} ${value?.status ?? ""} ${value?.body?.message ?? ""}`);
    }
  }
  for (const problem of problems.slice(0, 12)) console.log(`    ${problem}`);
  if (problems.length > 12) console.log(`    ... ${problems.length - 12} more`);
  if (problems.length) failed++;
}

if (contract.size) {
  console.log("\ncontract violations:");
  for (const violation of contract) console.log(`    ${violation}`);
}
console.log(`\n${failed ? `${failed} flows differ` : "all flows identical"}`);
process.exit(failed ? 1 : 0);
