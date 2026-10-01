// end to end checks of the auth api against a running server and dev/mock-oidc.ts.
// the database is mutated, run `dev/db.sh reset` first.
// usage: bun dev/e2e.ts [server url] [mock oidc url]

import { checkResponse, schemas, validationBody } from "./contract";

const base = process.argv[2] ?? "http://localhost:2284";
const oidc = process.argv[3] ?? "http://localhost:9999";
const web = "http://localhost:5173";

let failures = 0;
const contractViolations = new Set<string>();
function check(name: string, condition: unknown, detail?: unknown) {
  console.log(`${condition ? "ok  " : "FAIL"} ${name}${condition ? "" : ` ${JSON.stringify(detail)}`}`);
  if (!condition) failures++;
}

class Client {
  cookies = new Map<string, string>();
  headers: Record<string, string> = {};

  async call(method: string, path: string, body?: unknown, extra: Record<string, string> = {}) {
    const headers: Record<string, string> = { ...this.headers, ...extra };
    if (this.cookies.size) headers.cookie = [...this.cookies].map(([k, v]) => `${k}=${v}`).join("; ");
    if (body !== undefined && !headers["content-type"]) headers["content-type"] = "application/json";
    const response = await fetch(`${base}/api${path}`, {
      method,
      headers,
      body: body === undefined ? undefined : typeof body === "string" ? body : JSON.stringify(body),
      redirect: "manual",
    });
    for (const cookie of response.headers.getSetCookie()) {
      const [pair] = cookie.split(";");
      const [key, value] = pair.split("=");
      if (value && !/Max-Age=0|1970/.test(cookie)) this.cookies.set(key, value);
      else this.cookies.delete(key);
    }
    const text = await response.text();
    const violation = checkResponse(method, path, response.status, text);
    if (violation) contractViolations.add(violation);
    let data: any = text;
    try {
      data = JSON.parse(text);
    } catch {}
    return { status: response.status, data, response };
  }

  get = (path: string, extra?: Record<string, string>) => this.call("GET", path, undefined, extra);
  post = (path: string, body?: unknown, extra?: Record<string, string>) => this.call("POST", path, body ?? {}, extra);
  put = (path: string, body?: unknown) => this.call("PUT", path, body ?? {});
  delete = (path: string, body?: unknown) => this.call("DELETE", path, body);
}

async function passwordLogin(email: string, password = "password") {
  const client = new Client();
  const { status, data } = await client.post("/auth/login", { email, password });
  return { client, status, data };
}

async function oauthLogin(hint: string, client = new Client(), path = "/oauth/callback") {
  const { data } = await client.post("/oauth/authorize", { redirectUri: `${web}/auth/login` });
  const authorizeUrl = new URL(data.url);
  authorizeUrl.searchParams.set("login_hint", hint);
  const redirect = await fetch(authorizeUrl, { redirect: "manual" });
  const callbackUrl = redirect.headers.get("location")!;
  return { client, callbackUrl, ...(await client.post(path, { url: callbackUrl })) };
}

// public server endpoints.
{
  const client = new Client();
  check("ping", (await client.get("/server/ping")).data.res === "pong");
  const config = await client.get("/server/config");
  check("server config", config.status === 200 && config.data.isInitialized === true, config.data);
  const features = await client.get("/server/features");
  check("server features", features.data.oauth === true && features.data.passwordLogin === true, features.data);
  const me = await client.get("/users/me");
  check("anonymous is rejected", me.status === 401 && me.data.message === "Authentication required", me.data);
}

// password login.
const admin = await passwordLogin("admin@imora.local");
{
  check("password login", admin.status === 201 && admin.data.accessToken, admin.data);
  check("login sets cookies", admin.client.cookies.get("immich_is_authenticated") === "true");
  const wrong = await passwordLogin("admin@imora.local", "nope");
  check("wrong password", wrong.status === 401 && wrong.data.message === "Incorrect email or password", wrong.data);
  const unknown = await passwordLogin("ghost@imora.local");
  check("unknown email", unknown.status === 401, unknown.data);

  check("validate token", (await admin.client.post("/auth/validateToken")).data.authStatus === true);
  const me = await admin.client.get("/users/me");
  check("users/me with cookie", me.status === 200 && me.data.email === "admin@imora.local", me.data);

  const bearer = new Client();
  bearer.headers.authorization = `Bearer ${admin.data.accessToken}`;
  check("users/me with bearer", (await bearer.get("/users/me")).status === 200);

  const status = await admin.client.get("/auth/status");
  check("auth status", status.data.password === true && status.data.pinCode === false, status.data);
}

