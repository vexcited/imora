// immich v3.3.0-rc.1's image pipeline after linear light resampling (immich-app/immich#31236), run
// with sharp 0.35.3 and thumbhash 0.1.1: `decodeImage`, `generateThumbnail` and `generateThumbhash`
// of media.repository.ts over a spread of inputs and options, the expected output of the
// `matches_immich_linear_light` test in crates/imora-jobs/src/thumbnails.rs.
//
//   (cd dev && bun install --frozen-lockfile)
//   node dev/immich-thumbnails.mjs <out dir>    inputs, outputs and manifest.json for the rust test
//   node dev/immich-thumbnails.mjs --bench      times the thumbnails of bench/fixtures/cache/photo.jpg
//
// the rust test then loads sharp's own libvips, the path is in the manifest:
//   IMORA_LIBVIPS=<manifest libvips> IMORA_THUMBNAIL_REFERENCE=<out dir> \
//     cargo test -p imora-jobs matches_immich_linear_light -- --nocapture
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join, resolve } from 'node:path';
import sharp from 'sharp';
import { rgbaToThumbHash } from 'thumbhash';

sharp.concurrency(0);
sharp.cache({ files: 0 });

const root = new URL('..', import.meta.url).pathname;
const immich = process.env.IMMICH_E2E_ASSETS ?? join(process.env.HOME, 'Downloads/immich/e2e/test-assets');

// constants.ts.
const FACE_THUMBNAIL_SIZE = 250;
const ORIENTATION_TO_SHARP_ROTATION = {
  1: { angle: 0 },
  2: { angle: 0, flop: true },
  3: { angle: 180 },
  4: { angle: 180, flop: true },
  5: { angle: 270, flip: true },
  6: { angle: 90 },
  7: { angle: 90, flip: true },
  8: { angle: 270 },
};

// transformation-matrix's `compose`, `rotate`, `flipX` and `flipY`, then utils/transform.ts.
const identity = () => ({ a: 1, c: 0, e: 0, b: 0, d: 1, f: 0 });
const multiply = (m1, m2) => ({
  a: m1.a * m2.a + m1.c * m2.b,
  c: m1.a * m2.c + m1.c * m2.d,
  e: m1.a * m2.e + m1.c * m2.f + m1.e,
  b: m1.b * m2.a + m1.d * m2.b,
  d: m1.b * m2.c + m1.d * m2.d,
  f: m1.b * m2.e + m1.d * m2.f + m1.f,
});
const compose = (...matrices) => matrices.reduce((m1, m2) => multiply(m1, m2));
const rotate = (angle) => ({ a: Math.cos(angle), c: -Math.sin(angle), e: 0, b: Math.sin(angle), d: Math.cos(angle), f: 0 });
const flipX = () => ({ a: 1, c: 0, e: 0, b: 0, d: -1, f: 0 });
const flipY = () => ({ a: -1, c: 0, e: 0, b: 0, d: 1, f: 0 });
const createAffineMatrix = (edits) =>
  compose(
    identity(),
    ...edits.map((edit) => {
      switch (edit.action) {
        case 'rotate':
          return rotate((-edit.parameters.angle * Math.PI) / 180);
        case 'mirror':
          return edit.parameters.axis === 'horizontal' ? flipY() : flipX();
        default:
          return identity();
      }
    }),
  );

// media.repository.ts.
const getPipelineColorspace = (colorspace) => (colorspace === 'srgb' ? 'srgb' : 'rgb16');
const encoded = (image, failOn) => sharp(image, { failOn, limitInputChannels: false, limitInputPixels: false, unlimited: true });
const raw = ({ data, info }) => sharp(data, { raw: info, limitInputChannels: false, limitInputPixels: false, unlimited: true });

