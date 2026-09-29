// copies the gallery server modules a benchmark imports, and every `src/...` module they import,
// from github at the tag production ran, into bench/js/gallery/src.
//   bun gallery/fetch-src.ts src/emails/album-invite.email.tsx
const tag = "v5.7.0";
const seen = new Set<string>();
const queue = process.argv.slice(2);
// an import names `x.js`, the source is `x.ts` or `x.tsx`.
const candidates = (spec: string) => (spec.endsWith(".js") ? [spec.replace(/\.js$/, ".ts"), spec.replace(/\.js$/, ".tsx")] : [spec]);
while (queue.length) {
  const spec = queue.pop()!;
  if (seen.has(spec)) continue;
  seen.add(spec);
  let file: string | undefined;
  for (const candidate of candidates(spec)) {
    const out = `${import.meta.dir}/${candidate}`;
    if (await Bun.file(out).exists()) {
      file = out;
      break;
    }
    const response = await fetch(`https://raw.githubusercontent.com/open-noodle/gallery/${tag}/server/${candidate}`);
    if (response.ok) {
      await Bun.write(out, await response.text());
      file = out;
      break;
    }
  }
  if (!file) throw new Error(`${spec}: not found at ${tag}`);
  for (const [, dep] of (await Bun.file(file).text()).matchAll(/from '(src\/[^']+)'/g)) queue.push(dep);
}
console.log(`${seen.size} modules`);
