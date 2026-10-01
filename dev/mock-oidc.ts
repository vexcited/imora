// a tiny openid connect provider for local development and e2e tests.
// it approves every authorization request for the user named by `login_hint`.
// it also stands in for the machine learning server's text encoder, at `/predict`.
// usage: bun dev/mock-oidc.ts [port] [host]

import { textEmbedding } from "./clip";

const port = Number(process.argv[2] ?? 9999);
const host = process.argv[3] ?? "localhost";
const issuer = `http://${host}:${port}`;
const clientId = "imora-dev";
const clientSecret = "imora-dev-secret";
const kid = "mock-key";

type Account = {
  sub: string;
  email?: string;
  name?: string;
  picture?: string;
  roles?: string[];
  immich_quota?: number;
  // only `sub` goes in the id token, the rest comes from userinfo.
  slim?: boolean;
  // userinfo answers with a signed jwt instead of json.
  signedUserinfo?: boolean;
};

const accounts: Record<string, Account> = {
  admin: { sub: "mock-admin", email: "admin@imora.local", name: "Admin" },
  user: { sub: "mock-user", email: "user@imora.local", name: "User" },
  new: { sub: "mock-new", email: "new@imora.local", name: "New Person", picture: `${issuer}/picture.png` },
  noemail: { sub: "mock-noemail", name: "No Email" },
  boss: { sub: "mock-boss", email: "boss@imora.local", name: "Boss", roles: ["admin"] },
  demoted: { sub: "mock-admin", email: "admin@imora.local", name: "Admin", roles: ["user"] },
  slim: { sub: "mock-slim", email: "Slim@Imora.Local", name: "Slim", slim: true },
  signed: { sub: "mock-signed", email: "signed@imora.local", name: "Signed", slim: true, signedUserinfo: true },
  thief: { sub: "mock-thief", email: "user@imora.local", name: "Thief" },
  // the user again, with a quota claim that each login syncs.
  quota: { sub: "mock-user", email: "user@imora.local", name: "User", immich_quota: 5 },
  unlimited: { sub: "mock-user", email: "user@imora.local", name: "User", immich_quota: -1 },
};

