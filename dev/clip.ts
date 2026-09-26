// deterministic stand ins for clip embeddings: photos cluster around a few concepts and a text
// query naming one lands next to them, so smart search ranks something meaningful in tests.

export const CONCEPTS = ["beach", "mountain", "cat", "city"] as const;

// mulberry32 again, seeded per concept or per text.
function random(seed: number) {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function hash(text: string) {
  let h = 2166136261;
  for (const char of text) h = Math.imul(h ^ char.codePointAt(0)!, 16777619);
  return h >>> 0;
}

function vector(next: () => number, around?: number[], spread = 2) {
  return Array.from({ length: 512 }, (_, i) => (around?.[i] ?? 0) + (next() - 0.5) * spread);
}

const centres = CONCEPTS.map((_, i) => vector(random(1000 + i)));

export function format(values: number[]) {
  return `[${values.map((v) => v.toFixed(5)).join(",")}]`;
}

/** a photo's embedding, near the centre of its concept. */
export function photoEmbedding(concept: number, next: () => number) {
  return format(vector(next, centres[concept % centres.length], 0.9));
}

/** what the mock machine learning server answers for a text query. */
export function textEmbedding(text: string) {
  const lower = text.toLowerCase();
  const concept = CONCEPTS.findIndex((name) => lower.includes(name));
  const next = random(hash(text));
  return format(concept === -1 ? vector(next) : vector(next, centres[concept], 0.2));
}