const getImageDecodingPipeline = (input, options) => {
  let pipeline = encoded(input, options.processInvalidImages ? 'none' : 'error')
    .pipelineColorspace(getPipelineColorspace(options.colorspace))
    .withIccProfile(options.colorspace);
  const { angle, flip, flop } = options.orientation ? ORIENTATION_TO_SHARP_ROTATION[options.orientation] : {};
  pipeline = pipeline.rotate(angle);
  if (flip) pipeline = pipeline.flip();
  if (flop) pipeline = pipeline.flop();
  return pipeline;
};

const edit = (pipeline, edits) => {
  const crop = edits.find((edit) => edit.action === 'crop');
  if (crop) {
    pipeline = pipeline.extract({
      left: Math.round(crop.parameters.x),
      top: Math.round(crop.parameters.y),
      width: Math.round(crop.parameters.width),
      height: Math.round(crop.parameters.height),
    });
  }
  const affineEditOperations = edits.filter((edit) => edit.action !== 'crop');
  if (affineEditOperations.length > 0) {
    const { a, b, c, d } = createAffineMatrix(affineEditOperations);
    pipeline = pipeline.affine([
      [a, b],
      [c, d],
    ]);
  }
  return pipeline;
};

const transform = (image, { size, fit = 'outside', edits = [] }) => {
  if (!size && edits.length === 0) return Promise.resolve(image);
  return edit(raw(image).pipelineColorspace('scrgb'), edits)
    .resize(size, size, { fit, withoutEnlargement: true })
    .raw()
    .toBuffer({ resolveWithObject: true });
};

const tag = (image, colorspace) => raw(image).pipelineColorspace(getPipelineColorspace(colorspace)).withIccProfile(colorspace);

const decodeImage = async (input, options) => {
  const decoded = await getImageDecodingPipeline(input, options).raw().toBuffer({ resolveWithObject: true });
  return await transform(decoded, options);
};

const generateThumbnail = async (image, options, output) => {
  const transformed = await transform(image, options);
  await tag(transformed, options.colorspace)
    .toFormat(options.format, {
      quality: options.quality,
      chromaSubsampling: options.quality >= 80 ? '4:4:4' : '4:2:0',
      progressive: options.progressive,
    })
    .toFile(output);
};

const generateThumbhash = async (image, options) => {
  const transformed = await transform(image, { edits: options.edits, fit: 'inside', size: 100 });
  const { data, info } = await sharp(transformed.data, { raw: transformed.info })
    .ensureAlpha()
    .raw()
    .toBuffer({ resolveWithObject: true });
  return Buffer.from(rgbaToThumbHash(info.width, info.height, data));
};

// media.service.ts `getCrop`.
const clamp = (value, min, max) => Math.max(min, Math.min(max, value));
const getCrop = (dims, { x1, y1, x2, y2 }) => {
  const clampedX1 = clamp(x1, 0, dims.old.width);
  const clampedY1 = clamp(y1, 0, dims.old.height);
  const clampedX2 = clamp(x2, 0, dims.old.width);
  const clampedY2 = clamp(y2, 0, dims.old.height);
  const widthScale = dims.new.width / dims.old.width;
  const heightScale = dims.new.height / dims.old.height;
  const halfWidth = (widthScale * (clampedX2 - clampedX1)) / 2;
  const halfHeight = (heightScale * (clampedY2 - clampedY1)) / 2;
  const middleX = Math.round(widthScale * clampedX1 + halfWidth);
  const middleY = Math.round(heightScale * clampedY1 + halfHeight);
  const targetHalfSize = Math.floor(Math.max(halfWidth, halfHeight) * 1.1);
  const newHalfSize = Math.min(
    middleX - Math.max(0, middleX - targetHalfSize),
    middleY - Math.max(0, middleY - targetHalfSize),
    Math.min(dims.new.width - 1, middleX + targetHalfSize) - middleX,
    Math.min(dims.new.height - 1, middleY + targetHalfSize) - middleY,
  );
  return { x: middleX - newHalfSize, y: middleY - newHalfSize, width: newHalfSize * 2, height: newHalfSize * 2 };
};