const { privateKey, publicKey } = (await crypto.subtle.generateKey(
  { name: "RSASSA-PKCS1-v1_5", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" },
  true,
  ["sign", "verify"],
)) as CryptoKeyPair;
const jwk = { ...(await crypto.subtle.exportKey("jwk", publicKey)), kid, alg: "RS256", use: "sig" };

const b64url = (data: string | ArrayBuffer) =>
  Buffer.from(typeof data === "string" ? new TextEncoder().encode(data) : new Uint8Array(data)).toString("base64url");

async function sign(claims: Record<string, unknown>) {
  const input = `${b64url(JSON.stringify({ alg: "RS256", typ: "JWT", kid }))}.${b64url(JSON.stringify(claims))}`;
  const signature = await crypto.subtle.sign("RSASSA-PKCS1-v1_5", privateKey, new TextEncoder().encode(input));
  return `${input}.${b64url(signature)}`;
}

// a 1x1 png served as the profile picture of the `new` account.
const picturePng = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

const codes = new Map<string, { account: Account; redirectUri: string; challenge?: string; sid: string }>();
const tokens = new Map<string, Account>();
const now = () => Math.floor(Date.now() / 1000);

const json = (body: unknown, status = 200) => Response.json(body, { status });

Bun.serve({
  port,
  hostname: host,
  async fetch(request) {
    const url = new URL(request.url);

    // broken discovery documents, to compare how servers report them.
    const broken = url.pathname.match(/^\/broken\/(\w+)\/\.well-known\/openid-configuration$/)?.[1];
    switch (broken) {
      case "404":
        return json({ error: "not_found" }, 404);
      case "500":
        return new Response("oops", { status: 500 });
      case "html":
        return new Response("<html></html>", { headers: { "content-type": "text/html" } });
      case "text":
        return new Response("{nope", { headers: { "content-type": "application/json" } });
      case "array":
        return json([]);
      case "issuer":
        return json({ issuer: "http://elsewhere", authorization_endpoint: `${issuer}/authorize`, token_endpoint: `${issuer}/token`, jwks_uri: `${issuer}/jwks` });
      case "slow":
        await Bun.sleep(3000);
        return json({ issuer: `${issuer}/broken/slow` });
    }

    switch (url.pathname) {
      case "/ping":
        return new Response("pong");
      case "/predict": {
        const form = await request.formData();
        const entries = JSON.parse(String(form.get("entries")));
        const text = form.get("text");
        if (!entries.clip?.textual || typeof text !== "string") return json({ detail: "unsupported" }, 422);
        return json({ clip: textEmbedding(text) });
      }
      case "/.well-known/openid-configuration":
        return json({
          issuer,
          authorization_endpoint: `${issuer}/authorize`,
          token_endpoint: `${issuer}/token`,
          userinfo_endpoint: `${issuer}/userinfo`,
          jwks_uri: `${issuer}/jwks`,
          end_session_endpoint: `${issuer}/end-session`,
          code_challenge_methods_supported: ["S256"],
          response_types_supported: ["code"],
          id_token_signing_alg_values_supported: ["RS256"],
        });

      case "/jwks":
        return json({ keys: [jwk] });

      case "/authorize": {
        const params = url.searchParams;
        if (params.get("client_id") !== clientId) return json({ error: "invalid_client" }, 400);
        const account = accounts[params.get("login_hint") ?? "admin"] ?? accounts.admin;
        const code = crypto.randomUUID();
        const redirectUri = params.get("redirect_uri")!;
        codes.set(code, {
          account,
          redirectUri,
          challenge: params.get("code_challenge") ?? undefined,
          sid: crypto.randomUUID(),
        });
        const target = new URL(redirectUri);
        target.searchParams.set("code", code);
        target.searchParams.set("state", params.get("state") ?? "");
        target.searchParams.set("iss", issuer);
        return Response.redirect(target.href, 302);
      }

      case "/token": {
        const form = await request.formData();
        const basic = request.headers.get("authorization")?.match(/^Basic (.+)$/)?.[1];
        const [basicId, basicSecret] = basic ? atob(basic).split(":").map(decodeURIComponent) : [];
        const id = basic ? basicId : form.get("client_id");
        const secret = basic ? basicSecret : form.get("client_secret");
        if (id !== clientId || secret !== clientSecret) {
          return json({ error: "invalid_client" }, 401);
        }
        const grant = codes.get(String(form.get("code")));
        codes.delete(String(form.get("code")));
        if (!grant || grant.redirectUri !== form.get("redirect_uri")) return json({ error: "invalid_grant" }, 400);
        if (grant.challenge) {
          const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(String(form.get("code_verifier"))));
          if (b64url(digest) !== grant.challenge) return json({ error: "invalid_grant", error_description: "pkce" }, 400);
        }
        const accessToken = crypto.randomUUID();
        tokens.set(accessToken, grant.account);
        const { sub, email, name, picture, roles, slim, immich_quota } = grant.account;
        const idToken = await sign({
          iss: issuer, aud: clientId, sub, sid: grant.sid, iat: now(), exp: now() + 300,
          ...(slim ? {} : { email, name, picture }),
          ...(roles && !slim ? { immich_role: roles } : {}),
          ...(immich_quota !== undefined && !slim ? { immich_quota } : {}),
        });
        return json({ access_token: accessToken, id_token: idToken, token_type: "Bearer", expires_in: 300 });
      }

      case "/userinfo": {
        const account = tokens.get(request.headers.get("authorization")?.replace(/^Bearer /, "") ?? "");
        if (!account) return json({ error: "invalid_token" }, 401);
        const { slim, signedUserinfo, roles, ...claims } = account;
        const profile = { ...claims, ...(roles ? { immich_role: roles } : {}) };
        if (signedUserinfo) {
          const token = await sign({ ...profile, iss: issuer, aud: clientId });
          return new Response(token, { headers: { "content-type": "application/jwt" } });
        }
        return json(profile);
      }

      case "/picture.png":
        return new Response(Buffer.from(picturePng, "base64"), { headers: { "content-type": "image/png" } });

      case "/end-session":
        return new Response("logged out");

      // test helper: the mails the smtp sink received, `?clear` empties the list.
      case "/smtp/messages": {
        const list = mails.map(({ from, to, data }) => ({ from, to, headers: headersOf(data), parts: partsOf(data) }));
        if (url.searchParams.has("clear")) mails.length = 0;
        return json(list);
      }

      // test helper: returns a signed back-channel logout token.
      case "/logout-token": {
        const token = await sign({
          iss: issuer, aud: clientId, iat: now(), jti: crypto.randomUUID(),
          events: { "http://schemas.openid.net/event/backchannel-logout": {} },
          ...(url.searchParams.get("sub") ? { sub: url.searchParams.get("sub") } : {}),
          ...(url.searchParams.get("sid") ? { sid: url.searchParams.get("sid") } : {}),
        });
        return new Response(token);
      }
    }

    return json({ error: "not_found" }, 404);
  },
});

// a smtp sink on the provider's port plus 26: it accepts any mail, `/smtp/messages` lists them.
type Mail = { from: string; to: string[]; data: string };
const mails: Mail[] = [];
// rfc 2047 encoded words, decoded so different encodings of one subject compare equal.
const words = (value?: string) =>
  value
    ?.replace(/\?=\s+=\?/g, "?==?")
    .replace(/=\?([^?]+)\?([bq])\?([^?]*)\?=/gi, (_, charset, kind, text) =>
      kind.toLowerCase() === "b"
        ? Buffer.from(text, "base64").toString("utf8")
        : decode(text.replace(/_/g, " "), "quoted-printable").toString("utf8"),
    );
