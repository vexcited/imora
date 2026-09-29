// gallery's image pipeline (media.repository.ts, media.service.ts) with sharp 0.35.3 and
// thumbhash 0.1.1, and its exiftool-vendored 35.21.0 reader, see crates/imora-media/benches.
import { mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { ExifTool, DefaultReadTaskOptions } from 'exiftool-vendored';
import sharp from 'sharp';
import { rgbaToThumbHash } from 'thumbhash';
import { bench, benchAsync } from './harness.mjs';

sharp.concurrency(0);
// gallery keeps `cache({ files: 0 })`, the operation cache is off here as on the rust side: every
// sample repeats one photo, which a job never does.
sharp.cache(false);

const photo = new URL('../fixtures/cache/photo.jpg', import.meta.url).pathname;
const out = join(tmpdir(), 'gallery-bench-media');
mkdirSync(out, { recursive: true });

// `getImageDecodingPipeline`.
const pipeline = (input, { raw, size } = {}) => {
  let image = sharp(input, { failOn: 'error', limitInputChannels: false, limitInputPixels: false, raw, unlimited: true })
    .pipelineColorspace('rgb16')
    .withIccProfile('p3');
  if (!raw) image = image.rotate();
  if (size !== undefined) image = image.resize(size, size, { fit: 'outside', withoutEnlargement: true });
  return image;
};

// `generateImageThumbnails`: decode once, then the thumbhash, thumbnail and preview together.
async function thumbnails() {
  const { data, info } = await pipeline(photo, { size: 1440 }).raw().toBuffer({ resolveWithObject: true });
  const raw = { width: info.width, height: info.height, channels: info.channels };
  const encode = (size, format) =>
    pipeline(data, { raw, size })
      .toFormat(format, { quality: 80, chromaSubsampling: '4:4:4', progressive: false })
      .toFile(join(out, `${size}.${format}`));
  const hash = async () => {
    const r = await pipeline(data, { raw })
      .resize(100, 100, { fit: 'inside', withoutEnlargement: true })
      .raw()
      .ensureAlpha()
      .toBuffer({ resolveWithObject: true });
    return Buffer.from(rgbaToThumbHash(r.info.width, r.info.height, r.data));
  };
  const [thumbhash] = await Promise.all([hash(), encode(250, 'webp'), encode(1440, 'jpeg')]);
  return thumbhash;
}

await benchAsync('imora-media', 'thumbnails of a 20 MP jpeg', thumbnails);
await benchAsync('imora-media', 'decode a 20 MP jpeg to 1440 px', () =>
  pipeline(photo, { size: 1440 }).raw().toBuffer({ resolveWithObject: true }),
);

const small = await sharp(photo).resize(100, 100, { fit: 'inside' }).removeAlpha().raw().toBuffer({ resolveWithObject: true });
const rgba = Buffer.alloc(small.info.width * small.info.height * 4);
for (let i = 0, j = 0; i < small.data.length; i += 3, j += 4) {
  rgba[j] = small.data[i];
  rgba[j + 1] = small.data[i + 1];
  rgba[j + 2] = small.data[i + 2];
  rgba[j + 3] = 255;
}
// the rust side hashes these very pixels.
const stem = `../fixtures/cache/thumbhash-${small.info.width}x${small.info.height}`;
writeFileSync(new URL(`${stem}.rgba`, import.meta.url), rgba);
writeFileSync(new URL(`${stem}.hex`, import.meta.url), Buffer.from(rgbaToThumbHash(small.info.width, small.info.height, rgba)).toString('hex'));
bench('imora-media', `thumbhash of ${small.info.width}x${small.info.height} rgba`, () =>
  rgbaToThumbHash(small.info.width, small.info.height, rgba),
);

// `MetadataRepository`'s reader, its options as in gallery.
const exiftool = new ExifTool({
  defaultVideosToUTC: true,
  backfillTimezones: true,
  inferTimezoneFromDatestamps: true,
  inferTimezoneFromTimeStamp: true,
  useMWG: true,
  numericTags: [...DefaultReadTaskOptions.numericTags, 'FocalLength', 'FileSize', 'Rotation'],
  geolocation: true,
  readArgs: ['-api', 'largefilesupport=1', '--ICC_Profile:DeviceManufacturer', '--ICC_Profile:DeviceModelName', '--IFD1:Orientation', '--MWG:Orientation', '--IFD1:ImageWidth', '--IFD1:ImageHeight'],
  writeArgs: ['-api', 'largefilesupport=1', '-overwrite_original'],
  taskTimeoutMillis: 2 * 60 * 1000,
});
await benchAsync('imora-media', 'read the exif of a photo', () => exiftool.read(photo));
await exiftool.end();
