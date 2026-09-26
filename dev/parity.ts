// compares imora with the gallery instance it runs next to. both share one
// database, so every request here must be read only or rejected before any write.
// usage: bun dev/parity.ts [gallery url] [imora url]
// set PARITY_API_KEY to an api key (any permissions) to include authenticated cases.

const gallery = process.argv[2] ?? "https://photos.vexcited.com";
const imora = process.argv[3] ?? "https://next.photos.vexcited.com";
const apiKey = process.env.PARITY_API_KEY;

type Case = {
  method: string;
  path: string;
  body?: string;
  type?: string;
  headers?: Record<string, string>;
  auth?: boolean;
};

const json = (value: unknown) => ({ body: JSON.stringify(value), type: "application/json" });
const zeroUuid = "00000000-0000-4000-8000-000000000000";

const cases: Case[] = [
  // public server endpoints.
  { method: "GET", path: "/server/ping" },
  { method: "GET", path: "/server/version" },
  { method: "GET", path: "/server/features" },
  { method: "GET", path: "/server/config" },
  { method: "HEAD", path: "/server/ping" },
  { method: "GET", path: "/server/about" },

  // routing.
  { method: "GET", path: "/nope" },
  { method: "POST", path: "/server/ping" },
  { method: "DELETE", path: "/server/ping?x=<b>" },
  { method: "GET", path: "/auth/status" },

  // authentication sources.
  { method: "GET", path: "/users/me" },
  { method: "GET", path: "/users/me?apiKey=nope" },
  { method: "GET", path: "/users/me", headers: { "x-api-key": "nope" } },
  { method: "GET", path: "/users/me", headers: { authorization: "Bearer nope" } },
  { method: "GET", path: "/users/me", headers: { cookie: "immich_access_token=nope" } },
  { method: "GET", path: "/users/me", headers: { "x-immich-user-token": "nope" } },
  { method: "GET", path: "/users/me?sessionKey=nope" },
  { method: "GET", path: "/users/me?key=nope" },
  { method: "GET", path: "/users/me?slug=nope" },
  { method: "GET", path: "/users/me", headers: { "x-immich-share-key": "a".repeat(100) } },
  { method: "POST", path: "/auth/validateToken" },
  { method: "POST", path: "/auth/logout" },

  // login validation, password login is disabled on the instance.
  { method: "POST", path: "/auth/login" },
  { method: "POST", path: "/auth/login", body: "{}", type: "text/plain" },
  { method: "POST", path: "/auth/login", body: "", type: "application/json" },
  { method: "POST", path: "/auth/login", body: "null", type: "application/json" },
  { method: "POST", path: "/auth/login", body: '{"email":"x"', type: "application/json" },
  { method: "POST", path: "/auth/login", body: "[]", type: "application/json" },
  { method: "POST", path: "/auth/login", ...json({ email: "nope", password: 1 }) },
  { method: "POST", path: "/auth/login", ...json({ email: null }) },
  { method: "POST", path: "/auth/login", ...json({ email: "A@B.C", password: "x" }) },
  { method: "POST", path: "/auth/login", body: "email=a@b.c&password=x", type: "application/x-www-form-urlencoded" },
  { method: "POST", path: "/auth/admin-sign-up", ...json({}) },

  // oauth, none of these reach a successful login.
  { method: "POST", path: "/oauth/authorize", ...json({}) },
  { method: "POST", path: "/oauth/authorize", ...json({ redirectUri: 5, state: null }) },
  { method: "POST", path: "/oauth/authorize", ...json({ redirectUri: "https://next.photos.vexcited.com/auth/login" }) },
  { method: "POST", path: "/oauth/authorize", ...json({ redirectUri: "app.immich:///oauth-callback", state: "s", codeChallenge: "c" }) },
  { method: "POST", path: "/oauth/callback", ...json({}) },
  { method: "POST", path: "/oauth/callback", ...json({ url: "" }) },
  { method: "POST", path: "/oauth/callback", ...json({ url: "https://x/auth/login?code=a&state=b" }) },
  { method: "POST", path: "/oauth/callback", ...json({ url: "https://x/auth/login?code=a&state=b", state: "b" }) },
  { method: "POST", path: "/oauth/callback", headers: { cookie: "immich_oauth_state=b" }, ...json({ url: "https://x/auth/login?code=a&state=b" }) },
  { method: "POST", path: "/oauth/callback", ...json({ url: "https://x/auth/login?code=a&state=b", state: "b", codeVerifier: "c" }) },
  { method: "POST", path: "/oauth/backchannel-logout", ...json({}) },
  { method: "POST", path: "/oauth/backchannel-logout", ...json({ logout_token: "nope" }) },
  { method: "POST", path: "/oauth/backchannel-logout", body: "logout_token=nope", type: "application/x-www-form-urlencoded" },
  { method: "GET", path: "/oauth/mobile-redirect?code=1&state=%3Cx%3E" },
  { method: "GET", path: "/oauth/mobile-redirect?code=1?state=2&a=<b>" },
  { method: "GET", path: "/oauth/mobile-redirect" },
  { method: "POST", path: "/oauth/link", ...json({}) },

  // people, none of these get past authentication.
  { method: "GET", path: "/people" },
  { method: "GET", path: "/people/statistics" },
  { method: "GET", path: `/people/${zeroUuid}/thumbnail` },
  { method: "GET", path: "/faces?id=nope" },
  { method: "GET", path: "/search/person?name=a" },
  { method: "POST", path: "/people/merge", ...json({ ids: [] }) },

  // search, none of these get past authentication.
  { method: "POST", path: "/search/metadata", ...json({}) },
  { method: "POST", path: "/search/smart", ...json({ query: "x" }) },
  { method: "GET", path: "/search/explore" },
  { method: "GET", path: "/search/suggestions?type=country" },
  { method: "GET", path: "/search/places?name=paris" },

  // authenticated reads and requests rejected by validation.
  { auth: true, method: "GET", path: "/users/me" },
  { auth: true, method: "GET", path: "/auth/status" },
  { auth: true, method: "POST", path: "/auth/validateToken" },
  { auth: true, method: "GET", path: "/server/about" },
  { auth: true, method: "GET", path: "/sessions" },
  { auth: true, method: "GET", path: "/api-keys" },
  { auth: true, method: "GET", path: "/api-keys/me" },
  { auth: true, method: "GET", path: "/api-keys/nope" },
  { auth: true, method: "GET", path: `/api-keys/${zeroUuid}` },
  { auth: true, method: "GET", path: `/users/${zeroUuid}/profile-image` },
  { auth: true, method: "GET", path: "/users/nope/profile-image" },
  { auth: true, method: "POST", path: "/api-keys", ...json({ permissions: [] }) },
  { auth: true, method: "POST", path: "/api-keys", ...json({ name: null, permissions: ["nope", 1] }) },
  { auth: true, method: "PUT", path: `/api-keys/${zeroUuid}`, ...json({ permissions: "all" }) },
  { auth: true, method: "POST", path: "/sessions", ...json({ duration: 0, deviceOS: 1 }) },
  { auth: true, method: "POST", path: "/sessions", ...json({ duration: 1.5 }) },
  { auth: true, method: "POST", path: "/sessions", ...json({ duration: 1e300 }) },
  { auth: true, method: "PUT", path: "/sessions/nope", ...json({}) },
  { auth: true, method: "PATCH", path: `/sessions/${zeroUuid}`, ...json({ isPendingSyncReset: "yes" }) },
  { auth: true, method: "DELETE", path: `/sessions/${zeroUuid}` },
  { auth: true, method: "POST", path: `/sessions/${zeroUuid}/lock` },
  { auth: true, method: "POST", path: "/auth/change-password", ...json({ password: 1, newPassword: "short" }) },
  { auth: true, method: "POST", path: "/auth/pin-code", ...json({ pinCode: "12" }) },
  { auth: true, method: "PUT", path: "/auth/pin-code", ...json({ pinCode: "abc", password: false }) },
  { auth: true, method: "POST", path: "/auth/session/unlock", ...json({}) },
  { auth: true, method: "POST", path: "/auth/session/lock" },
  { auth: true, method: "POST", path: "/search/metadata", ...json({ size: 5, withExif: true, city: "Paris" }) },
  { auth: true, method: "POST", path: "/search/statistics", ...json({ isFavorite: true }) },
  { auth: true, method: "POST", path: "/search/metadata", ...json({ size: 0, filter: {} }) },
  { auth: true, method: "GET", path: "/search/explore" },
  { auth: true, method: "GET", path: "/search/cities" },
  { auth: true, method: "GET", path: "/search/places?name=paris" },
  { auth: true, method: "GET", path: "/search/suggestions?type=country&includeNull=true" },
  { auth: true, method: "GET", path: "/search/suggestions/tags" },
  { auth: true, method: "GET", path: "/search/suggestions/filters?withSharedSpaces=true" },
  { auth: true, method: "GET", path: "/search/suggestions?type=nope" },
  { auth: true, method: "GET", path: "/people?withSharedSpaces=true&withHidden=true&size=5" },
  { auth: true, method: "GET", path: "/people?size=5&type=pet" },
  { auth: true, method: "GET", path: "/people/statistics?withSharedSpaces=true" },
  { auth: true, method: "GET", path: "/people/face-statistics?withSharedSpaces=true" },
  { auth: true, method: "GET", path: "/search/person?name=a&withSharedSpaces=true" },
  { auth: true, method: "GET", path: `/people/${zeroUuid}` },
  { auth: true, method: "GET", path: "/people?size=0&type=animal" },
  { auth: true, method: "POST", path: "/people/merge", ...json({ ids: ["nope"] }) },
  { auth: true, method: "PUT", path: `/people/${zeroUuid}`, ...json({ color: "blue", birthDate: 1 }) },
];