const photo = join(root, 'bench/fixtures/cache/photo.jpg');
const preview = join(root, 'bench/fixtures/cache/previews/photo.jpeg');

if (process.argv[2] === '--bench') {
  const { benchAsync } = await import('../bench/js/harness.mjs');
  sharp.cache(false);
  const out = join(process.env.TMPDIR ?? '/tmp', 'immich-bench-media');
  mkdirSync(out, { recursive: true });
  const options = { colorspace: 'p3', processInvalidImages: false, edits: [] };
  // `generateImageThumbnails` with the default image settings.
  const thumbnails = async () => {
    const decoded = await decodeImage(photo, { ...options, size: 1440 });
    const [thumbhash] = await Promise.all([
      generateThumbhash(decoded, options),
      generateThumbnail(decoded, { ...options, size: 250, format: 'webp', quality: 80, progressive: false }, join(out, '250.webp')),
      generateThumbnail(decoded, { ...options, size: 1440, format: 'jpeg', quality: 80, progressive: false }, join(out, '1440.jpeg')),
    ]);
    return thumbhash;
  };
  await benchAsync('imora-media', 'thumbnails of a 20 MP jpeg', thumbnails, 'immich');
  await benchAsync('imora-media', 'decode a 20 MP jpeg to 1440 px', () => decodeImage(photo, { ...options, size: 1440 }), 'immich');
  process.exit(0);
}

const out = resolve(process.argv[2] ?? '');
if (!process.argv[2]) {
  console.error('usage: node dev/immich-thumbnails.mjs <out dir> | --bench');
  process.exit(1);
}
if (!existsSync(photo)) {
  console.error('run bench/fixtures/fetch.sh first');
  process.exit(1);
}
mkdirSync(join(out, 'inputs'), { recursive: true });

// inputs the samples lack, made from a public photo: profiles, 16 bits, alpha and every orientation.
const input = (name) => join(out, 'inputs', name);
const base = sharp(photo).resize(1200);
await base.clone().withIccProfile('p3').jpeg({ quality: 90 }).toFile(input('p3.jpg'));
const a98 = '/usr/share/ghostscript/iccprofiles/a98.icc';
if (existsSync(a98)) await base.clone().withIccProfile(a98).jpeg({ quality: 90 }).toFile(input('adobe-rgb.jpg'));
await base.clone().toColourspace('rgb16').png().toFile(input('rgb16.png'));
// larger than the preview size, so the alpha is premultiplied for the resize.
const { data: pixels, info } = await sharp(photo).resize(2400).raw().toBuffer({ resolveWithObject: true });
const rgba = Buffer.alloc(info.width * info.height * 4);
for (let y = 0; y < info.height; y++) {
  for (let x = 0; x < info.width; x++) {
    const i = y * info.width + x;
    pixels.copy(rgba, i * 4, i * 3, i * 3 + 3);
    // transparent at the left, opaque at the right, a fully clear band at the top.
    rgba[i * 4 + 3] = y < 40 ? 0 : Math.round((255 * x) / (info.width - 1));
  }
}
await sharp(rgba, { raw: { width: info.width, height: info.height, channels: 4 } }).png().toFile(input('alpha.png'));
await sharp(rgba, { raw: { width: info.width, height: info.height, channels: 4 } }).toColourspace('rgb16').png().toFile(input('rgba16.png'));
const small = sharp(photo).resize(640, 427);
for (let orientation = 2; orientation <= 8; orientation++) {
  await small.clone().withMetadata({ orientation }).jpeg({ quality: 90 }).toFile(input(`orientation-${orientation}.jpg`));
}

