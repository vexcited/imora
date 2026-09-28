// checks imora's bullmq client against bullmq itself, on a local imora started with
// `IMMICH_WORKERS_EXCLUDE=microservices REDIS_DBINDEX=2` (or with its workers): jobs imora queues read back through
// bullmq, jobs bullmq queues read back through imora's queue api, and the queue commands of both.
//
//   bun dev/bullmq-interop.ts [imora url]

import { Queue, Worker } from "bullmq";

const imora = process.argv[2] ?? "http://localhost:2284";
const prefix = "immich_bull";
const connection = { host: "localhost", port: Number(process.env.REDIS_PORT ?? 6390), db: Number(process.env.REDIS_DBINDEX ?? 2) };

let failures = 0;
const check = (label: string, ok: boolean, detail?: unknown) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${label}`);
  if (!ok) {
    failures++;
    if (detail !== undefined) console.log("    ", JSON.stringify(detail));
  }
};

const login = await fetch(`${imora}/api/auth/login`, {
  method: "POST",
  headers: { "content-type": "application/json" },
  body: JSON.stringify({ email: "admin@imora.local", password: "password" }),
});
const { accessToken } = (await login.json()) as { accessToken: string };
const api = async (method: string, path: string, body?: unknown) => {
  const response = await fetch(`${imora}/api${path}`, {
    method,
    headers: { authorization: `Bearer ${accessToken}`, ...(body === undefined ? {} : { "content-type": "application/json" }) },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  return { status: response.status, body: text ? JSON.parse(text) : undefined };
};

const queue = new Queue("thumbnailGeneration", {
  connection,
  prefix,
  defaultJobOptions: { attempts: 1, removeOnComplete: true, removeOnFail: false },
});
await queue.obliterate({ force: true });

// imora queues, bullmq reads.
const started = await api("PUT", "/jobs/thumbnailGeneration", { command: "start", force: false });
check("start answers the legacy shape", started.status === 200 && started.body.jobCounts.waiting === 1, started);
const [queued] = await queue.getJobs(["waiting"]);
check("bullmq reads imora's job", queued?.name === "AssetGenerateThumbnailsQueueAll", queued && queued.asJSON());
check("data survives", JSON.stringify(queued?.data) === JSON.stringify({ force: false }), queued?.data);
check("options match gallery's defaults", queued?.opts.attempts === 1 && queued?.opts.removeOnComplete === true && queued?.opts.removeOnFail === false, queued?.opts);
const again = await api("PUT", "/jobs/thumbnailGeneration", { command: "start" });
check("a second start is allowed while waiting", again.status === 200 && again.body.jobCounts.waiting === 2, again);

// bullmq queues, imora reads.
await queue.add("AssetGenerateThumbnails", { id: "00000000-0000-4000-8000-000000000001", source: "upload" });
await queue.add("PersonGenerateThumbnail", { id: "p" }, { priority: 1 });
await queue.add("AssetGenerateThumbnails", { id: "delayed" }, { delay: 60_000 });
const read = await api("GET", "/queues/thumbnailGeneration");
const counts = await queue.getJobCounts("active", "completed", "failed", "delayed", "waiting", "paused");
check("counts agree", JSON.stringify(read.body.statistics) === JSON.stringify(counts), { imora: read.body.statistics, bullmq: counts });
// a prioritized job sits outside the sampled states, as in gallery.
check("job types sampled", read.body.jobTypes?.length === 2, read.body.jobTypes);
const single = await api("GET", "/queues/thumbnailGeneration/jobs?status=waiting");
check("a single status is not an array", single.status === 400 && single.body.errors?.[0]?.expected === "array", single);
const jobs = await api("GET", "/queues/thumbnailGeneration/jobs?status=waiting&status=delayed");
const bullJobs = await queue.getJobs(["waiting", "delayed"], 0, 1000);
check(
  "job search agrees",
  JSON.stringify(jobs.body) === JSON.stringify(bullJobs.map((job) => ({ id: job.id, name: job.name, timestamp: job.timestamp, data: job.data }))),
  { imora: jobs.body, bullmq: bullJobs.map((job) => job.id) },
);

// pause, resume, empty.
await api("PUT", "/queues/thumbnailGeneration", { isPaused: true });
check("pause shows in bullmq", await queue.isPaused());
await queue.resume();
const resumed = await api("GET", "/queues/thumbnailGeneration");
check("resume shows in imora", resumed.body.isPaused === false, resumed.body);
const refused = await api("PUT", "/queues/backgroundTask", { isPaused: true });
check("background task cannot pause", refused.status === 400 && refused.body.message === "The BackgroundTask queue cannot be paused", refused);

// a bullmq worker processes imora's jobs, completing them like gallery's.
const processed: string[] = [];
const worker = new Worker("thumbnailGeneration", async (job) => void processed.push(job.name), {
  connection,
  prefix,
  name: "microservices",
});
const deadline = Date.now() + 10_000;
while (processed.length < 4 && Date.now() < deadline) await new Promise((r) => setTimeout(r, 100));
await worker.close();
check("bullmq worked imora's and its own jobs", processed.length === 4, processed);
const after = await api("GET", "/queues/thumbnailGeneration");
check("removeOnComplete dropped them", after.body.statistics.completed === 0 && after.body.statistics.waiting === 0, after.body);

const emptied = await api("DELETE", "/queues/thumbnailGeneration/jobs", { failed: true });
check("empty answers 204", emptied.status === 204, emptied);
check("delayed jobs survive a plain empty", (await queue.getDelayedCount()) === 1);

const manual = await api("POST", "/jobs", { name: "person-cleanup" });
const background = new Queue("backgroundTask", { connection, prefix });
const [cleanup] = await background.getJobs(["waiting"]);
check("manual jobs land on their queue", manual.status === 204 && cleanup?.name === "PersonCleanup", { manual, cleanup: cleanup?.name });

await queue.obliterate({ force: true });
await background.obliterate({ force: true });
await queue.close();
await background.close();
console.log(failures ? `\n${failures} failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
