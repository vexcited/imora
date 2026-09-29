// the same timing as crates/imora-bench: a warmup, batches of at least 10 ms, samples for
// BENCH_TIME_MS (2 s by default), the median time per operation, one json line per case.

const budget = Number(process.env.BENCH_TIME_MS ?? 2000);
const filter = process.argv.slice(2).find((a) => !a.startsWith('-'));
const now = () => Number(process.hrtime.bigint());

let sink;

export function bench(krate, kase, fn, impl = 'gallery') {
  if (filter && !kase.includes(filter)) return;
  let batch = 1;
  for (;;) {
    const start = now();
    for (let i = 0; i < batch; i++) sink = fn();
    if (now() - start >= 10e6) break;
    batch *= 2;
  }
  const samples = [];
  const started = now();
  while (now() - started < budget * 1e6 || samples.length < 5) {
    const start = now();
    for (let i = 0; i < batch; i++) sink = fn();
    samples.push((now() - start) / batch);
  }
  samples.sort((a, b) => a - b);
  console.log(JSON.stringify({ crate: krate, case: kase, impl, ns: samples[samples.length >> 1], samples: samples.length }));
}

// for work that is asynchronous, each sample is one awaited call.
export async function benchAsync(krate, kase, fn, impl = 'gallery') {
  if (filter && !kase.includes(filter)) return;
  for (let i = 0; i < 3; i++) sink = await fn();
  const samples = [];
  const started = now();
  while (now() - started < budget * 1e6 || samples.length < 5) {
    const start = now();
    sink = await fn();
    samples.push(now() - start);
  }
  samples.sort((a, b) => a - b);
  console.log(JSON.stringify({ crate: krate, case: kase, impl, ns: samples[samples.length >> 1], samples: samples.length }));
}

export const keep = () => sink;
