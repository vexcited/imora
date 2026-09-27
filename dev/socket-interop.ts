// checks imora's socket against a real socket.io node using gallery's redis adapter version, both
// in one redis cluster, the way imora sits next to gallery.
// usage: bun socket-interop.ts, with imora on :2284 and dev/db.sh's redis on :6390.
import { createAdapter } from "@socket.io/redis-adapter";
import { Redis } from "ioredis";
import { Server } from "socket.io";
import { io as connect, type Socket } from "socket.io-client";

const imora = process.env.IMORA_URL ?? "http://localhost:2284";
const redis = { host: "localhost", port: Number(process.env.REDIS_PORT ?? 6390) };
const galleryPort = 2299;

let failures = 0;
const check = (name: string, ok: boolean, detail?: unknown) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${name}`);
  if (!ok) {
    failures++;
    if (detail !== undefined) console.log("     ", JSON.stringify(detail));
  }
};

const api = async (method: string, path: string, token: string, body?: unknown) => {
  const response = await fetch(`${imora}/api${path}`, {
    method,
    headers: { "content-type": "application/json", "x-immich-user-token": token },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  return { status: response.status, data: text ? JSON.parse(text) : undefined };
};

const login = await fetch(`${imora}/api/auth/login`, {
  method: "POST",
  headers: { "content-type": "application/json" },
  body: JSON.stringify({ email: "admin@imora.local", password: "password" }),
}).then((r) => r.json());
const token: string = login.accessToken;
const userId: string = login.userId;

// a gallery node: the same gateway options, the same adapter.
const pub = new Redis(redis);
const sub = pub.duplicate();
const gallery = new Server(galleryPort, { path: "/api/socket.io", transports: ["websocket"], cors: true });
gallery.adapter(createAdapter(pub, sub));
gallery.on("connection", (socket) => socket.join(userId));
const serverEvents: unknown[][] = [];
gallery.on("ConfigUpdate", (...args) => serverEvents.push(["ConfigUpdate", ...args]));
await new Promise((resolve) => setTimeout(resolve, 300));

type Received = [string, ...unknown[]];
const client = (url: string, headers: Record<string, string>) => {
  const socket: Socket = connect(url, { path: "/api/socket.io", transports: ["websocket"], extraHeaders: headers });
  const received: Received[] = [];
  socket.onAny((event, ...args) => received.push([event, ...args]));
  return { socket, received };
};
const until = async (predicate: () => boolean, ms = 3000) => {
  const start = Date.now();
  while (!predicate() && Date.now() - start < ms) await new Promise((r) => setTimeout(r, 20));
  return predicate();
};
const find = (received: Received[], event: string) => received.find(([name]) => name === event);

// connecting.
const unauthorized = client(imora, {});
await until(() => unauthorized.received.length > 0 && !unauthorized.socket.connected);
check("rejects a connection without credentials", find(unauthorized.received, "error")?.[1] === "unauthorized", unauthorized.received);
unauthorized.socket.close();

const onImora = client(imora, { "x-immich-user-token": token });
const onGallery = client(`http://localhost:${galleryPort}`, {});
await until(() => !!find(onImora.received, "on_server_version") && onGallery.socket.connected);
check("sends the server version", JSON.stringify(find(onImora.received, "on_server_version")?.[1]) === '{"major":5,"minor":7,"patch":0,"prerelease":null}', onImora.received);

// gallery to imora, dates and floats the way gallery's own node would print them.
gallery.to(userId).emit("on_upload_success", { id: "a", fileCreatedAt: new Date(Date.UTC(2026, 0, 2, 3, 4, 5, 6)), ratio: 1.5, tiny: 1e-7, missing: undefined, nothing: null });
await until(() => !!find(onImora.received, "on_upload_success"));
check(
  "forwards a gallery event",
  JSON.stringify(find(onImora.received, "on_upload_success")?.[1]) === '{"id":"a","fileCreatedAt":"2026-01-02T03:04:05.006Z","ratio":1.5,"tiny":1e-7,"nothing":null}',
  find(onImora.received, "on_upload_success"),
);
gallery.to("nobody-here").emit("on_person_thumbnail", "x");
gallery.emit("on_config_update");
await until(() => !!find(onImora.received, "on_config_update"));
check("forwards broadcasts but not other rooms", !find(onImora.received, "on_person_thumbnail") && !!find(onImora.received, "on_config_update"));

// imora to gallery.
const [asset] = (await api("POST", "/search/metadata", token, { size: 1 })).data.assets.items;
await api("DELETE", "/assets", token, { ids: [asset.id] });
await until(() => !!find(onGallery.received, "on_asset_trash") && !!find(onImora.received, "on_asset_trash"));
check("trash reaches both servers' clients", JSON.stringify(find(onGallery.received, "on_asset_trash")?.[1]) === JSON.stringify([asset.id]) && !!find(onImora.received, "on_asset_trash"));
await api("POST", "/trash/restore/assets", token, { ids: [asset.id] });
await until(() => !!find(onGallery.received, "on_asset_restore"));
check("restore reaches gallery's clients", !!find(onGallery.received, "on_asset_restore"));

const config = (await api("GET", "/system-config", token)).data;
await api("PUT", "/system-config", token, config);
await until(() => serverEvents.length > 0);
const update = serverEvents[0]?.[1] as { oldConfig?: unknown; newConfig?: unknown } | undefined;
check("config saves reach gallery's nodes", !!update?.oldConfig && !!update?.newConfig, serverEvents);

// cluster requests from a gallery node.
const sockets = await gallery.fetchSockets();
check("fetchSockets sees imora's socket", sockets.some((s) => s.id === onImora.socket.id), sockets.map((s) => s.id));
const rooms = await gallery.of("/").adapter.allRooms();
check("allRooms includes imora's rooms", rooms.has(onImora.socket.id!) && rooms.has(userId), [...rooms]);
gallery.in(onImora.socket.id!).socketsJoin("extra");
await new Promise((r) => setTimeout(r, 200));
gallery.to("extra").emit("joined");
await until(() => !!find(onImora.received, "joined"));
check("remote join", !!find(onImora.received, "joined"));

onImora.socket.on("AppRestartV1", (_state: unknown, ack?: (value: unknown) => void) => ack?.("seen"));
const acks = await gallery.timeout(1500).emitWithAck("AppRestartV1", { isMaintenanceMode: false }).catch((e) => e.responses ?? e);
check("broadcast acknowledgements", Array.isArray(acks) && acks.includes("seen"), acks);

const restart = await gallery.serverSideEmitWithAck("AppRestart", { isMaintenanceMode: false }).catch((e) => e);
check("AppRestart is acknowledged", Array.isArray(restart) && restart.includes("ok"), restart);
await until(() => !onImora.socket.connected, 2000);
await until(() => onImora.socket.connected, 5000);
check("imora drops its sockets on restart and clients reconnect", onImora.socket.connected);

gallery.in(userId).disconnectSockets();
await until(() => !onImora.socket.connected);
check("remote disconnect", !onImora.socket.connected);

onImora.socket.close();
onGallery.socket.close();
gallery.close();
pub.disconnect();
sub.disconnect();
console.log(failures ? `\n${failures} failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
