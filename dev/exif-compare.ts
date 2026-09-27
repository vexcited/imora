// diffs two json lines outputs, gallery's from dev/gallery-exif.mjs and imora's from `imora exif`,
// tag by tag. errors, warnings and file access times are left out.
// usage: bun exif-compare.ts gallery.jsonl imora.jsonl

const [galleryFile, imoraFile] = process.argv.slice(2);
const read = async (file: string) =>
  new Map(
    (await Bun.file(file).text())
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line))
      .map((entry: { file: string; tags: Record<string, unknown> }) => [entry.file, entry.tags]),
  );
const [gallery, imora] = await Promise.all([read(galleryFile), read(imoraFile)]);
const ignored = new Set(["errors", "warnings", "FileAccessDate", "FileInodeChangeDate"]);

function diff(a: unknown, b: unknown, path: string, out: string[]) {
  if (a && b && typeof a === "object" && typeof b === "object") {
    for (const key of new Set([...Object.keys(a), ...Object.keys(b)])) {
      if (!path && ignored.has(key)) continue;
      diff((a as any)[key], (b as any)[key], path ? `${path}.${key}` : key, out);
    }
  } else if (JSON.stringify(a) !== JSON.stringify(b)) {
    out.push(`${path}: gallery ${JSON.stringify(a)?.slice(0, 200)} imora ${JSON.stringify(b)?.slice(0, 200)}`);
  }
}

let differing = 0;
for (const [file, tags] of gallery) {
  const problems: string[] = [];
  diff(tags, imora.get(file), "", problems);
  if (problems.length) {
    differing++;
    console.log(`${file}`);
    for (const problem of problems.slice(0, 15)) console.log(`    ${problem}`);
    if (problems.length > 15) console.log(`    ... ${problems.length - 15} more`);
  }
}
console.log(`${gallery.size - differing}/${gallery.size} files identical`);
