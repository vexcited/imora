// turns bench/results/<name>.jsonl (and bench/results/before.jsonl) into markdown tables, one per
// crate, and writes them into docs/benchmarks.md between `<!-- results:<name>:start -->` and
// `<!-- results:<name>:end -->`.
//
//   bun bench/report.ts [results name]

const name = process.argv[2] ?? "local";
const root = new URL("..", import.meta.url).pathname;
type Line = { crate: string; case: string; impl: string; ns: number; machine?: string; p99_ns?: number; per_second?: number; bytes?: number };
const read = async (file: string): Promise<Line[]> =>
  (await Bun.file(file).exists()) ? (await Bun.file(file).text()).split("\n").filter(Boolean).map((l) => JSON.parse(l)) : [];
const lines = await read(`${root}bench/results/${name}.jsonl`);
const before = await read(`${root}bench/results/before.jsonl`);

const time = (ns?: number) => {
  if (ns === undefined || !Number.isFinite(ns)) return "";
  if (ns >= 1e9) return `${(ns / 1e9).toFixed(2)} s`;
  if (ns >= 1e6) return `${(ns / 1e6).toFixed(ns >= 1e8 ? 0 : 1)} ms`;
  if (ns >= 1e3) return `${(ns / 1e3).toFixed(ns >= 1e5 ? 0 : 1)} µs`;
  return `${ns.toFixed(0)} ns`;
};
const ratio = (gallery?: number, imora?: number) => {
  if (!gallery || !imora) return "";
  const r = gallery / imora;
  if (r > 0.95 && r < 1.05) return "about the same";
  return r >= 1 ? `**${r.toFixed(r >= 10 ? 0 : 1)}× faster**` : `${(1 / r).toFixed(1)}× slower`;
};

const crates = [...new Set(lines.map((l) => l.crate))];
const out: string[] = [];
const machine = lines.find((l) => l.machine)?.machine;
if (machine) out.push(`Measured on ${machine}.`, "");
for (const krate of crates) {
  const rows = lines.filter((l) => l.crate === krate && l.case !== "resident memory after the runs");
  const cases = [...new Set(rows.map((l) => l.case))];
  const http = rows.some((l) => l.per_second !== undefined);
  // the side imora is measured against: gallery, or the build before a change.
  const base = rows.some((l) => l.impl === "imora-before") ? "imora-before" : "gallery";
  const baseName = base === "gallery" ? "Gallery" : "Before";
  const nowName = base === "gallery" ? "Imora" : "Now";
  out.push(`#### \`${krate}\``, "");
  if (http) {
    out.push(
      `| Request | ${baseName} p50 | ${nowName} p50 | ${baseName} p99 | ${nowName} p99 | ${baseName} req/s | ${nowName} req/s | Throughput |`,
      "| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |",
    );
  } else {
    out.push("| Case | Gallery | Imora before | Imora now | Imora vs Gallery |", "| --- | ---: | ---: | ---: | --- |");
  }
  for (const kase of cases) {
    const get = (impl: string) => rows.find((l) => l.case === kase && l.impl === impl);
    const g = get(http ? base : "gallery"), i = get("imora");
    if (http) {
      const throughput = g?.per_second && i?.per_second ? ratio(1 / g.per_second, 1 / i.per_second) : "";
      out.push(`| ${kase} | ${time(g?.ns)} | ${time(i?.ns)} | ${time(g?.p99_ns)} | ${time(i?.p99_ns)} | ${g?.per_second?.toFixed(0) ?? ""} | ${i?.per_second?.toFixed(0) ?? ""} | ${throughput} |`);
    } else {
      const b = before.find((l) => l.crate === krate && l.case === kase);
      out.push(`| ${kase} | ${time(g?.ns) || "n/a"} | ${time(b?.ns)} | ${time(i?.ns)} | ${g ? ratio(g.ns, i?.ns) : ""} |`);
    }
  }
  const memory = lines.filter((l) => l.crate === krate && l.bytes);
  if (memory.length) {
    out.push("", `Resident memory after the runs: ${memory.map((m) => `${base === "imora-before" ? (m.impl === "imora-before" ? "before" : "now") : m.impl} ${(m.bytes! / 2 ** 20).toFixed(0)} MiB`).join(", ")}.`);
  }
  out.push("");
}

const docPath = `${root}docs/benchmarks.md`;
const doc = await Bun.file(docPath).text();
const start = `<!-- results:${name}:start -->`, end = `<!-- results:${name}:end -->`;
const a = doc.indexOf(start), b = doc.indexOf(end);
if (a < 0 || b < 0) throw new Error(`docs/benchmarks.md has no ${start} section`);
await Bun.write(docPath, doc.slice(0, a + start.length) + "\n\n" + out.join("\n") + "\n" + doc.slice(b));
console.error(`updated the ${name} tables in docs/benchmarks.md`);