const headersOf = (data: string) => {
  const head = data.split(/\r?\n\r?\n/)[0].replace(/\r?\n[ \t]+/g, " ");
  const pick = (name: string) => words(head.match(new RegExp(`^${name}: (.*)$`, "im"))?.[1]);
  return { subject: pick("Subject"), from: pick("From"), to: pick("To"), replyTo: pick("Reply-To") ?? null };
};
// every mime part in order: containers by type, text decoded, images by size and content id.
type Part = { type: string; body?: string; size?: number; cid?: string };
const unfold = (head: string) => head.replace(/\r?\n[ \t]+/g, " ");
const header = (head: string, name: string) => head.match(new RegExp(`^${name}:\\s*(.*)$`, "im"))?.[1]?.trim();
const decode = (body: string, encoding = "") => {
  if (/base64/i.test(encoding)) return Buffer.from(body.replace(/\s+/g, ""), "base64");
  if (/quoted-printable/i.test(encoding)) {
    const soft = body.replace(/=\r?\n/g, "");
    const bytes: number[] = [];
    for (let i = 0; i < soft.length; i++) {
      if (soft[i] === "=" && /^[0-9A-F]{2}$/i.test(soft.slice(i + 1, i + 3))) {
        bytes.push(parseInt(soft.slice(i + 1, i + 3), 16));
        i += 2;
      } else bytes.push(...Buffer.from(soft[i]));
    }
    return Buffer.from(bytes);
  }
  return Buffer.from(body);
};
const partsOf = (data: string, out: Part[] = []): Part[] => {
  const split = data.search(/\r?\n\r?\n/);
  const head = unfold(data.slice(0, split));
  const body = data.slice(split).replace(/^\r?\n\r?\n/, "");
  const type = (header(head, "Content-Type") ?? "text/plain").split(";")[0].trim().toLowerCase();
  if (type.startsWith("multipart/")) {
    out.push({ type });
    const boundary = header(head, "Content-Type")?.match(/boundary="?([^";]+)"?/i)?.[1];
    if (boundary) {
      for (const chunk of body.split(`--${boundary}`).slice(1)) {
        if (chunk.startsWith("--")) break;
        partsOf(chunk.replace(/^\r?\n/, ""), out);
      }
    }
  } else {
    const bytes = decode(body.replace(/\r?\n$/, ""), header(head, "Content-Transfer-Encoding"));
    if (type.startsWith("text/")) out.push({ type, body: bytes.toString("utf8").replace(/\r\n/g, "\n").replace(/\n$/, "") });
    else out.push({ type, size: bytes.length, cid: header(head, "Content-ID") });
  }
  return out;
};
Bun.listen<{ buffer: string; mail?: Mail; data: boolean }>({
  hostname: host,
  port: port + 26,
  socket: {
    open(socket) {
      socket.data = { buffer: "", data: false };
      socket.write("220 mock smtp\r\n");
    },
    data(socket, chunk) {
      socket.data.buffer += new TextDecoder().decode(chunk);
      let index;
      while ((index = socket.data.buffer.indexOf("\r\n")) >= 0) {
        const line = socket.data.buffer.slice(0, index);
        socket.data.buffer = socket.data.buffer.slice(index + 2);
        if (socket.data.data) {
          if (line === ".") {
            socket.data.data = false;
            mails.push(socket.data.mail!);
            socket.write("250 queued\r\n");
          } else socket.data.mail!.data += `${line.startsWith("..") ? line.slice(1) : line}\n`;
          continue;
        }
        const command = line.slice(0, 4).toUpperCase();
        if (command === "EHLO") socket.write("250-mock\r\n250-AUTH PLAIN LOGIN\r\n250 8BITMIME\r\n");
        else if (command === "HELO") socket.write("250 mock\r\n");
        else if (command === "AUTH") socket.write("235 ok\r\n");
        else if (command === "MAIL") {
          socket.data.mail = { from: line.match(/<(.*)>/)?.[1] ?? "", to: [], data: "" };
          socket.write("250 ok\r\n");
        } else if (command === "RCPT") {
          socket.data.mail?.to.push(line.match(/<(.*)>/)?.[1] ?? "");
          socket.write("250 ok\r\n");
        } else if (command === "DATA") {
          socket.data.data = true;
          socket.write("354 go on\r\n");
        } else if (command === "QUIT") {
          socket.write("221 bye\r\n");
          socket.end();
        } else socket.write("250 ok\r\n");
      }
    },
  },
});

console.log(`mock oidc provider listening on ${issuer}, smtp on ${host}:${port + 26}`);
