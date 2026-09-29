// runs every benchmark suite, imora's side and gallery's taking turns for `ROUNDS` rounds (3 by
// default) so background load falls on both alike, and writes the median of the rounds per case
// to bench/results/<name>.jsonl.
//
//   bun bench/run.ts [results name] [suite filter]
//
// the machine learning suite needs both services up, see docs/benchmarks.md, and is only run
// when named: `bun bench/run.ts local ml`.

import { $ } from "bun";
import { cpus, hostname } from "node:os";

const name = process.argv[2] ?? "local";
const only = process.argv[3];
const rounds = Number(process.env.ROUNDS ?? 3);
const root = new URL("..", import.meta.url).pathname;

type Line = { crate: string; case: string; impl: string; ns: number };
const suites: { name: string; rust?: string[]; node?: string }[] = [
  { name: "js", rust: ["imora-js"], node: "js.mjs" },
  { name: "html-to-text", rust: ["imora-html-to-text"], node: "html-to-text.mjs" },
  { name: "emails", rust: ["imora-emails"], node: "emails.mjs" },
  { name: "user-agent", rust: ["imora-user-agent"], node: "user-agent.mjs" },
  { name: "bullmq", rust: ["imora-bullmq"], node: "bullmq.mjs" },
  { name: "media", rust: ["imora-media"], node: "media.mjs" },
  // gallery caches its config in memory, there is no per request build to compare against.
  { name: "core", rust: ["imora-core"] },
  { name: "sync", rust: ["imora-sync"], node: "sync.mjs" },
  { name: "upload", rust: ["imora-upload"], node: "upload.mjs" },
  { name: "validation", rust: ["imora-library", "imora-assets"], node: "validation.mjs" },
  { name: "ml", node: "ml.mjs" },
];

// sharp's own libvips for imora too, and no operation cache on either side, see media.rs.
const sharpVips = (await $`ls ${root}bench/js/node_modules/@img/sharp-libvips-*/lib/libvips-cpp.*`.quiet().text()).trim().split("\n")[0];
const env = { ...process.env, IMORA_LIBVIPS: sharpVips, IMORA_VIPS_OPERATION_CACHE: "0" };

const selected = suites.filter((s) => (only ? s.name === only : s.name !== "ml"));
const binaries = new Map<string, string[]>();
for (const suite of selected.filter((s) => s.rust)) {
  const packages = suite.rust!.flatMap((p) => ["-p", p]);
  const out = await $`cargo bench ${packages} --no-run --message-format json`.cwd(root).env(env).quiet().text();
  for (const line of out.split("\n")) {
    if (!line.includes('"compiler-artifact"')) continue;
    const msg = JSON.parse(line);
    if (msg.target?.kind?.includes("bench") && msg.executable && suite.rust!.includes(msg.package_id.match(/([a-z-]+)[#@]/)?.[1] ?? msg.target.name))
      binaries.set(suite.name, [...(binaries.get(suite.name) ?? []), msg.executable]);
  }
}

const parse = (text: string): Line[] => text.split("\n").filter((l) => l.startsWith("{")).map((l) => JSON.parse(l));
const all: Line[] = [];
for (let round = 1; round <= rounds; round++) {
  for (const suite of selected) {
    console.error(`round ${round}/${rounds}: ${suite.name}`);
    for (const bin of binaries.get(suite.name) ?? []) all.push(...parse(await $`${bin}`.cwd(root).env(env).quiet().text()));
    if (suite.node) {
      const roundsEnv = suite.name === "ml" ? { ROUNDS: "1" } : {};
      all.push(...parse(await $`node ${suite.node}`.cwd(`${root}bench/js`).env({ ...env, ...roundsEnv }).quiet().text()));
    }
  }
}

const median = (xs: number[]) => [...xs].sort((a, b) => a - b)[xs.length >> 1];
const groups = new Map<string, Line[]>();
for (const line of all) {
  const key = `${line.crate}\u0000${line.case}\u0000${line.impl}`;
  groups.set(key, [...(groups.get(key) ?? []), line]);
}
const machine = `${cpus()[0]?.model ?? "unknown cpu"}, ${cpus().length} threads`;
const lines = [...groups.values()].map((g) => JSON.stringify({ ...g[0], ns: median(g.map((l) => l.ns)), rounds: g.length, machine, host: hostname() }));
const file = `${root}bench/results/${name}.jsonl`;
const previous = (await Bun.file(file).exists()) ? (await Bun.file(file).text()).split("\n").filter(Boolean) : [];
// a suite rerun on its own replaces its own lines and keeps the others.
const kept = previous.filter((l) => !lines.some((n) => { const a = JSON.parse(l), b = JSON.parse(n); return a.crate === b.crate && a.case === b.case && a.impl === b.impl; }));
await Bun.write(file, [...kept, ...lines].join("\n") + "\n");
console.error(`wrote ${lines.length} results to ${file}`);