const sample = (path) => join(immich, path);
const files = [
  ['photo', photo],
  ['p3', input('p3.jpg')],
  ['adobe-rgb', input('adobe-rgb.jpg')],
  ['rgb16', input('rgb16.png')],
  ['alpha', input('alpha.png')],
  ['rgba16', input('rgba16.png')],
  ['hdr-avif', sample('formats/avif/10bit-HDR-P3-nclx.avif')],
  ['webp-icc', sample('formats/webp/denali.webp')],
  ['png', sample('formats/png/density_plot.png')],
  ['jpeg-icc', sample('albums/nature/orychophragmus_violaceus.jpg')],
  ['jpeg', sample('albums/nature/el_torcal_rocks.jpg')],
  ['grey-orientation-6', sample('metadata/faces/portrait-orientation-6.jpg')],
  ['tiny', sample('metadata/tags/picasa.jpg')],
  ...[2, 3, 4, 5, 6, 7, 8].map((o) => [`orientation-${o}`, input(`orientation-${o}.jpg`)]),
].filter(([, path]) => existsSync(path));

const thumbnail = (size, format, quality = 80, progressive = false) => ({ kind: 'thumbnail', size, format, quality, progressive });
const assetOutputs = (edits = []) => [
  { kind: 'thumbhash', edits },
  { ...thumbnail(250, 'webp'), edits },
  { ...thumbnail(1440, 'jpeg'), edits },
];
const editSets = {
  crop: [{ action: 'crop', parameters: { x: 101.4, y: 50.5, width: 280.2, height: 250 } }],
  'rotate 90': [{ action: 'rotate', parameters: { angle: 90 } }],
  'crop rotate 270': [
    { action: 'crop', parameters: { x: 0, y: 20, width: 400, height: 300 } },
    { action: 'rotate', parameters: { angle: 270 } },
  ],
  'mirror horizontal': [{ action: 'mirror', parameters: { axis: 'horizontal' } }],
  'rotate 180 mirror vertical': [
    { action: 'rotate', parameters: { angle: 180 } },
    { action: 'mirror', parameters: { axis: 'vertical' } },
  ],
  'crop rotate 90 mirror horizontal': [
    { action: 'crop', parameters: { x: 200, y: 100, width: 200, height: 200 } },
    { action: 'rotate', parameters: { angle: 90 } },
    { action: 'mirror', parameters: { axis: 'horizontal' } },
  ],
};

