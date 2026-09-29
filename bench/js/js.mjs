// v8's own number printing, json and dates, what imora-js reproduces, see crates/imora-js/benches.
import { readFileSync } from 'node:fs';
import { bench } from './harness.mjs';

const fixture = (name) => JSON.parse(readFileSync(new URL(`../fixtures/${name}`, import.meta.url), 'utf8'));

// the same xorshift numbers as the rust side.
function numbers() {
  let state = 0x2545f4914f6cdd1dn;
  const mask = (1n << 64n) - 1n;
  const out = [];
  for (let i = 0; i < 10000; i++) {
    state ^= (state << 13n) & mask;
    state ^= state >> 7n;
    state ^= (state << 17n) & mask;
    const unit = Number(state >> 11n) / 2 ** 53;
    out.push([unit * 2 - 1, unit * 360 - 180, Math.floor(unit * 1e10), Math.floor(unit * 100)][i % 4]);
  }
  return out;
}

const search = fixture('search-metadata.json');
const bucket = fixture('timeline-bucket.json');
bench('imora-js', 'stringify search metadata (250 assets, 350 KB)', () => JSON.stringify(search));
bench('imora-js', 'stringify timeline bucket (227 assets, 52 KB)', () => JSON.stringify(bucket));

const nums = numbers();
bench('imora-js', 'number to string x10k', () => {
  let n = 0;
  for (const x of nums) n += String(x).length;
  return n;
});
const texts = nums.map(String);
bench('imora-js', 'Number() parse x10k', () => {
  let n = 0;
  for (const t of texts) n += Number(t);
  return n;
});
const stamps = nums.map((n) => new Date(Math.trunc(Math.abs(n) * 1e3) % 4_000_000_000_000));
bench('imora-js', 'Date toISOString x10k', () => {
  let n = 0;
  for (const d of stamps) n += d.toISOString().length;
  return n;
});