// sessions.
{
  const sessions = await admin.client.get("/sessions");
  check("list sessions", sessions.status === 200 && sessions.data.some((s: any) => s.current), sessions.data);

  const created = await admin.client.post("/sessions", { deviceOS: "cli", deviceType: "test", duration: 60 });
  check("create child session", created.status === 201 && created.data.token && created.data.expiresAt, created.data);

  const child = new Client();
  child.headers["x-immich-session-token"] = created.data.token;
  check("child session works", (await child.get("/users/me")).status === 200);

  check("delete child session", (await admin.client.delete(`/sessions/${created.data.id}`)).status === 204);
  check("deleted session is rejected", (await child.get("/users/me")).status === 401);

  const other = await passwordLogin("user@imora.local");
  const foreign = await admin.client.delete(`/sessions/${(await other.client.get("/sessions")).data[0].id}`);
  check("cannot delete a foreign session", foreign.status === 400, foreign.data);
}

// api keys.
{
  const created = await admin.client.post("/api-keys", { name: "e2e", permissions: ["user.read", "apiKey.read"] });
  check("create api key", created.status === 201 && created.data.secret, created.data);

  const keyed = new Client();
  keyed.headers["x-api-key"] = created.data.secret;
  check("api key reads users/me", (await keyed.get("/users/me")).status === 200);
  const denied = await keyed.get("/sessions");
  check("api key permission denied", denied.status === 403 && denied.data.message.includes("session.read"), denied.data);
  check("api-keys/me", (await keyed.get("/api-keys/me")).data.id === created.data.id);
  const escalate = await keyed.post("/api-keys", { permissions: ["all"] });
  check("api key cannot create keys without permission", escalate.status === 403, escalate.data);

  const invalid = await admin.client.post("/api-keys", { permissions: ["nope"] });
  check("invalid permission rejected", invalid.status === 400, invalid.data);

  const rotated = await admin.client.post(`/api-keys/${created.data.id}/rotate`);
  check("rotate api key", rotated.status === 201 && rotated.data.secret !== created.data.secret, rotated.data);
  check("old key is rejected", (await keyed.get("/users/me")).status === 401);
  keyed.headers["x-api-key"] = rotated.data.secret;
  check("new key works", (await keyed.get("/users/me")).status === 200);

  const updated = await admin.client.put(`/api-keys/${created.data.id}`, { name: "renamed" });
  check("update api key", updated.data.name === "renamed", updated.data);
  check("delete api key", (await admin.client.delete(`/api-keys/${created.data.id}`)).status === 204);
  check("deleted key is rejected", (await keyed.get("/users/me")).status === 401);
}

// pin code and locked sessions.
{
  const c = admin.client;
  check("setup pin", (await c.post("/auth/pin-code", { pinCode: "123456" })).status === 204);
  check("setup pin twice fails", (await c.post("/auth/pin-code", { pinCode: "123456" })).status === 400);
  check("bad pin format", (await c.put("/auth/pin-code", { pinCode: "123456", newPinCode: "12" })).status === 400);
  check("wrong pin unlock", (await c.post("/auth/session/unlock", { pinCode: "000000" })).status === 400);
  check("unlock", (await c.post("/auth/session/unlock", { pinCode: "123456" })).status === 204);
  const unlocked = await c.get("/auth/status");
  check("session elevated", unlocked.data.isElevated === true && unlocked.data.pinExpiresAt, unlocked.data);
  check("lock", (await c.post("/auth/session/lock")).status === 204);
  check("session locked", (await c.get("/auth/status")).data.isElevated === false);
  check("change pin", (await c.put("/auth/pin-code", { password: "password", newPinCode: "654321" })).status === 204);
  check("reset pin", (await c.delete("/auth/pin-code", { pinCode: "654321" })).status === 204);
  check("pin removed", (await c.get("/auth/status")).data.pinCode === false);
}

