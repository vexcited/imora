// compares imora with a gallery sharing its database, by default the isolated pair of
// dev/docker-parity.sh (`dev/docker-parity.sh parity`). every request here is read only or
// rejected before any write.
// usage: bun dev/parity.ts [gallery url] [imora url]
// set PARITY_API_KEY to an api key (any permissions) to include authenticated cases.

const gallery = process.argv[2] ?? "http://127.0.0.1:2285";
const imora = process.argv[3] ?? "http://127.0.0.1:2286";
const apiKey = process.env.PARITY_API_KEY;

type Case = {
  method: string;
  path: string;
  body?: string;
  type?: string;
  headers?: Record<string, string>;
  auth?: boolean;
  // outside the `/api` prefix, like gallery's `AppController`.
  root?: boolean;
};

const json = (value: unknown) => ({ body: JSON.stringify(value), type: "application/json" });
const zeroUuid = "00000000-0000-4000-8000-000000000000";

const cases: Case[] = [
  // public server endpoints.
  { method: "GET", path: "/server/ping" },
  { method: "GET", path: "/server/version" },
  { method: "GET", path: "/server/version-history" },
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
  { method: "POST", path: "/oauth/authorize", ...json({ redirectUri: "https://photos.vexcited.com/auth/login" }) },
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
  { method: "GET", path: "/system-config" },
  { method: "GET", path: "/system-config/defaults" },
  { method: "PUT", path: "/system-config", ...json({}) },
  { method: "GET", path: "/admin/users" },
  { method: "GET", path: "/users/me/preferences" },
  { method: "PUT", path: "/users/me", ...json({}) },
  { method: "GET", path: "/assets/statistics" },
  { method: "GET", path: "/memories" },
  { method: "GET", path: "/memories/statistics" },
  { method: "GET", path: "/memories/00000000-0000-4000-8000-000000000000" },
  { method: "POST", path: "/memories", ...json({}) },
  { method: "GET", path: "/search/suggestions?type=country" },
  { method: "GET", path: "/search/places?name=paris" },

  // authenticated reads and requests rejected by validation.
  { auth: true, method: "GET", path: "/users/me" },
  { auth: true, method: "GET", path: "/auth/status" },
  { auth: true, method: "POST", path: "/auth/validateToken" },
  { auth: true, method: "GET", path: "/server/about" },
  { auth: true, method: "GET", path: "/server/version-check" },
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
  { auth: true, method: "GET", path: "/users/me/preferences" },
  { auth: true, method: "GET", path: "/assets/statistics" },
  { auth: true, method: "GET", path: "/assets/statistics?visibility=x" },
  { auth: true, method: "PUT", path: "/users/me/preferences", ...json({ memories: { duration: 0 } }) },
  { auth: true, method: "GET", path: "/memories?order=desc&isUpcoming=false" },
  { auth: true, method: "GET", path: "/memories/statistics?isUpcoming=false" },
  { auth: true, method: "GET", path: "/memories?for=2024-13-01&size=0" },
  { auth: true, method: "POST", path: "/memories", ...json({ type: "on_this_day", data: {}, memoryAt: "2024-01-01T00:00:00Z" }) },
  { auth: true, method: "PUT", path: "/memories/00000000-0000-4000-8000-000000000000", ...json({}) },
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

  // the socket's http side, answered by engine.io and socket.io before express.
  { method: "GET", path: "/socket.io/" },
  { method: "GET", path: "/socket.io/?EIO=4&transport=polling" },
  { method: "GET", path: "/socket.io/?EIO=4&transport=websocket" },
  { method: "GET", path: "/socket.io/?EIO=3&transport=websocket" },
  { method: "GET", path: "/socket.io/?EIO=4&transport=websocket&sid=nope" },
  { method: "GET", path: "/socket.io/?transport=polling&transport=websocket" },
  { method: "GET", path: "/socket.io/foo?transport=websocket" },
  { method: "POST", path: "/socket.io/?EIO=4&transport=websocket" },
  { method: "DELETE", path: "/socket.io/?EIO=4&transport=websocket&sid=nope" },
  { method: "OPTIONS", path: "/socket.io/?EIO=4&transport=websocket", headers: { origin: "https://x.test", "access-control-request-method": "GET" } },
  { method: "OPTIONS", path: "/socket.io/", headers: { origin: "https://x.test", "access-control-request-headers": "x-a,x-b" } },
  { method: "GET", path: "/socket.io/?EIO=4&transport=websocket", headers: { origin: "https://x.test" } },
  { method: "GET", path: "/socket.io" },
  { method: "GET", path: "/socket.io/socket.io.js" },
  { method: "GET", path: "/socket.io/socket.io.min.js?v=1", headers: { "accept-encoding": "gzip" } },
  { method: "GET", path: "/socket.io/socket.io.esm.min.js.map", headers: { "accept-encoding": "br" } },
  { method: "GET", path: "/socket.io/socket.io.msgpack.min.js", headers: { "accept-encoding": "identity" } },
  { method: "GET", path: "/socket.io/socket.io.esm.js" },
  { method: "GET", path: "/socket.io/socket.io.js", headers: { "if-none-match": '"4.8.3"' } },
  { method: "GET", path: "/socket.io/socket.io.js", headers: { "if-none-match": 'W/"4.8.3"' } },
  { method: "POST", path: "/socket.io/socket.io.js.map" },
  { method: "OPTIONS", path: "/socket.io/socket.io.js" },

  // nest's routes outside `/api`.
  { method: "GET", path: "/.well-known/immich", root: true },
  { method: "HEAD", path: "/.well-known/immich", root: true },
  { method: "POST", path: "/.well-known/immich", root: true },
  { method: "GET", path: "/custom.css", root: true },
  { method: "GET", path: "/custom.css", root: true, headers: { "if-none-match": '"0-2jmj7l5rSw0yVb/vlWAYkK/YBwk"' } },
  { method: "DELETE", path: "/custom.css", root: true },

  // express' `compression`: vary on compressible answers, an encoding from 1kb on.
  ...["gzip, deflate, br", "gzip", "deflate", "br;q=0.5, gzip", "gzip;q=0.5, deflate;q=0.5", "identity", "*", "*;q=0, gzip;q=0", "compress", "GZIP", "gzip;q=abc", ""].map(
    (encoding) => ({ method: "GET", path: `/${"long".repeat(300)}`, headers: { "accept-encoding": encoding } }),
  ),
  { method: "HEAD", path: `/${"long".repeat(300)}`, headers: { "accept-encoding": "gzip" } },
  { method: "GET", path: "/long", headers: { "accept-encoding": "gzip" } },
  { method: "GET", path: "/server/ping", headers: { "accept-encoding": "gzip", "cache-control": "no-transform" } },
];

