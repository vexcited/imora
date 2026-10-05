// sends the same `/predict` requests to gallery's machine learning service and imora's, and reports
// every difference. `bun dev/ml-parity.ts <image folder> [count] [tasks]`, tasks among
// `clip,text,faces,pets,ocr`. the services are `ML_A` (gallery, :3003) and `ML_B` (imora, :3013).

import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

const A = process.env.ML_A ?? "http://127.0.0.1:3003";
const B = process.env.ML_B ?? "http://127.0.0.1:3013";
const folder = process.argv[2];
const count = Number(process.argv[3] ?? 50);
const tasks = (process.argv[4] ?? "clip,text,faces,pets,ocr").split(",");

const ENTRIES: Record<string, object> = {
  clip: { clip: { visual: { modelName: "ViT-B-32__openai" } } },
  faces: {
    "facial-recognition": {
      detection: { modelName: "buffalo_l", options: { minScore: 0.7 } },
      recognition: { modelName: "buffalo_l" },
    },
  },
  pets: {
    "pet-detection": {
      detection: { modelName: "rfdetr-nano", options: { minScore: 0.6 } },
      recognition: { modelName: "pet-recognition-base" },
    },
  },
  ocr: {
    ocr: {
      detection: { modelName: "PP-OCRv5_mobile", options: { minScore: 0.5, maxResolution: 736 } },
      recognition: { modelName: "PP-OCRv5_mobile", options: { minScore: 0.8 } },
    },
  },
};

const TEXTS = [
  "a dog on the beach",
  "  Two   people hiking, in the MOUNTAINS!  ",
  "birthday cake with candles",
  "",
  "un chat qui dort sur un canapé",
  "🐶🏖️",
  "a very long description ".repeat(20),
];

function files(dir: string): string[] {
  const out: string[] = [];
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    const stat = statSync(path);
    if (stat.isDirectory()) out.push(...files(path));
    else if (/\.(jpe?g|webp|png)$/i.test(name)) out.push(path);
  }
  return out;
}

async function predict(base: string, entries: object, body: { image?: Blob; text?: string }) {
  const form = new FormData();
  form.set("entries", JSON.stringify(entries));
  if (body.image) form.set("image", body.image);
  if (body.text !== undefined) form.set("text", body.text);
  const start = performance.now();
  // gunicorn drops idle connections after 2 seconds, a reused one can be reset on the way.
  const send = () => fetch(`${base}/predict`, { method: "POST", body: form });
  const response = await send().catch((error) => (error?.code === "ECONNRESET" ? send() : Promise.reject(error)));
  const text = await response.text();
  return { status: response.status, text, ms: performance.now() - start };
}

const embedding = (value: unknown) => (typeof value === "string" && value.startsWith("[") ? JSON.parse(value) : null);

/** where two json values differ, embeddings compared by their largest difference. */
function differences(a: unknown, b: unknown, path = "$", out: string[] = []): string[] {
  const ea = embedding(a), eb = embedding(b);
  if (ea && eb) {
    if (ea.length !== eb.length) out.push(`${path}: length ${ea.length} != ${eb.length}`);
    else {
      let max = 0;
      for (let i = 0; i < ea.length; i++) max = Math.max(max, Math.abs(ea[i] - eb[i]));
      if (max > 0) out.push(`${path}: embedding max diff ${max.toExponential(2)}`);
    }
    return out;
  }
  if (typeof a === "number" && typeof b === "number") {
    if (a !== b) out.push(`${path}: ${a} != ${b} (diff ${Math.abs(a - b).toExponential(2)})`);
    return out;
  }
  if (Array.isArray(a) && Array.isArray(b)) {
    if (a.length !== b.length) out.push(`${path}: ${a.length} items != ${b.length}`);
    for (let i = 0; i < Math.min(a.length, b.length); i++) differences(a[i], b[i], `${path}[${i}]`, out);
    return out;
  }
  if (a && b && typeof a === "object" && typeof b === "object") {
    const ka = Object.keys(a), kb = Object.keys(b);
    if (ka.join() !== kb.join()) out.push(`${path}: keys ${ka} != ${kb}`);
    for (const key of ka) if (key in (b as object)) differences((a as any)[key], (b as any)[key], `${path}.${key}`, out);
    return out;
  }
  if (a !== b) out.push(`${path}: ${JSON.stringify(a)?.slice(0, 80)} != ${JSON.stringify(b)?.slice(0, 80)}`);
  return out;
}

const tally: Record<string, { same: number; close: number; different: number; msA: number; msB: number }> = {};
async function compare(label: string, task: string, entries: object, body: { image?: Blob; text?: string }) {
  // one after the other, so each service's time is its own.
  const a = await predict(A, entries, body);
  const b = await predict(B, entries, body);
  const t = (tally[task] ??= { same: 0, close: 0, different: 0, msA: 0, msB: 0 });
  t.msA += a.ms;
  t.msB += b.ms;
  if (a.status === b.status && a.text === b.text) return void t.same++;
  let diffs: string[];
  try {
    diffs = a.status === b.status ? differences(JSON.parse(a.text), JSON.parse(b.text)) : [];
  } catch {
    diffs = [];
  }
  const onlyEmbeddings = diffs.length > 0 && diffs.every((d) => d.includes("embedding max diff"));
  if (onlyEmbeddings) t.close++;
  else t.different++;
  console.log(`${onlyEmbeddings ? "~" : "✗"} ${task} ${label}`);
  if (a.status !== b.status) console.log(`    status ${a.status} != ${b.status}\n    ${a.text.slice(0, 200)}\n    ${b.text.slice(0, 200)}`);
  for (const d of diffs.slice(0, 8)) console.log(`    ${d}`);
  if (!diffs.length && a.status === b.status) console.log(`    ${a.text.slice(0, 160)}\n    ${b.text.slice(0, 160)}`);
}

if (tasks.includes("text")) {
  for (const text of TEXTS) {
    await compare(JSON.stringify(text).slice(0, 40), "text", { clip: { textual: { modelName: "ViT-B-32__openai" } } }, { text });
    await compare(`${JSON.stringify(text).slice(0, 30)} fr`, "text", { clip: { textual: { modelName: "ViT-B-32__openai", options: { language: "fr" } } } }, { text });
  }
}

const images = folder ? files(folder) : [];
// a spread of the library, the same files every run.
const step = Math.max(1, Math.floor(images.length / count));
const picked = images.filter((_, i) => i % step === 0).slice(0, count);
for (const path of picked) {
  const image = new Blob([readFileSync(path)]);
  for (const task of tasks) {
    if (ENTRIES[task]) await compare(path.split("/").slice(-2).join("/"), task, ENTRIES[task], { image });
  }
}

for (const [task, t] of Object.entries(tally)) {
  const n = t.same + t.close + t.different;
  console.log(`${task}: ${t.same} identical, ${t.close} embeddings within float noise, ${t.different} different`);
  console.log(`  ${(t.msA / n).toFixed(0)} ms per request on ${A}, ${(t.msB / n).toFixed(0)} ms on ${B}`);
}
