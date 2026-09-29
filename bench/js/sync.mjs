// what gallery does to every mobile sync row: the pg driver's `JSON.parse` of postgres's
// `json_build_object` text, then `JSON.stringify` for the stream, see crates/imora-sync/benches.
import { readFileSync } from 'node:fs';
import { gunzipSync } from 'node:zlib';
import { bench } from './harness.mjs';

const rows = gunzipSync(readFileSync(new URL('../fixtures/sync-rows.txt.gz', import.meta.url))).toString('utf8').split('\n').filter(Boolean);
bench('imora-sync', 'rewrite 3000 asset and exif rows (1.8 MB)', () => {
  let n = 0;
  for (const row of rows) n += JSON.stringify(JSON.parse(row)).length;
  return n;
});