// headers only the socket's answers are compared on.
const SOCKET_HEADERS = ["access-control-allow-origin", "access-control-allow-methods", "access-control-allow-headers"];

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
  "vary",
  "content-encoding",
];

async function send(base: string, c: Case) {
  const headers: Record<string, string> = { "x-correlation-id": "parity01", ...c.headers };
  if (c.type) headers["content-type"] = c.type;
  if (c.auth) headers["x-api-key"] = apiKey!;
  const response = await fetch(`${base}${c.root ? "" : "/api"}${c.path}`, { method: c.method, headers, body: c.body, redirect: "manual" });
  return {
    status: response.status,
    body: await response.text(),
    headers: {
      ...Object.fromEntries([...HEADERS, ...SOCKET_HEADERS].map((name) => [name, response.headers.get(name)])),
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
  // authorize urls carry a random state and challenge, and each server reports its own version.
  const comparable = (body: string) =>
    // each server reports the tools it runs itself.
    (c.path === "/server/about" ? body.replace(/,"(nodejs|exiftool|ffmpeg|libvips|imagemagick)":"[^"]*"/g, "") : body)
      .replace(/(state|code_challenge)=[A-Za-z0-9_-]{43}/g, "$1=<random>")
      .replace(/\{"major":(5,"minor":7|0,"minor":0),"patch":0,"prerelease":null\}/g, "<server version>")
      .replace(/https?:\/\/[^"\s]+\/releases\/tag\/v(5\.7\.0|0\.0\.0)/g, "<version url>")
      .replace(/"v(5\.7\.0|0\.0\.0)"/g, '"<server version>"');
  if (comparable(expected.body) !== comparable(actual.body)) problems.push(`body\n      gallery: ${expected.body.slice(0, 600)}\n      imora:   ${actual.body.slice(0, 600)}`);
  const socket = c.path.startsWith("/socket.io");
  for (const name of [...HEADERS, ...(socket ? SOCKET_HEADERS : []), "set-cookie"]) {
    // etags of different bodies differ, and file etags depend on the disk.
    if (name === "etag" && (expected.body !== actual.body || c.path.includes("profile-image"))) continue;
    // a masked version can change the length.
    if (name === "content-length" && expected.body !== actual.body) continue;
    if (expected.headers[name] !== actual.headers[name]) {
      problems.push(`header ${name}: ${expected.headers[name]} != ${actual.headers[name]}`);
    }
  }
  if (actual.correlation !== expected.correlation) problems.push(`correlation id: ${expected.correlation} != ${actual.correlation}`);

  const encoding = c.headers?.["accept-encoding"] !== undefined ? ` [accept-encoding: ${c.headers["accept-encoding"]}]` : "";
  const label = `${c.auth ? "[auth] " : ""}${c.method} ${c.path.slice(0, 80)}${c.body !== undefined ? ` ${c.body.slice(0, 60)}` : ""}${encoding}`;
  console.log(`${problems.length ? "FAIL" : "ok  "} ${label}`);
  for (const problem of problems) console.log(`    ${problem}`);
  if (problems.length) failures++;
}

// upgrade requests, raw: fetch cannot send them. the answer's status line and body are compared.
async function rawUpgrade(base: string, path: string, headers: Record<string, string>, method = "GET") {
  const url = new URL(`${base}/api${path}`);
  const secure = url.protocol === "https:";
  const { connect } = secure ? await import("node:tls") : await import("node:net");
  const port = Number(url.port || (secure ? 443 : 80));
  return new Promise<string>((resolve) => {
    const socket = connect({ host: url.hostname, port, servername: url.hostname } as never, () => {
      const lines = [`${method} ${url.pathname}${url.search} HTTP/1.1`, `Host: ${url.host}`, "Connection: Upgrade", "Upgrade: websocket"];
      for (const [name, value] of Object.entries(headers)) lines.push(`${name}: ${value}`);
      socket.write(`${lines.join("\r\n")}\r\n\r\n`);
    });
    let data = "";
    const done = () => {
      socket.destroy();
      const [head, ...body] = data.split("\r\n\r\n");
      const status = head.split("\r\n")[0] ?? "";
      const type = /^content-type: (.*)$/im.exec(head)?.[1] ?? "";
      resolve(`${status} | ${type} | ${status.includes(" 101 ") ? "" : body.join("\r\n\r\n")}`);
    };
    socket.on("data", (chunk: Buffer) => {
      data += chunk.toString("latin1");
      if (data.includes(" 101 ") && data.includes("\r\n\r\n")) done();
    });
    socket.on("end", done);
    socket.on("error", done);
    setTimeout(done, 3000);
  });
}

const key = { "Sec-WebSocket-Key": "dGhlIHNhbXBsZSBub25jZQ==", "Sec-WebSocket-Version": "13" };
const upgrades: [string, string, Record<string, string>, string?][] = [
  ["unknown transport", "/socket.io/?EIO=4", key],
  ["unknown sid", "/socket.io/?EIO=4&transport=websocket&sid=nope", key],
  ["post handshake", "/socket.io/?EIO=4&transport=websocket", key, "POST"],
  ["missing key", "/socket.io/?EIO=4&transport=websocket", { "Sec-WebSocket-Version": "13" }],
  ["bad version", "/socket.io/?EIO=4&transport=websocket", { ...key, "Sec-WebSocket-Version": "12" }],
  ["accepted", "/socket.io/?EIO=4&transport=websocket", key],
];
for (const [name, path, headers, method] of upgrades) {
  const [expected, actual] = await Promise.all([rawUpgrade(gallery, path, headers, method), rawUpgrade(imora, path, headers, method)]);
  const ok = expected === actual;
  console.log(`${ok ? "ok  " : "FAIL"} upgrade: ${name}`);
  if (!ok) {
    console.log(`    gallery: ${expected}\n    imora:   ${actual}`);
    failures++;
  }
}

// websocket sessions: the frames each server sends for what the client writes, random ids masked.
async function session(base: string, writes: string[], headers: Record<string, string> = {}) {
  const url = `${base.replace(/^http/, "ws")}/api/socket.io/?EIO=4&transport=websocket`;
  const ws = new WebSocket(url, { headers } as never);
  const frames: string[] = [];
  let closed = "";
  await new Promise<void>((resolve) => {
    ws.onopen = () => writes.forEach((write, index) => setTimeout(() => ws.readyState === 1 && ws.send(write), 150 * (index + 1)));
    ws.onmessage = (event) => frames.push(String(event.data).replace(/"sid":"[A-Za-z0-9_-]{20}"/g, '"sid":"<id>"').replace(/"checkedAt":"[^"]*"/, '"checkedAt":"<date>"').replace(/\{"major":(5,"minor":7|0,"minor":0),"patch":0,"prerelease":null\}/g, "<server version>"));
    ws.onclose = (event) => {
      closed = `closed ${event.code}`;
      resolve();
    };
    ws.onerror = () => resolve();
    setTimeout(resolve, 150 * writes.length + 1500);
  });
  ws.close();
  return [...frames, closed].join("\n      ");
}

const sessions: [string, string[], boolean?][] = [
  ["connect without credentials", ["40"]],
  ["connect with an empty payload", ["40{}"]],
  ["unknown namespace", ["40/admin,"]],
  ["unknown namespace with auth", ['40/admin,{"token":"x"}']],
  ["event before connect", ['42["x"]']],
  ["disconnect before connect", ["41"]],
  ["ping from the client", ["2"]],
  ["pong", ["3"]],
  ["noop and upgrade", ["6", "5"]],
  ["unknown engine packet", ["9"]],
  ["message without data", ["4"]],
  ["invalid packet type", ["47"]],
  ["invalid json", ["40{"]],
  ["connect twice", ["40", "40"]],
  ["binary event before connect", ['451-["x",{"_placeholder":true,"num":0}]']],
  ["reserved event name", ['42["connect"]']],
  ["connected with credentials", ["40"], true],
  ["events and acks while connected", ["40", '42["hello",1]', '421["x"]', '43/,5["y"]', "41", "40"], true],
];
for (const [name, writes, auth] of sessions) {
  if (auth && !apiKey) {
    skipped++;
    continue;
  }
  const headers = auth ? { "x-api-key": apiKey! } : {};
  const [expected, actual] = await Promise.all([session(gallery, writes, headers), session(imora, writes, headers)]);
  const ok = expected === actual;
  console.log(`${ok ? "ok  " : "FAIL"} ${auth ? "[auth] " : ""}socket: ${name}`);
  if (!ok) {
    console.log(`    gallery: ${expected}\n    imora:   ${actual}`);
    failures++;
  }
}

const total = cases.length + upgrades.length + sessions.length;
console.log(`\n${total - skipped - failures}/${total - skipped} identical${skipped ? `, ${skipped} authenticated cases skipped` : ""}`);
process.exit(failures ? 1 : 0);