// oauth.
{
  const login = await oauthLogin("admin");
  check("oauth callback", login.status === 201 && login.data.userEmail === "admin@imora.local", login.data);
  check("oauth cookie auth type", login.client.cookies.get("immich_auth_type") === "oauth");
  check("oauth state cookie cleared", !login.client.cookies.has("immich_oauth_state"));
  const me = await login.client.get("/users/me");
  check("oauth links by email", me.data.oauthId === "mock-admin", me.data);

  const replay = await login.client.post("/oauth/callback", { url: login.callbackUrl });
  check("oauth callback replay fails", replay.status === 400, replay.data);

  const created = await oauthLogin("new");
  check("oauth auto registers", created.status === 201 && created.data.isAdmin === false, created.data);
  check("new user named from profile", created.data.name === "New Person", created.data);
  const picture = await created.client.get(`/users/${created.data.userId}/profile-image`);
  check("oauth picture synced", picture.status === 200 && picture.response.headers.get("content-type") === "image/webp", picture.status);
  const missing = await login.client.get(`/users/${login.data.userId}/profile-image`);
  check("missing profile image", missing.status === 404, missing.data);

  const unlinked = await login.client.post("/oauth/unlink");
  check("oauth unlink", unlinked.status === 200 && unlinked.data.oauthId === "", unlinked.data);
  const linked = await oauthLogin("admin", login.client, "/oauth/link");
  check("oauth link", linked.status === 200 && linked.data.oauthId === "mock-admin", linked.data);
  const stolen = await oauthLogin("new", login.client, "/oauth/link");
  check("cannot link someone else's account", stolen.status === 400, stolen.data);

  const logout = await login.client.post("/auth/logout");
  const redirect = new URL(logout.data.redirectUri);
  check("oauth logout redirect", redirect.origin === oidc && redirect.searchParams.get("id_token_hint"), logout.data);
  check("logged out", (await login.client.get("/users/me")).status === 401);

  const mobile = await fetch(`${base}/api/oauth/mobile-redirect?code=1&state=2`, { redirect: "manual" });
  check("mobile redirect", mobile.headers.get("location") === "app.immich:///oauth-callback?code=1&state=2");
}

// back-channel logout.
{
  const user = await oauthLogin("user");
  check("oauth login as user", user.status === 201, user.data);
  const token = await (await fetch(`${oidc}/logout-token?sub=mock-user`)).text();
  const response = await user.client.call("POST", "/oauth/backchannel-logout", `logout_token=${token}`, {
    "content-type": "application/x-www-form-urlencoded",
  });
  check("backchannel logout", response.status === 200, response.data);
  check("backchannel session revoked", (await user.client.get("/users/me")).status === 401);
  const forged = await user.client.call("POST", "/oauth/backchannel-logout", `logout_token=${token}x`, {
    "content-type": "application/x-www-form-urlencoded",
  });
  check("forged logout token rejected", forged.status === 400, forged.data);
}

// immich 3.3 syncs the quota claim of an existing user on every login.
{
  const quota = await oauthLogin("quota");
  check("oauth quota claim synced", quota.status === 201 && (await quota.client.get("/users/me")).data.quotaSizeInBytes === 5 * 1024 ** 3, quota.data);
  const unlimited = await oauthLogin("unlimited");
  check("oauth quota claim of -1 is unlimited", (await unlimited.client.get("/users/me")).data.quotaSizeInBytes === null, unlimited.data);
}

// password change and logout.
{
  const first = await passwordLogin("user@imora.local");
  const second = await passwordLogin("user@imora.local");
  const wrong = await first.client.post("/auth/change-password", { password: "nope", newPassword: "password2" });
  check("change password needs current", wrong.status === 400, wrong.data);
  const changed = await first.client.post("/auth/change-password", { password: "password", newPassword: "password2" });
  check("change password", changed.status === 200, changed.data);
  check("other sessions revoked", (await second.client.get("/users/me")).status === 401);
  check("current session kept", (await first.client.get("/users/me")).status === 200);
  check("login with new password", (await passwordLogin("user@imora.local", "password2")).status === 201);

  const logout = await first.client.post("/auth/logout");
  check("password logout", logout.data.redirectUri === "/auth/login?autoLaunch=0", logout.data);
  check("cookies cleared", !first.client.cookies.has("immich_access_token"));
}

