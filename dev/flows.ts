// replays auth flows against an isolated gallery and imora sharing one database,
// see dev/parity-env.sh, and diffs every response and the rows they leave behind.
// each flow runs twice, first with gallery as `self` and imora as `other`, then
// swapped, so tokens minted by one server are always used on the other too.
// usage (on the container): bun flows.ts [name filter]

import { SQL } from "bun";

import { checkResponse } from "./contract";

const servers = { gallery: "http://127.0.0.1:2285", imora: "http://127.0.0.1:2286" };
const oidc = "http://127.0.0.1:9999";
const web = "https://parity.imora.local";
const filter = process.argv[2];

const env = Object.fromEntries(
  (await Bun.file("/opt/immich/.env").text())
    .split("\n")
    .filter((line) => /^\w+=/.test(line))
    .map((line) => line.split(/=(.*)/s).slice(0, 2)),
);
const sql = new SQL({
  hostname: "127.0.0.1",
  database: "imora_parity",
  username: env.DB_USERNAME,
  password: env.DB_PASSWORD,
  max: 2,
});

// normalization, so two runs of one flow compare equal when only random values differ.

const uuid = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi;
const isoDate = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/;
const jwt = /eyJ[\w-]+\.[\w-]+\.[\w-]+/g;
const random = /(?<![\w/+-])[A-Za-z0-9+/_-]{32,}={0,2}(?![\w/+-])/g;

class Normalizer {
  ids = new Map<string, string>();

  text(value: string) {
    return value
      .replace(jwt, "<jwt>")
      .replace(uuid, (id) => {
        const key = id.toLowerCase();
        if (!this.ids.has(key)) this.ids.set(key, `<id${this.ids.size + 1}>`);
        return this.ids.get(key)!;
      })
      .replace(random, "<random>");
  }

  value(value: unknown): unknown {
    if (value instanceof Date) return "<date>";
    if (typeof value === "string") return isoDate.test(value) ? "<date>" : this.text(value);
    if (Array.isArray(value)) return value.map((item) => this.value(item));
    if (value instanceof Uint8Array) return `<bytes ${value.length}>`;
    if (value && typeof value === "object") {
      return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, this.value(item)]));
    }
    return value;
  }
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

  record(label: string, value: unknown) {
    this.entries.push({ label: this.normalizer.text(label), value: this.normalizer.value(value) });
  }
}

const HEADERS = ["content-type", "location", "cache-control", "content-disposition", "etag"];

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
    if (body instanceof FormData) payload = body;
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

    const violation = checkResponse(method, path, response.status, text);
    if (violation) this.run.contract.add(`${this.server}: ${violation}`);

    const isText = /json|text|html/.test(response.headers.get("content-type") ?? "");
    this.run.record(`${this.role} ${method} ${path}`, {
      status: response.status,
      body: isText ? data : `<${bytes.length} bytes ${Bun.hash(bytes).toString(16)}>`,
      headers: Object.fromEntries(
        HEADERS.map((name) => [name, response.headers.get(name)]).filter(([name, value]) => value !== null && name !== "etag"),
      ),
      // etags hash the raw body, so they only compare when nothing in it is random.
      ...(response.headers.get("etag") ? { etag: new Normalizer().text(text) === text && !/\d{4}-\d{2}-\d{2}T/.test(text) ? response.headers.get("etag") : "<etag>" } : {}),
      cookies: setCookies.map((cookie) => cookie.replace(/Expires=[^;]+/, "Expires=<date>")),
    });

    return { status: response.status, data, text, headers: response.headers };
  }

  get = (path: string, extra?: Record<string, string>) => this.call("GET", path, undefined, extra);
  post = (path: string, body: unknown = {}, extra?: Record<string, string>) => this.call("POST", path, body, extra);
  put = (path: string, body: unknown = {}, extra?: Record<string, string>) => this.call("PUT", path, body, extra);
  patch = (path: string, body: unknown = {}) => this.call("PATCH", path, body);
  delete = (path: string, body?: unknown) => this.call("DELETE", path, body);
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
  if (bytes[0] === 0xff && bytes[1] === 0xd8) return { format: "jpeg" };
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

// runner.

async function runFlow(flow: Flow, self: Who, other: Who) {
  if (flow.from === "empty") await restore("empty");
  else await restore("base");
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
  };

  try {
    await flow.body(ctx);
  } catch (error) {
    run.failures.push(`threw: ${(error as Error).stack}`);
  }
  if (configDirty) {
    await restore("base");
    await admin("PUT", "/system-config", fixture.config);
  }
  return run;
}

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
      const value = entry.value as { status?: number; body?: { message?: string } };
      console.log(`      ${entry.label} ${value?.status ?? ""} ${value?.body?.message ?? ""}`);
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
