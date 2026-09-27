// gallery's image thumbnail pipeline (media.repository.ts and media.service.ts) run with sharp
// 0.35.3, to compare imora's thumbnails against: same decode, resize, profile and encode calls.
//
//   bun dev/thumbnail-reference.ts <original> <out dir> [srgb|p3] [orientation]
//   bun dev/thumbnail-reference.ts --compare <a> <b>   prints size, mean absolute pixel difference

import sharp from "sharp";
import { rgbaToThumbHash } from "thumbhash";

sharp.concurrency(0);
sharp.cache({ files: 0 });

const pipeline = (input: string | Buffer, options: { colorspace: string; raw?: sharp.RawOptions; size?: number; orientation?: number }) => {
  let image = sharp(input, { failOn: "error", limitInputChannels: false, limitInputPixels: false, raw: options.raw, unlimited: true })
    .pipelineColorspace(options.colorspace === "srgb" ? "srgb" : "rgb16")
    .withIccProfile(options.colorspace);
  if (!options.raw) image = image.rotate();
  if (options.size !== undefined) image = image.resize(options.size, options.size, { fit: "outside", withoutEnlargement: true });
  return image;
};

if (process.argv[2] === "--compare") {
  const [a, b] = [process.argv[3], process.argv[4]];
  const [ma, mb] = await Promise.all([sharp(a).metadata(), sharp(b).metadata()]);
  if (ma.width !== mb.width || ma.height !== mb.height) {
    console.log(JSON.stringify({ same: false, a: [ma.width, ma.height, ma.format], b: [mb.width, mb.height, mb.format] }));
    process.exit(0);
  }
  const [ra, rb] = await Promise.all([a, b].map((f) => sharp(f).removeAlpha().raw().toBuffer()));
  let total = 0;
  for (let i = 0; i < ra.length; i++) total += Math.abs(ra[i] - rb[i]);
  console.log(JSON.stringify({ same: true, size: [ma.width, ma.height], format: [ma.format, mb.format], icc: [!!ma.icc, !!mb.icc], meanDiff: +(total / ra.length).toFixed(3) }));
  process.exit(0);
}

const [original, out, colorspace = "p3"] = process.argv.slice(2);
const { data, info } = await pipeline(original, { colorspace, size: 1440 }).raw().toBuffer({ resolveWithObject: true });
const raw = { width: info.width, height: info.height, channels: info.channels };
await pipeline(data, { colorspace, raw, size: 250 })
  .toFormat("webp", { quality: 80, chromaSubsampling: "4:4:4", progressive: false })
  .toFile(`${out}/thumbnail.webp`);
await pipeline(data, { colorspace, raw, size: 1440 })
  .toFormat("jpeg", { quality: 80, chromaSubsampling: "4:4:4", progressive: false })
  .toFile(`${out}/preview.jpeg`);
const hash = await pipeline(data, { colorspace, raw })
  .resize(100, 100, { fit: "inside", withoutEnlargement: true })
  .raw()
  .ensureAlpha()
  .toBuffer({ resolveWithObject: true });
console.log(Buffer.from(rgbaToThumbHash(hash.info.width, hash.info.height, hash.data)).toString("hex"));