const HEADERS = [
  "content-type",
  "location",
  "cache-control",
  "accept-ranges",
  "content-security-policy",
  "x-content-type-options",
  "x-frame-options",
  "referrer-policy",
  "strict-transport-security",
  "cross-origin-opener-policy",
  "etag",
];

async function send(base: string, c: Case) {
  const headers: Record<string, string> = { "x-correlation-id": "parity01", ...c.headers };
  if (c.type) headers["content-type"] = c.type;
  if (c.auth) headers["x-api-key"] = apiKey!;
  const response = await fetch(`${base}/api${c.path}`, { method: c.method, headers, body: c.body, redirect: "manual" });
  return {
    status: response.status,
    body: await response.text(),
    headers: {
      ...Object.fromEntries(HEADERS.map((name) => [name, response.headers.get(name)])),
      // random values and expiry dates differ between two responses.
      "set-cookie": response.headers
        .getSetCookie()
        .map((cookie) => cookie.replace(/=[A-Za-z0-9_-]{43};/, "=<random>;").replace(/Expires=[^;]+/, "Expires=<date>"))
        .join("\n"),
    },
    correlation: response.headers.get("x-correlation-id"),
  };
}

let failures = 0;
let skipped = 0;
for (const c of cases) {
  if (c.auth && !apiKey) {
    skipped++;
    continue;
  }

  const [expected, actual] = await Promise.all([send(gallery, c), send(imora, c)]);
  const problems: string[] = [];

  if (expected.status !== actual.status) problems.push(`status ${expected.status} != ${actual.status}`);
  // authorize urls carry a random state and challenge.
  const comparable = (body: string) => body.replace(/(state|code_challenge)=[A-Za-z0-9_-]{43}/g, "$1=<random>");
  if (comparable(expected.body) !== comparable(actual.body)) problems.push(`body\n      gallery: ${expected.body.slice(0, 600)}\n      imora:   ${actual.body.slice(0, 600)}`);
  for (const name of [...HEADERS, "set-cookie"]) {
    // etags of different bodies differ, and file etags depend on the disk.
    if (name === "etag" && (expected.body !== actual.body || c.path.includes("profile-image"))) continue;
    if (expected.headers[name] !== actual.headers[name]) {
      problems.push(`header ${name}: ${expected.headers[name]} != ${actual.headers[name]}`);
    }
  }
  if (actual.correlation !== "parity01") problems.push(`correlation id not echoed: ${actual.correlation}`);

  const label = `${c.auth ? "[auth] " : ""}${c.method} ${c.path}${c.body !== undefined ? ` ${c.body.slice(0, 60)}` : ""}`;
  console.log(`${problems.length ? "FAIL" : "ok  "} ${label}`);
  for (const problem of problems) console.log(`    ${problem}`);
  if (problems.length) failures++;
}

console.log(`\n${cases.length - skipped - failures}/${cases.length - skipped} identical${skipped ? `, ${skipped} authenticated cases skipped` : ""}`);
process.exit(failures ? 1 : 0);
