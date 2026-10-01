// gallery's python machine learning service against imora-ml, the same `/predict` requests from
// the same client, see docs/benchmarks.md for how both are started. `ML_GALLERY` and `ML_IMORA`
// are their urls. each task is warmed up first, so model loading is not measured.
import { readFileSync } from 'node:fs';
import { benchAsync } from './harness.mjs';

// `ML_SERVICES`, `label=url` pairs separated by commas, times more than two services, e.g. gallery, immich
// 3.3 and two imora builds.
const services = process.env.ML_SERVICES
  ? Object.fromEntries(process.env.ML_SERVICES.split(',').map((pair) => pair.split('=')))
  : {
      gallery: process.env.ML_GALLERY ?? 'http://127.0.0.1:3003',
      imora: process.env.ML_IMORA ?? 'http://127.0.0.1:3013',
    };
// immich's own service has no pet models, `ML_SKIP` leaves cases out by name.
const skip = (process.env.ML_SKIP ?? '').split(',').filter(Boolean);
const preview = (name) => new Blob([readFileSync(new URL(`../fixtures/cache/previews/${name}.jpeg`, import.meta.url))]);
const photo = preview('photo');
const group = preview('group');

const faces = { 'facial-recognition': { detection: { modelName: 'buffalo_l', options: { minScore: 0.7 } }, recognition: { modelName: 'buffalo_l' } } };
const cases = [
  ['clip text search', { clip: { textual: { modelName: 'ViT-B-32__openai' } } }, { text: '{"text":"a red car parked outside"}' }],
  ['clip image embedding', { clip: { visual: { modelName: 'ViT-B-32__openai' } } }, { image: photo }],
  ['faces in a group photo (25 faces)', faces, { image: group }],
  ['faces in a photo without people', faces, { image: photo }],
  ['pets in a photo', { 'pet-detection': { detection: { modelName: 'rfdetr-nano', options: { minScore: 0.6 } }, recognition: { modelName: 'pet-recognition-base' } } }, { image: photo }],
  ['ocr of a photo', { ocr: { detection: { modelName: 'PP-OCRv5_mobile', options: { minScore: 0.5, maxResolution: 736 } }, recognition: { modelName: 'PP-OCRv5_mobile', options: { minScore: 0.8 } } } }, { image: group }],
];

const predict = async (base, entries, body) => {
  const form = new FormData();
  form.set('entries', JSON.stringify(entries));
  if (body.image) form.set('image', body.image);
  if (body.text) form.set('text', body.text);
  const response = await fetch(`${base}/predict`, { method: 'POST', body: form });
  if (!response.ok) throw new Error(`${base}: ${response.status} ${await response.text()}`);
  return response.text();
};

// the two services take turns, `ROUNDS` times, so background load falls on both alike; the
// driver keeps the median of the rounds.
const rounds = Number(process.env.ROUNDS ?? 3);
for (let round = 0; round < rounds; round++) {
  for (const [name, entries, body] of cases.filter(([name]) => !skip.some((word) => name.includes(word)))) {
    for (const [impl, base] of Object.entries(services)) {
      await benchAsync('imora-ml', name, () => predict(base, entries, body), impl);
    }
  }
}
