// busboy 1.6.0, the multipart parser gallery's multer feeds uploads through, on the same body as
// crates/imora-upload/benches: four form fields and the 20 mp photo in 64 KiB chunks.
import { readFileSync } from 'node:fs';
import busboy from 'busboy';
import { benchAsync } from './harness.mjs';

const BOUNDARY = '----ImoraBenchBoundary7MA4YWxkTrZu0gW';
const photo = readFileSync(new URL('../fixtures/cache/photo.jpg', import.meta.url));
const parts = [];
for (const [name, value] of [
  ['deviceAssetId', 'photo.jpg-8261312'],
  ['deviceId', 'WEB'],
  ['fileCreatedAt', '2024-06-01T12:00:00.000Z'],
  ['fileModifiedAt', '2024-06-01T12:00:00.000Z'],
]) {
  parts.push(Buffer.from(`--${BOUNDARY}\r\nContent-Disposition: form-data; name="${name}"\r\n\r\n${value}\r\n`));
}
parts.push(Buffer.from(`--${BOUNDARY}\r\nContent-Disposition: form-data; name="assetData"; filename="photo.jpg"\r\nContent-Type: image/jpeg\r\n\r\n`));
parts.push(photo, Buffer.from(`\r\n--${BOUNDARY}--\r\n`));
const body = Buffer.concat(parts);
const chunks = [];
for (let i = 0; i < body.length; i += 64 * 1024) chunks.push(body.subarray(i, i + 64 * 1024));

// busboy emits the file's data on the stream's own schedule, so each sample waits for busboy's
// `close`, which follows the last byte, and checks the counts like the rust side.
await benchAsync('imora-upload', 'parse an 8 MB photo upload in 64 KiB chunks', () =>
  new Promise((resolve, reject) => {
    let bytes = 0;
    let fields = 0;
    const bb = busboy({ headers: { 'content-type': `multipart/form-data; boundary=${BOUNDARY}` } });
    bb.on('field', () => fields++);
    bb.on('file', (_name, stream) => stream.on('data', (d) => (bytes += d.length)));
    bb.on('error', reject);
    bb.on('close', () =>
      bytes === photo.length && fields === 4 ? resolve(bytes) : reject(new Error(`parsed ${bytes} bytes and ${fields} fields`)),
    );
    for (const chunk of chunks) bb.write(chunk);
    bb.end();
  }),
);
