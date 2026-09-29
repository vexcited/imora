// latency, throughput and memory of gallery's server and imora's on the same database, run on the
// container next to both: `dev/parity-env.sh bench`. read only routes; each endpoint is measured on
// both servers in alternating rounds, at one request at a time and at `CONCURRENCY` in flight.
// prints one json line per endpoint, server and concurrency, like the other benchmarks.

const servers = { gallery: "http://127.0.0.1:2285", imora: "http://127.0.0.1:2286" };
const seconds = Number(process.env.BENCH_SECONDS || 5);
const rounds = Number(process.env.ROUNDS || 3);
const concurrency = Number(process.env.CONCURRENCY || 16);
const filter = process.argv[2];

async function login(base: string) {
  const response = await fetch(`${base}/api/auth/login`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ email: "admin@imora.local", password: "password" }),
  });
  if (!response.ok) throw new Error(`login on ${base}: ${response.status}`);
  return (await response.json()).accessToken as string;
}

const tokens: Record<string, string> = {};
for (const [name, base] of Object.entries(servers)) tokens[name] = await login(base);
const get = (path: string) => async (base: string, token: string) =>
  fetch(`${base}${path}`, { headers: { authorization: `Bearer ${token}` } });
const post = (path: string, body: object) => async (base: string, token: string) =>
  fetch(`${base}${path}`, {
    method: "POST",
    headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
    body: JSON.stringify(body),
  });

// ids to read, taken from gallery so both servers read the same rows.
const probe = async (path: string, init?: RequestInit) =>
  (await fetch(`${servers.gallery}${path}`, { ...init, headers: { authorization: `Bearer ${tokens.gallery}`, "content-type": "application/json", ...init?.headers } })).json();
const buckets = (await probe("/api/timeline/buckets?visibility=timeline")) as { timeBucket: string; count: number }[];
const biggest = buckets.reduce((a, b) => (b.count > a.count ? b : a));
const bucket = await probe(`/api/timeline/bucket?visibility=timeline&timeBucket=${encodeURIComponent(biggest.timeBucket)}`);
const assetId: string = bucket.id[0];

const endpoints: [string, (base: string, token: string) => Promise<Response>][] = [
  ["GET /server/ping", get("/api/server/ping")],
  ["GET /server/features", get("/api/server/features")],
  ["GET /server/config", get("/api/server/config")],
  ["GET /users/me", get("/api/users/me")],
  ["GET /timeline/buckets", get("/api/timeline/buckets?visibility=timeline")],
  [`GET /timeline/bucket (${biggest.count} assets)`, get(`/api/timeline/bucket?visibility=timeline&timeBucket=${encodeURIComponent(biggest.timeBucket)}`)],
  ["GET /assets/:id", get(`/api/assets/${assetId}`)],
  ["GET /assets/:id/thumbnail", get(`/api/assets/${assetId}/thumbnail`)],
  ["POST /search/metadata (250)", post("/api/search/metadata", { size: 250, withExif: true })],
  ["GET /albums", get("/api/albums")],
  ["GET /people", get("/api/people")],
  ["GET /memories", get("/api/memories")],
  ["GET /map/markers", get("/api/map/markers")],
  ["POST /sync/stream (full)", post("/api/sync/stream", { types: ["AssetsV2", "AssetExifsV1", "AlbumsV2", "AlbumToAssetsV1", "PeopleV1", "AssetFacesV2"] })],
];

type Sample = { latencies: number[]; count: number; errors: number };
async function run(base: string, token: string, request: (b: string, t: string) => Promise<Response>, workers: number): Promise<Sample> {
  const sample: Sample = { latencies: [], count: 0, errors: 0 };
  const end = performance.now() + seconds * 1000;
  await Promise.all(
    Array.from({ length: workers }, async () => {
      while (performance.now() < end) {
        const start = performance.now();
        try {
          const response = await request(base, token);
          await response.arrayBuffer();
          if (!response.ok) sample.errors++;
        } catch {
          sample.errors++;
        }
        sample.latencies.push(performance.now() - start);
        sample.count++;
      }
    }),
  );
  return sample;
}

const percentile = (xs: number[], p: number) => {
  const sorted = [...xs].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length))];
};

// resident memory of each server's main process: from systemd on the container, or from
// `BENCH_PID_GALLERY` and `BENCH_PID_IMORA` elsewhere, read with `ps`.
const rss = async (unit: string, server: string) => {
  const given = process.env[`BENCH_PID_${server.toUpperCase()}`];
  if (given) return Number((await Bun.$`ps -o rss= -p ${given}`.quiet().nothrow().text()).trim() || 0) * 1024;
  const pid = (await Bun.$`systemctl show -p MainPID --value ${unit}`.quiet().nothrow().text()).trim();
  const status = await Bun.file(`/proc/${pid}/status`).text().catch(() => "");
  return Number(/VmRSS:\s+(\d+)/.exec(status)?.[1] ?? 0) * 1024;
};
const units = { gallery: "imora-parity-gallery", imora: "imora-parity-imora" };
// the names results are recorded under, `BENCH_LABELS=imora-before,imora` when both sides are imora.
const [galleryLabel, imoraLabel] = (process.env.BENCH_LABELS ?? "gallery,imora").split(",");
const label = (server: string) => (server === "gallery" ? galleryLabel : imoraLabel);
const memory: Record<string, number[]> = { gallery: [], imora: [] };

for (const [name, request] of endpoints) {
  if (filter && !name.includes(filter)) continue;
  for (const workers of [1, concurrency]) {
    const collected: Record<string, Sample[]> = { gallery: [], imora: [] };
    for (let round = 0; round < rounds; round++) {
      for (const [server, base] of Object.entries(servers)) {
        await run(base, tokens[server], request, workers); // warm up, not kept
        collected[server].push(await run(base, tokens[server], request, workers));
        memory[server].push(await rss(units[server as keyof typeof units], server));
      }
    }
    for (const [server, samples] of Object.entries(collected)) {
      const latencies = samples.flatMap((s) => s.latencies);
      const perSecond = samples.map((s) => s.count / seconds).sort((a, b) => a - b)[samples.length >> 1];
      console.log(JSON.stringify({
        crate: "imora-api",
        case: `${name}, ${workers} in flight`,
        impl: label(server),
        ns: percentile(latencies, 50) * 1e6,
        p99_ns: percentile(latencies, 99) * 1e6,
        per_second: perSecond,
        errors: samples.reduce((n, s) => n + s.errors, 0),
      }));
    }
  }
}
for (const [server, values] of Object.entries(memory)) {
  console.log(JSON.stringify({ crate: "imora-api", case: "resident memory after the runs", impl: label(server), bytes: Math.max(...values), ns: 0 }));
}