// validation errors, compared byte for byte with what gallery's zod schemas produce.
{
  const admin = await passwordLogin("admin@imora.local");
  const c = admin.client;
  const zero = "00000000-0000-4000-8000-000000000000";
  const cases: [string, string, unknown, typeof schemas.login, unknown?][] = [
    ["POST", "/auth/change-password", { password: 1, newPassword: "short" }, schemas.changePassword],
    ["POST", "/auth/pin-code", { pinCode: "12" }, schemas.pinCodeSetup],
    ["PUT", "/auth/pin-code", { pinCode: "abc", password: false }, schemas.pinCodeChange],
    ["DELETE", "/auth/pin-code", { pinCode: 5 }, schemas.pinCodeReset],
    ["POST", "/auth/session/unlock", { pinCode: "x" }, schemas.pinCodeReset],
    ["POST", "/sessions", { duration: 0, deviceOS: 1 }, schemas.sessionCreate],
    ["POST", "/sessions", { duration: 1.5 }, schemas.sessionCreate],
    ["POST", "/sessions", { duration: 0.5 }, schemas.sessionCreate],
    ["POST", "/sessions", { duration: 1e300 }, schemas.sessionCreate],
    ["POST", "/sessions", { duration: -1e300 }, schemas.sessionCreate],
    ["POST", "/sessions", { duration: "1", deviceType: [] }, schemas.sessionCreate],
    ["PUT", "/sessions/nope", {}, schemas.uuidParam, { id: "nope" }],
    ["DELETE", "/sessions/0000", undefined, schemas.uuidParam, { id: "0000" }],
    ["PATCH", `/sessions/${zero}`, { isPendingSyncReset: "yes" }, schemas.sessionUpdate],
    ["POST", "/api-keys", { permissions: [] }, schemas.apiKeyCreate],
    ["POST", "/api-keys", { name: null, permissions: ["nope", 1, "all"] }, schemas.apiKeyCreate],
    ["POST", "/api-keys", { permissions: "all" }, schemas.apiKeyCreate],
    ["PUT", `/api-keys/${zero}`, { permissions: [] }, schemas.apiKeyUpdate],
    ["GET", "/users/abc/profile-image", undefined, schemas.uuidParam, { id: "abc" }],
    ["POST", "/oauth/authorize", { redirectUri: 5, codeChallenge: null }, schemas.oauthConfig],
    ["POST", "/oauth/callback", { url: "", state: 1 }, schemas.oauthCallback],
    ["POST", "/auth/login", { email: "Not An Email", password: "x" }, schemas.login],
    ["POST", "/auth/login", { email: [] }, schemas.login],
  ];

  for (const [method, path, body, schema, input] of cases) {
    const response = await c.call(method, path, body);
    const expected = validationBody(schema, input ?? body);
    check(`validation ${method} ${path} ${JSON.stringify(body)}`, response.status === 400 && JSON.stringify(response.data) === expected, {
      expected,
      actual: response.data,
    });
  }

  const setup = await c.post("/auth/admin-sign-up", {});
  check("admin setup unavailable before validation", setup.status === 400 && setup.data.message === "Admin setup is not available", setup.data);
}

// the fork's library manifest, an admin route paged by asset id.
{
  const admin = await passwordLogin("admin@imora.local");
  const users = await admin.client.get("/admin/users");
  const target = users.data[0];
  const page = await admin.client.get(`/admin/users/${target.id}/library-manifest`);
  check(
    "library manifest",
    page.status === 200 && page.data.manifestSchemaVersion === 1 && page.data.owner.email === target.email && Array.isArray(page.data.assets),
    page.data,
  );
  const missing = await admin.client.get("/admin/users/00000000-0000-4000-8000-000000000000/library-manifest");
  check("library manifest of a missing user", missing.status === 404 && missing.data.message === "User not found", missing.data);
  const cursor = await admin.client.get(`/admin/users/${target.id}/library-manifest?cursor=nope`);
  check("library manifest cursor must be a uuid", cursor.status === 400 && cursor.data.errors?.[0]?.path?.[0] === "cursor", cursor.data);
  const user = await passwordLogin("user@imora.local", "password2");
  const denied = await user.client.get(`/admin/users/${target.id}/library-manifest`);
  check("library manifest needs an admin", denied.status === 403, denied.data);
}

for (const violation of contractViolations) check(`contract: ${violation}`, false);

console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