const cases = [];
for (const [name, path] of files) {
  for (const colorspace of ['srgb', 'p3']) {
    // `generateImageThumbnails`: decoded to cover the preview size, then the three outputs.
    cases.push({ name: `${name} ${colorspace} thumbnails`, input: path, decode: { colorspace, size: 1440 }, outputs: assetOutputs() });
  }
}
for (const [name, path] of files.filter(([n]) => ['photo', 'alpha', 'rgb16', 'jpeg-icc', 'orientation-6', 'tiny'].includes(n))) {
  for (const colorspace of ['srgb', 'p3']) {
    // a converted fullsize: decoded whole, the fullsize tagged as is, other formats and qualities.
    cases.push({
      name: `${name} ${colorspace} fullsize`,
      input: path,
      decode: { colorspace },
      outputs: [
        { kind: 'thumbhash', edits: [] },
        { ...thumbnail(undefined, 'jpeg', 90, true), edits: [] },
        { ...thumbnail(250, 'jpeg', 70, true), edits: [] },
        { ...thumbnail(1440, 'webp', 90), edits: [] },
      ],
    });
  }
}
for (const [name, path] of files.filter(([n]) => ['p3', 'alpha', 'jpeg', 'orientation-5'].includes(n))) {
  for (const [label, edits] of Object.entries(editSets)) {
    for (const colorspace of ['srgb', 'p3']) {
      // `generateEditedThumbnails`: decoded whole, every output edited.
      cases.push({
        name: `${name} ${colorspace} ${label}`,
        input: path,
        decode: { colorspace },
        outputs: [...assetOutputs(edits), { ...thumbnail(undefined, 'jpeg'), edits }],
      });
    }
  }
}
// `handleGeneratePersonThumbnail`: decoded whole, then a face crop at 250.
const faces = [
  ['face', sample('metadata/faces/portrait.jpg'), { old: [840, 700], box: [310, 140, 520, 400] }],
  ['face rotated', sample('metadata/faces/portrait-orientation-6.jpg'), { old: [840, 700], box: [300, 150, 560, 420] }],
  ['face spilling', photo, { old: [1440, 960], box: [-20, 700, 300, 1000] }],
  ['face alpha', input('alpha.png'), { old: [2400, 1600], box: [1600, 600, 2000, 1000] }],
];
for (const [name, path, face] of faces.filter(([, path]) => existsSync(path))) {
  for (const colorspace of ['srgb', 'p3']) {
    cases.push({ name: `${name} ${colorspace}`, input: path, decode: { colorspace }, face, outputs: [{ ...thumbnail(FACE_THUMBNAIL_SIZE, 'jpeg'), face: true }] });
  }
}
// an extracted preview: a buffer without its exif, the orientation given.
for (const colorspace of ['srgb', 'p3']) {
  cases.push({ name: `extracted ${colorspace}`, input: input('orientation-6.jpg'), buffer: true, decode: { colorspace, size: 1440, orientation: 6 }, outputs: assetOutputs() });
  cases.push({ name: `extracted mirrored ${colorspace}`, input: input('orientation-7.jpg'), buffer: true, decode: { colorspace, orientation: 7 }, outputs: assetOutputs() });
}
// `generateVideoThumbnails`: the thumbhash of the written preview, decoded first.
for (const colorspace of ['srgb', 'p3']) {
  cases.push({ name: `video preview ${colorspace}`, input: preview, decode: { colorspace }, outputs: [{ kind: 'thumbhash', edits: [] }] });
}
// `generateProfileImage`: decoded whole, then the thumbnail settings.
cases.push({ name: 'profile', input: input('p3.jpg'), decode: { colorspace: 'p3' }, outputs: [{ ...thumbnail(250, 'webp'), edits: [] }] });

for (const [index, entry] of cases.entries()) {
  const dir = join(out, String(index));
  mkdirSync(dir, { recursive: true });
  const source = entry.buffer ? readFileSync(entry.input) : entry.input;
  const decoded = await decodeImage(source, { ...entry.decode, processInvalidImages: false });
  writeFileSync(join(dir, 'decoded.raw'), decoded.data);
  entry.decoded = { width: decoded.info.width, height: decoded.info.height, channels: decoded.info.channels, premultiplied: decoded.info.premultiplied };
  for (const [i, output] of entry.outputs.entries()) {
    const options = { colorspace: entry.decode.colorspace, processInvalidImages: false, edits: output.edits };
    if (output.face) {
      const { old, box } = entry.face;
      const crop = getCrop({ old: { width: old[0], height: old[1] }, new: decoded.info }, { x1: box[0], y1: box[1], x2: box[2], y2: box[3] });
      output.edits = options.edits = [{ action: 'crop', parameters: crop }];
    }
    if (output.edits.some((edit) => edit.action !== 'crop')) {
      const { a, b, c, d } = createAffineMatrix(output.edits.filter((edit) => edit.action !== 'crop'));
      output.affine = [a, b, c, d];
    }
    if (output.kind === 'thumbhash') {
      output.hex = (await generateThumbhash(decoded, options)).toString('hex');
    } else {
      output.file = `${index}/${i}.${output.format}`;
      await generateThumbnail(decoded, { ...options, size: output.size, format: output.format, quality: output.quality, progressive: output.progressive }, join(out, output.file));
    }
  }
}

const libvips = createRequire(import.meta.url).resolve(`@img/sharp-libvips-${process.platform}-${process.arch}/binary`);
writeFileSync(join(out, 'manifest.json'), JSON.stringify({ sharp: sharp.versions.sharp, vips: sharp.versions.vips, libvips, cases }, null, 1));
console.log(`${cases.length} cases in ${out}, libvips ${libvips}`);
