# Benchmarks

Imora reimplements Gallery (Noodle Gallery, the Immich fork) byte for byte, so every crate can be timed
against the code it replaces, on the same input, with the same answer. This page compares them per crate,
says what was optimized along the way, and how to run everything again.

## How it is measured

- **Same timing on every side.** `crates/imora-bench` (Rust), `bench/js/harness.mjs` (Node) and
  `bench/py/harness.py` (Python) all warm up, size batches to at least 10 ms, sample for a fixed time
  (`BENCH_TIME_MS`, 2 s by default) and report the median time per operation, one JSON line per case.
- **Gallery's own code at Gallery's versions.** The reference side runs the libraries Gallery pins in its
  lockfile at v5.7.0 (`bench/js/package.json`): sharp 0.35.3, html-to-text 9.0.5 through
  `@react-email/render` 2.1.0, ua-parser-js 2.0.10, thumbhash 0.1.1, bullmq 5.81.3, exiftool-vendored
  35.21.0, zod 4.4.3, and Gallery's own React email templates (`bench/js/gallery`). The machine learning
  comparison runs Gallery's Python service itself.
- **The same native libraries.** Where both sides call into C, they load the same build: Imora loads the
  libvips sharp bundles, and the ONNX Runtime of the Python wheel. Otherwise a comparison measures two
  builds of libvips, not two programs.
- **Identical output first.** Every benchmark checks that both sides produce the same bytes (thumbnails,
  thumbhashes, email HTML and text, device names, JSON) before timing them.
- **Interleaved rounds.** `bench/run.ts` runs Imora's and Gallery's side of each suite in turns, three
  rounds by default, and keeps the median of the rounds, so background load falls on both alike.
- **Public inputs.** Photos come from Wikimedia Commons (`bench/fixtures/fetch.sh` downloads and checks
  them): a CC0 20 MP camera JPEG with full EXIF, and a public domain group photo with 25 faces. JSON
  payloads are real responses of the local server over the seeded library.

## Results

<!-- results:local:start -->

Measured on Apple M4 Pro, 14 threads.

#### `imora-html-to-text`

| Case | Gallery | Imora before | Imora now | Imora vs Gallery |
| --- | ---: | ---: | ---: | --- |
| album invite email (8.5 KB) | 201 µs | 33.2 µs | 29.8 µs | **6.7× faster** |
| 1318 parity documents | 182 ms | 3.2 ms | 3.0 ms | **62× faster** |

#### `imora-emails`

| Case | Gallery | Imora before | Imora now | Imora vs Gallery |
| --- | ---: | ---: | ---: | --- |
| album invite, html and text | 2.2 ms | 42.6 µs | 38.9 µs | **58× faster** |
| album invite with a custom template | 2.2 ms | 42.2 µs | 38.8 µs | **57× faster** |

#### `imora-user-agent`

| Case | Gallery | Imora before | Imora now | Imora vs Gallery |
| --- | ---: | ---: | ---: | --- |
| one chrome agent | 16.1 µs | 23.4 µs | 11.1 µs | **1.4× faster** |
| 7898 corpus agents | 284 ms | 779 ms | 126 ms | **2.3× faster** |

#### `imora-bullmq`

| Case | Gallery | Imora before | Imora now | Imora vs Gallery |
| --- | ---: | ---: | ---: | --- |
| redis ping round trip | 94.3 µs |  | 88.7 µs | **1.1× faster** |
| add a job | 125 µs |  | 123 µs | about the same |
| add, fetch and complete a job | 400 µs |  | 367 µs | **1.1× faster** |

#### `imora-media`

| Case | Gallery | Imora before | Imora now | Imora vs Gallery |
| --- | ---: | ---: | ---: | --- |
| thumbnails of a 20 MP jpeg | 241 ms | 136 ms | 135 ms | **1.8× faster** |
| decode a 20 MP jpeg to 1440 px | 215 ms |  | 116 ms | **1.9× faster** |
| thumbhash of 100x67 rgba | 268 µs | 172 µs | 170 µs | **1.6× faster** |
| read the exif of a photo | 13.2 ms | 75.6 ms | 8.8 ms | **1.5× faster** |

#### `imora-core`

| Case | Gallery | Imora before | Imora now | Imora vs Gallery |
| --- | ---: | ---: | ---: | --- |
| build the system config | n/a | 1.9 ms | 75.6 µs |  |
| build and deserialize the system config | n/a |  | 78.5 µs |  |

#### `imora-assets`

| Case | Gallery | Imora before | Imora now | Imora vs Gallery |
| --- | ---: | ---: | ---: | --- |
| validate a bulk update of 100 photos | 9.7 µs | 8.0 µs | 4.2 µs | **2.3× faster** |

#### `imora-library`

| Case | Gallery | Imora before | Imora now | Imora vs Gallery |
| --- | ---: | ---: | ---: | --- |
| validate a timeline bucket query | 1.4 µs |  | 398 ns | **3.4× faster** |
| reject an invalid timeline bucket query | 8.8 µs |  | 1.9 µs | **4.7× faster** |

#### `imora-ml`

| Case | Gallery | Imora before | Imora now | Imora vs Gallery |
| --- | ---: | ---: | ---: | --- |
| clip text search | 9.0 ms |  | 8.1 ms | **1.1× faster** |
| clip image embedding | 18.2 ms |  | 16.7 ms | **1.1× faster** |
| faces in a group photo (25 faces) | 930 ms |  | 927 ms | about the same |
| faces in a photo without people | 54.7 ms |  | 54.3 ms | about the same |
| pets in a photo | 46.6 ms |  | 45.6 ms | about the same |
| ocr of a photo | 72.6 ms |  | 72.5 ms | about the same |

#### `imora-upload`

| Case | Gallery | Imora before | Imora now | Imora vs Gallery |
| --- | ---: | ---: | ---: | --- |
| parse an 8 MB photo upload in 64 KiB chunks | 2.1 ms |  | 283 µs | **7.4× faster** |

#### `imora-js`

| Case | Gallery | Imora before | Imora now | Imora vs Gallery |
| --- | ---: | ---: | ---: | --- |
| stringify search metadata (250 assets, 350 KB) | 135 µs | 471 µs | 241 µs | 1.8× slower |
| stringify timeline bucket (227 assets, 52 KB) | 21.2 µs | 63.6 µs | 40.6 µs | 1.9× slower |
| number to string x10k | 230 µs | 224 µs | 221 µs | about the same |
| Number() parse x10k | 193 µs | 349 µs | 158 µs | **1.2× faster** |
| Date toISOString x10k | 4.5 ms | 724 µs | 274 µs | **17× faster** |

#### `imora-sync`

| Case | Gallery | Imora before | Imora now | Imora vs Gallery |
| --- | ---: | ---: | ---: | --- |
| rewrite 3000 asset and exif rows (1.8 MB) | 3.5 ms | 6.0 ms | 1.7 ms | **2.0× faster** |

<!-- results:local:end -->

## Per crate

Every crate of the workspace, what it is compared against and what changed while benchmarking. "Imora
before" in the tables is the same benchmark on the code as it was before a change, filled in where
the benchmark was run before the change.

| Crate | Compared against | Where |
| --- | --- | --- |
| `imora-js` | v8's `JSON.stringify`, `Number#toString`, `Number()`, `Date#toISOString` | results above |
| `imora-html-to-text` | html-to-text 9.0.5 | results above |
| `imora-emails` | gallery's react email templates through `@react-email/render` 2.1.0 | results above |
| `imora-user-agent` | ua-parser-js 2.0.10 | results above |
| `imora-bullmq` | bullmq 5.81.3, on the same redis | results above |
| `imora-media` | sharp 0.35.3, thumbhash 0.1.1, exiftool-vendored 35.21.0 | results above |
| `imora-ml` | gallery's python machine learning service | results above |
| `imora-core` | nothing: gallery builds its config once and caches it, imora now does too | results above |
| `imora-library`, `imora-assets` | zod 4.4.3 with gallery's own dto schemas | results above |
| `imora-sync` | the pg driver's `JSON.parse` then `JSON.stringify`, what gallery does per row | results above |
| `imora-upload` | busboy 1.6.0, which gallery's multer uses | results above |
| `imora-people`, `imora-sharing`, `imora-admin` | gallery's server: their work is sql, which both send alike | server comparison |
| `imora-jobs`, `imora-api`, `imora` | gallery's server and workers, end to end | server comparison |
| `imora-bench` | nothing, it is the timing harness | |

### `imora-js`

- **Json writer.** First rewritten to write bytes directly (471 µs to 218 µs on a 350 KB search
  result), then replaced by serde_json with a formatter that prints numbers like javascript's
  `Number#toString` (241 µs): a little slower on a `Value`, much less code. V8 stays about 1.8× faster
  on a `Value`, because every serde_json object owns a heap copy of each of its keys (13,771 small
  allocations here) where V8 shares one string per key. The busy routes no longer build a `Value`:
  metadata search, memories and the asset response serialize borrowed rows straight to bytes, see the
  server section.
- **`restringify`**, new: `JSON.stringify(JSON.parse(text))` in one pass over the text, without building
  a value. See `imora-sync`.
- **`Number()`** 349 µs to 157 µs for 10,000 numbers, **`toISOString`** 724 µs to 274 µs (17× v8, whose
  `Date` goes through its own calendar code).

### `imora-html-to-text` and `imora-emails`

- The parser re-validated utf-8 on every slice of text it had already validated: 33.2 µs to 29.8 µs per
  email. Emails follow: 42.6 µs to 38.9 µs for the html and text of an album invite.
- Against gallery the gap is structural. Gallery renders its react templates, then html-to-text walks
  the result, on every email (2.2 ms). Imora fills pre-rendered html and converts it (39 µs, 57×).

### `imora-user-agent`

- Every rule's regexes ran on every agent. Each regex now carries the literal text any match must
  contain, searched with `memchr`'s `memmem` finders built once, so most regexes are skipped without
  running. The agent's byte views are computed once instead of per rule, the regexes of replace and test
  properties are compiled once instead of on each use, and the capture buffer is reused.
- One chrome agent 23.4 µs to 11.1 µs, the 7,898 agent corpus 779 ms to 126 ms (2.3× ua-parser-js).
  The 7,980 case oracle test went from 25 s to 2.6 s.

### `imora-bullmq`

- No change. A job costs one redis round trip and one lua script on both sides, and both clients load
  the same scripts, so the timings are redis's. Imora is within 10% of bullmq either way.

### `imora-media`

- **Exif.** Every read started a new exiftool, which is a perl start of about 70 ms. Imora now keeps
  exiftool running in `-stay_open` mode, as exiftool-vendored does, with a small pool: 75.6 ms to 8.8 ms
  per photo (1.5× exiftool-vendored). A test compares the pooled output byte for byte with one-shot
  runs over several files.
- **Thumbnails.** The preview and thumbnail encodes run in parallel once the image is decoded. Decoding
  the 20 MP jpeg dominates and is libvips's own work, so the gain is small (136 ms to 135 ms), and the
  1.8× over sharp comes from imora driving libvips with fewer steps between the calls.
- **Thumbhash.** The cosines are computed once per coefficient instead of per pixel, with the same
  expressions so the result is bit for bit the same: 172 µs to 170 µs (1.6× the js package).

### `imora-ml`

- **Resampling.** The vertical pass of the pillow resampler port walked each output column down the
  source, a cache miss per pixel. It now adds whole source rows into a row of accumulators; the sums
  are integers, so the result is identical, and memory is read in order. This mattered most for ocr
  detection, where resizing was a fifth of the time.
- **Allocator.** Both binaries use `mimalloc`.
- **v2 exports.** `imora-onnx` derives the fp16 graphs and applies the provider rewrites in Rust, see "Immich's
  v2 model exports" below.
- The model inference itself is onnx runtime on both sides, the same library build. What differs is
  the work around it: decoding, resizing, alignment, postprocessing and json.

### `imora-core`

- **System config.** Building the config interpreted gallery's zod schema and compiled a new regex for
  every string check: 1.86 ms per build, on 32 code paths per request or job. The regexes are now
  compiled once (71 µs), and the 13 call sites that gallery serves from its in-memory config cache read
  imora's own cache, refreshed when the config is saved, like gallery's.

### `imora-library` and `imora-assets`

- The uuid list validators built each element's error path, a json array, even for valid elements.
  They now build it only on failure: a bulk update of 100 photos went from 8.04 µs to 4.2 µs (2.3×
  zod). A timeline query validates in 398 ns (3.4× zod), and rejecting an invalid one with gallery's
  exact error body takes 1.9 µs (4.7× zod).

### `imora-sync`

- Every sync row went through postgres's `json_build_object` text, a parse into a `serde_json::Value`,
  and a stringify, only to drop postgres's spaces and print numbers the javascript way. `restringify`
  does it in one pass, copying strings without escapes as they are: 3,000 real asset and exif rows went
  from 6.0 ms to 1.75 ms. That was 1.7× slower than gallery's `JSON.parse` then `JSON.stringify` and
  is now 2.1× faster. A test checks every fixture row gives the old bytes.

### `imora-upload`

- No change needed: the busboy port finds boundaries with simd `memmem`, busboy with its own
  streamsearch in javascript. Parsing an 8 MB upload takes 292 µs against busboy's 2.15 ms (7.4×).

## Immich 3.3, machine learning and thumbnails

Measured on 1 October 2026 on a laptop: AMD Ryzen 7 7435HS (8 cores, 16 threads), 16 GB, NVIDIA GeForce RTX
4050 Laptop GPU (6 GB). Each case is the median of 3 interleaved rounds of `bench/js/ml.mjs`, on the 1440 px
previews of `bench/fixtures`, models warmed up first. "Imora before" is the build before this round, "Imora now"
the build after it.

### On the CPU, 4 cores like production

Every service ran in docker limited to 4 cpus and 4 GB, on the onnx runtime of the image it ran in: Gallery's
5.7.0 image (onnx runtime 1.26) or Immich's v3.3.0-rc.1 image (1.30), Imora's binary inside the same image.

| Request | Gallery | Imora before | Imora now, gallery's runtime | Immich 3.3 | Imora now, immich's runtime |
| --- | ---: | ---: | ---: | ---: | ---: |
| clip text search | 30.4 ms | 29.0 ms | 17.3 ms | 18.0 ms | 16.8 ms |
| clip image embedding | 59.4 ms | 58.6 ms | 59.6 ms | 58.0 ms | 58.8 ms |
| faces in a group photo (25 faces) | 1471 ms | 1468 ms | 1451 ms | 1495 ms | 1503 ms |
| faces in a photo without people | 137 ms | 139 ms | 137 ms | 121 ms | 124 ms |
| pets in a photo | 164 ms | 164 ms | 163 ms | | |
| ocr of a photo | 160 ms | 162 ms | 150 ms | 144 ms | 145 ms |

Memory once idle, the heap of the process doing inference (anonymous memory) and what it maps from its
prepared model files, which the kernel can drop and share:

| Service | Heap | Mapped model files | Container total |
| --- | ---: | ---: | ---: |
| Gallery 5.7.0 | 1.67 GB, 1.77 GB with its supervisors | 55 MB | 1.84 GiB |
| Imora before | | | 1.64 GiB |
| Imora now, gallery's runtime | 221 MB | 812 MB | 373 MiB |
| Immich 3.3 | 148 MB, 259 MB with its supervisors | 752 MB | 1014 MiB |
| Imora now, immich's runtime | 102 MB | 710 MB | 137 MiB |

What changed, after Immich 3.3's service:

- **Prepacked models.** The first time a model is used on the cpu, a child process has onnx runtime write it
  again with its weights prepacked into a data file, re-lays that file so every region is aligned (a small
  protobuf rewriter in `crates/imora-ml/src/prepare.rs` moves the offsets), and records the onnx runtime build,
  the cpu flags and the shapes in a manifest. The service then opens that file, and the weights are mapped from
  disk instead of copied into the heap: the heap of a loaded service went from 1.25 GB to 313 MB.
- **Memory handed back.** Five seconds after the last request, and when a model is unloaded, both mimalloc heaps
  (imora's own and one preloaded for the whole process, as Immich's images do) and glibc's are trimmed: 313 MB
  to 102 MB.
- **Four threads for text search**, where every model had two: 30 ms to 17 ms.
- **Denormals flushed** on onnx runtime's threads and on the request threads, Immich's optimizer exclusions
  (`MatMulAddFusion` on cuda), faces recognized four at a time and text lines six at a time, ocr widths taken from
  Immich's buckets. On the cpu Immich 3.3 runs one face or line at a time on a graph that knows its batch is one,
  so Imora does too.
- **Models load side by side**, two requests for the same model share one load, and preloaded models are never
  unloaded.

### On the GPU

Natively, on the onnx runtime of Immich 3.3's cuda image (1.27.1) with its tensorrt rtx plugin (1.6.1), and the
cuda 12.2 and cudnn 9 libraries copied from that image.

| Request | Immich 3.3, tensorrt rtx | Imora now, tensorrt rtx |
| --- | ---: | ---: |
| clip text search | 2.4 ms | 1.9 ms |
| clip image embedding | 17.1 ms | 13.3 ms |
| faces in a group photo (25 faces) | 70.4 ms | 67.3 ms |
| faces in a photo without people | 14.2 ms | 11.9 ms |
| ocr of a photo | 40.2 ms | 32.7 ms |

On the cuda provider alone, with Gallery's onnx runtime (1.26):

| Request | Gallery | Imora before | Imora now |
| --- | ---: | ---: | ---: |
| clip text search | 3.2 ms | 2.6 ms | 2.5 ms |
| clip image embedding | 17.9 ms | 19.4 ms | 13.7 ms |
| faces in a group photo (25 faces) | 66.6 ms | 73.4 ms | 74.5 ms |
| faces in a photo without people | 15.7 ms | 20.8 ms | 13.1 ms |
| pets in a photo | 17.0 ms | | 12.6 ms |
| ocr of a photo | 40.0 ms | | 41.9 ms |

Imora before could not load the pet recognizer next to Gallery on the 6 GB card: its cuda arena grew by powers
of two, Imora now asks for what it needs like Immich 3.3. With cuda alone, Gallery sends the 25 faces as one
batch where Immich 3.3, and so Imora, sends batches of four, which suits tensorrt rtx better than cuda:
`MACHINE_LEARNING_MAX_BATCH_SIZE__FACIAL_RECOGNITION` raises it.

- **One graph per shape.** The providers other than the cpu get a graph pinned to each shape a model is fed,
  through onnx runtime's free dimension overrides under every name an exporter gives them: the face detector's
  640 pixel square, recognition batches of one and four, the ocr detector's canvases and the recognizer's widths
  and batches. Openvino, the provider production runs on its intel gpu, compiles a static graph much better than a
  dynamic one.
- **Compiled in a child process.** Openvino and tensorrt rtx keep what they compile in a folder per shape. A child
  process compiles there once, the service then loads the compiled graph: the ocr models on tensorrt rtx peaked at
  4.6 GB in the service, now 0.95 GB.
- **Tensorrt rtx** comes first when its plugin library sits beside onnx runtime, like Immich 3.3.
- **On i915**, intel's gpu driver, direct submission is turned off before openvino loads, as Immich 3.3 does.
- **Simd jpeg.** The `turbojpeg` crate builds libjpeg-turbo from source and leaves its simd code out when `nasm`
  is missing, which it was on this machine. Decoding a 1440 px preview went from 9.5 ms to 8 ms by taking
  libjpeg-turbo's buffer as it is instead of copying it pixel by pixel, then to about 4.6 ms with simd. The pixels
  are the same.
- **Fewer copies.** The models read the decoded image in place instead of cloning it, and the bilinear resize
  reuses its two rows instead of cloning them for every output row: 3.9 ms to 2.1 ms to prepare the face
  detector's input.

Every answer is byte for byte the one Immich 3.3's service gives, on the cpu and on tensorrt rtx, for the 31 jpeg
samples of Immich's e2e assets and the bench previews (clip image and text, faces, ocr), checked by
`dev/ml-parity.ts`. On 2 October 2026 the same held for those samples and 22 production previews on openvino's cpu
device in Immich's openvino image, and on an arm64 Ampere cpu: there opencv's `minAreaRect` and `boxPoints` round
differently, as gcc fuses their multiply adds on aarch64, and Imora fuses the same ones when built for aarch64. Imora before answers byte for byte like Gallery 5.7.0.

### Immich's v2 model exports

Measured on 5 October 2026 on the same laptop, medians of 3 interleaved rounds where the services ran together, of 3 rounds one after the other on the gpu. Imora always runs Immich 3.3's newer `v2`
exports, its `main` ones measured here from the build before: graphs that take the raw pixels and normalize them themselves, split face detector heads and a greedy
ctc head inside the ocr recognizer, their weights in a safetensors sidecar. Immich prepares them at runtime with
its `immich-model` library: an fp16 copy for every provider but the cpu, then rewrites per provider (attention
decomposed for openvino, tensorrt and migraphx, hard swish and skip layer norm fused, the patch embedding as a
matmul, the ctc decode moved to the host on openvino...). `crates/imora-onnx` does the same on the onnx protobuf.

**The graphs are Immich's.** `dev/onnx-parity/parity.sh` prepares each model with `immich-model` (the release
Immich 3.3 pins, on onnx 1.23.1 and onnxscript 0.7.2) and with `imora-onnx`, then runs both on onnx runtime's cpu
provider: 16 model towers (clip ViT-B-32, ViT-L-14, SigLIP2 B-16, SO400M-14-384 with its ragged patch grid, RN50,
XLM-Roberta and NLLB text towers, buffalo_l and antelopev2, PP-OCRv5 mobile and server) times 6 providers (cpu,
cuda, openvino, migraphx, coreml, tensorrt rtx), 96 graphs with the same operators and outputs bit for bit.

**The answers are Immich's.** Against Immich 3.3's own service with the `v2` revision, on the 31 images and 14
texts of `dev/ml-parity.ts` (clip image and text, faces, ocr), every answer is byte for byte the same on the cpu
(onnx runtime 1.30) and on openvino's cpu device (Immich's openvino image, onnx runtime 1.24.1, openvino 2025.4.1).

**Preparing is cheaper.** Once per model and provider, in a child process, and shared by every shape a
provider pins, where Immich prepares one copy per shape:

| Model, for openvino | `immich-model` | `imora-onnx` |
| --- | ---: | ---: |
| clip ViT-B-32 visual | 1.40 s, 447 MB peak | 0.65 s, 22 MB peak |
| clip SO400M-14-384 visual | 4.54 s, 1.76 GB peak | 2.27 s, 35 MB peak |

On the cpu, 4 cores and 4 GB in docker, on the onnx runtime of Immich's image (1.30), Imora's binary inside it:

| Request | Immich 3.3, main | Immich 3.3, v2 | Imora, main | Imora, v2 |
| --- | ---: | ---: | ---: | ---: |
| clip text search | 18.7 ms | 17.6 ms | 17.9 ms | 16.9 ms |
| clip image embedding | 59.1 ms | 56.8 ms | 54.5 ms | 52.5 ms |
| faces in a group photo (25 faces) | 1518 ms | 1519 ms | 1516 ms | 1513 ms |
| faces in a photo without people | 123.7 ms | 121.1 ms | 119.8 ms | 117.6 ms |
| ocr of a photo | 149.4 ms | 115.8 ms | 140.1 ms | 108.5 ms |

Once idle, containers of 426 MiB (Immich, main), 438 MiB (Immich, v2), 254 MiB (Imora, main) and 252 MiB (Imora,
v2). The cpu gets no fp16 graph, as Immich decides: v2 helps it through the normalization folded into the first
convolution, the fused skip layer norm, and an ocr recognizer that reads raw pixels.

On openvino's cpu device, in Immich's openvino image (onnx runtime 1.24.1), the revision changes little, since
openvino turns the fp16 weights back to fp32 for the cpu:

| Request | Immich 3.3, main | Immich 3.3, v2 | Imora, main | Imora, v2 |
| --- | ---: | ---: | ---: | ---: |
| clip text search | 12.7 ms | 12.4 ms | 11.2 ms | 11.3 ms |
| clip image embedding | 33.3 ms | 32.9 ms | 28.7 ms | 29.3 ms |
| faces in a group photo (25 faces) | 877 ms | 878 ms | 868 ms | 824 ms |
| faces in a photo without people | 81.1 ms | 80.0 ms | 79.8 ms | 79.9 ms |
| ocr of a photo | 98.7 ms | 98.4 ms | 96.3 ms | 96.3 ms |

On the gpu, natively on the onnx runtime of Immich's cuda image (1.27.1, tensorrt rtx plugin 1.6.1), where the
fp16 graphs count:

| Request | Imora, main, tensorrt rtx | Imora, v2, tensorrt rtx | Imora, main, cuda | Imora, v2, cuda |
| --- | ---: | ---: | ---: | ---: |
| clip text search | 2.05 ms | 1.26 ms | 2.59 ms | 1.44 ms |
| clip image embedding | 13.8 ms | 11.7 ms | 14.2 ms | 12.1 ms |
| faces in a group photo (25 faces) | 68.6 ms | 31.9 ms | 75.5 ms | 51.6 ms |
| faces in a photo without people | 12.4 ms | 8.5 ms | 13.5 ms | 10.4 ms |
| ocr of a photo | 32.7 ms | 25.1 ms | 42.1 ms | 29.3 ms |

An intel gpu like production's runs `main` at fp32, as Immich asks openvino to, and `v2` at its own fp16, which
could not be measured here: this laptop has no intel gpu.

**Switching revision means indexing again.** The v2 clip graphs are exported anew, so their embeddings are close
to `main`'s but not equal: on the e2e images a cosine of 0.971 on average and 0.942 at worst for images, 0.988 for
texts. Faces come out the same. Search and duplicate detection compare stored embeddings with new ones, so a
library indexed with `main` runs `imora refresh-smart-search`, which queues every asset again and keeps each stored
embedding until its new one replaces it, where Smart Search's "All" deletes them all first. Immich 3.3 keeps
`main` as its default, Imora does not.

### Thumbnails in linear light

Immich 3.3 resizes thumbnails in linear light. Imora follows it byte for byte, checked on 498 comparisons
(`dev/immich-thumbnails.mjs` and `cargo test -p imora-jobs matches_immich_linear_light`), on the same libvips 8.18.3
as sharp 0.35.3:

| Case | Gallery 5.7 (sharp) | Immich 3.3 (sharp) | Imora before | Imora now |
| --- | ---: | ---: | ---: | ---: |
| thumbnails of a 20 MP jpeg | 400 ms | 598 ms | 222 ms | 310 ms |
| decode a 20 MP jpeg to 1440 px | 348 ms | 530 ms | 162 ms | 248 ms |

Immich's pipeline costs half again with sharp, 39% with Imora, which streams the full size decode straight into
the linear resize instead of copying it into a buffer first, saving about 60 MB per 20 MP decode.

## Server, against Gallery's server

Measured on the container (4 cores) on 29 September, with Gallery 5.7.0 and Imora serving the
same test database side by side: latency at one request in flight and at 16, requests per second
over 3 seconds, and memory. Gallery has since been removed from the container, `dev/docker-parity.sh
bench` runs the same comparison against its docker image. The thumbnail rows are 404s on both sides (the test
database has no files on disk), so they time the not found path.

This run was made on the build before the parameter fix described under the next section: `/memories`
was then the one route slower than Gallery. The fix brought it from 23 ms to about 6 ms on the same
data, against Gallery's 13 ms.

<!-- results:server:start -->

#### `imora-api`

| Request | Gallery p50 | Imora p50 | Gallery p99 | Imora p99 | Gallery req/s | Imora req/s | Throughput |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| GET /server/ping, 1 in flight | 315 µs | 87.5 µs | 597 µs | 173 µs | 2899 | 11036 | **3.8× faster** |
| GET /server/ping, 16 in flight | 3.6 ms | 290 µs | 13.2 ms | 859 µs | 3957 | 51065 | **13× faster** |
| GET /server/features, 1 in flight | 545 µs | 174 µs | 1.7 ms | 312 µs | 1646 | 5355 | **3.3× faster** |
| GET /server/features, 16 in flight | 4.9 ms | 764 µs | 17.7 ms | 1.7 ms | 2842 | 20249 | **7.1× faster** |
| GET /server/config, 1 in flight | 1.1 ms | 237 µs | 1.7 ms | 438 µs | 841 | 3917 | **4.7× faster** |
| GET /server/config, 16 in flight | 8.8 ms | 1.1 ms | 17.4 ms | 2.3 ms | 1750 | 13844 | **7.9× faster** |
| GET /users/me, 1 in flight | 2.2 ms | 242 µs | 2.9 ms | 452 µs | 444 | 3825 | **8.6× faster** |
| GET /users/me, 16 in flight | 15.9 ms | 1.1 ms | 27.4 ms | 2.3 ms | 965 | 13606 | **14× faster** |
| GET /timeline/buckets, 1 in flight | 3.5 ms | 1.6 ms | 4.5 ms | 2.0 ms | 284 | 614 | **2.2× faster** |
| GET /timeline/buckets, 16 in flight | 23.0 ms | 6.1 ms | 41.2 ms | 9.6 ms | 669 | 2610 | **3.9× faster** |
| GET /timeline/bucket (95 assets), 1 in flight | 5.5 ms | 2.2 ms | 11.4 ms | 2.7 ms | 175 | 449 | **2.6× faster** |
| GET /timeline/bucket (95 assets), 16 in flight | 31.5 ms | 8.9 ms | 69.0 ms | 14.1 ms | 478 | 1780 | **3.7× faster** |
| GET /assets/:id, 1 in flight | 4.6 ms | 1.1 ms | 7.3 ms | 1.5 ms | 209 | 911 | **4.4× faster** |
| GET /assets/:id, 16 in flight | 28.7 ms | 4.3 ms | 55.1 ms | 7.2 ms | 541 | 3592 | **6.6× faster** |
| GET /assets/:id/thumbnail, 1 in flight | 3.2 ms | 686 µs | 4.4 ms | 950 µs | 294 | 1435 | **4.9× faster** |
| GET /assets/:id/thumbnail, 16 in flight | 23.3 ms | 2.7 ms | 33.1 ms | 4.8 ms | 673 | 5944 | **8.8× faster** |
| POST /search/metadata (250), 1 in flight | 21.8 ms | 18.9 ms | 25.8 ms | 20.7 ms | 45 | 53 | **1.2× faster** |
| POST /search/metadata (250), 16 in flight | 232 ms | 80.2 ms | 328 ms | 129 ms | 71 | 198 | **2.8× faster** |
| GET /albums, 1 in flight | 6.8 ms | 2.3 ms | 8.2 ms | 2.8 ms | 145 | 441 | **3.0× faster** |
| GET /albums, 16 in flight | 36.6 ms | 8.9 ms | 59.0 ms | 12.8 ms | 427 | 1775 | **4.2× faster** |
| GET /people, 1 in flight | 10.4 ms | 2.5 ms | 24.7 ms | 3.1 ms | 89 | 388 | **4.3× faster** |
| GET /people, 16 in flight | 48.6 ms | 10.1 ms | 73.9 ms | 15.2 ms | 325 | 1549 | **4.8× faster** |
| GET /memories, 1 in flight | 13.3 ms | 22.5 ms | 19.5 ms | 24.4 ms | 73 | 44 | 1.7× slower |
| GET /memories, 16 in flight | 67.3 ms | 90.9 ms | 125 ms | 135 ms | 234 | 174 | 1.3× slower |
| GET /map/markers, 1 in flight | 5.3 ms | 3.6 ms | 10.3 ms | 4.3 ms | 182 | 272 | **1.5× faster** |
| GET /map/markers, 16 in flight | 41.6 ms | 15.5 ms | 57.1 ms | 25.4 ms | 381 | 1029 | **2.7× faster** |
| POST /sync/stream (full), 1 in flight | 70.5 ms | 35.6 ms | 122 ms | 40.0 ms | 14 | 28 | **2.0× faster** |
| POST /sync/stream (full), 16 in flight | 653 ms | 159 ms | 905 ms | 220 ms | 27 | 101 | **3.8× faster** |

Resident memory after the runs: gallery 574 MiB, imora 435 MiB.

<!-- results:server:end -->

The runs are loud on a home server, so the container is only used for short checks: the comparisons
below are made on a development Mac instead.

## Server, before and after the rewrite

The same requests on a development Mac (M4 Pro), the build before this round (Toasty, `Value` based
responses) on one port and the build after it on another, both on the same local test database
(`dev/local-parity.sh up`, then `bun dev/http-bench.ts` with `BENCH_LABELS=imora-before,imora` and
`BENCH_PID_GALLERY`, `BENCH_PID_IMORA` set to the two processes). The two builds take turns for 5 rounds,
so load from other programs falls on both.

What changed:

- **Database layer.** Toasty is gone. Queries go through tokio-postgres with a deadpool pool, each
  statement prepared once per connection and reused. The auth and settings rows are plain structs
  with their own sql. Session and api key lookups join the user in the same query, as Gallery's do.
- **Parameters.** Every value is sent in postgres' text format. One the sql casts (`$1::uuid[]`) is
  left for postgres to type, and parsed once when bound. Sent as `text` instead, it was cast again for
  every row a scan looked at, since `array_in` is only stable: a 28 id `any($1::uuid[])` over 675
  assets took 15 ms instead of 0.5 ms. Parameters used bare stay `text`.
- **Typed responses.** Metadata search, memories and the asset response are serialized from borrowed
  rows with serde, without building json values; a date or number keeps the text postgres gave.
- **JSON writer.** `imora-js` writes through serde_json with a formatter for javascript's numbers,
  instead of a hand written writer.
- **Compression.** gzip and deflate come from `flate2` on zlib-rs, brotli from the C brotli library.
- **Caches.** Device names are cached per user agent, and a config save on another server now clears
  this one's cache before its clients hear of it.

<!-- results:server-local:start -->

#### `imora-api`

| Request | Before p50 | Now p50 | Before p99 | Now p99 | Before req/s | Now req/s | Throughput |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| GET /server/ping, 1 in flight | 44.7 µs | 44.6 µs | 96.9 µs | 97.9 µs | 20874 | 20828 | about the same |
| GET /server/ping, 16 in flight | 215 µs | 215 µs | 338 µs | 317 µs | 76644 | 77194 | about the same |
| GET /server/features, 1 in flight | 73.8 µs | 70.7 µs | 147 µs | 149 µs | 12756 | 13339 | about the same |
| GET /server/features, 16 in flight | 269 µs | 270 µs | 419 µs | 443 µs | 58942 | 58778 | about the same |
| GET /server/config, 1 in flight | 135 µs | 112 µs | 275 µs | 245 µs | 7019 | 8419 | **1.2× faster** |
| GET /server/config, 16 in flight | 537 µs | 505 µs | 914 µs | 890 µs | 29086 | 30546 | **1.1× faster** |
| GET /users/me, 1 in flight | 190 µs | 114 µs | 362 µs | 236 µs | 5046 | 8359 | **1.7× faster** |
| GET /users/me, 16 in flight | 728 µs | 510 µs | 1.3 ms | 892 µs | 21273 | 30643 | **1.4× faster** |
| GET /timeline/buckets, 1 in flight | 678 µs | 280 µs | 1.2 ms | 488 µs | 1436 | 3419 | **2.4× faster** |
| GET /timeline/buckets, 16 in flight | 1.1 ms | 763 µs | 1.9 ms | 1.4 ms | 13810 | 20516 | **1.5× faster** |
| GET /timeline/bucket (95 assets), 1 in flight | 943 µs | 782 µs | 1.7 ms | 1.3 ms | 1013 | 1220 | **1.2× faster** |
| GET /timeline/bucket (95 assets), 16 in flight | 1.6 ms | 1.3 ms | 2.6 ms | 2.2 ms | 9646 | 11777 | **1.2× faster** |
| GET /assets/:id, 1 in flight | 717 µs | 563 µs | 3.5 ms | 1.9 ms | 1203 | 1593 | **1.3× faster** |
| GET /assets/:id, 16 in flight | 1.3 ms | 998 µs | 3.0 ms | 2.1 ms | 12088 | 15259 | **1.3× faster** |
| GET /assets/:id/thumbnail, 1 in flight | 427 µs | 382 µs | 6.5 ms | 5.6 ms | 765 | 1507 | **2.0× faster** |
| GET /assets/:id/thumbnail, 16 in flight | 1.7 ms | 1.4 ms | 7.9 ms | 8.7 ms | 8004 | 8782 | **1.1× faster** |
| POST /search/metadata (250), 1 in flight | 10.0 ms | 6.5 ms | 16.1 ms | 8.3 ms | 101 | 155 | **1.5× faster** |
| POST /search/metadata (250), 16 in flight | 19.8 ms | 12.2 ms | 52.0 ms | 45.0 ms | 744 | 1136 | **1.5× faster** |
| GET /albums, 1 in flight | 748 µs | 588 µs | 1.2 ms | 912 µs | 1321 | 1666 | **1.3× faster** |
| GET /albums, 16 in flight | 5.3 ms | 5.6 ms | 12.9 ms | 16.7 ms | 2915 | 2648 | 1.1× slower |
| GET /people, 1 in flight | 1.1 ms | 873 µs | 1.6 ms | 1.3 ms | 887 | 1114 | **1.3× faster** |
| GET /people, 16 in flight | 1.6 ms | 1.3 ms | 3.3 ms | 3.2 ms | 9398 | 11169 | **1.2× faster** |
| GET /memories, 1 in flight | 1.7 ms | 1.1 ms | 2.8 ms | 1.7 ms | 590 | 887 | **1.5× faster** |
| GET /memories, 16 in flight | 2.9 ms | 2.3 ms | 4.3 ms | 3.4 ms | 5479 | 6692 | **1.2× faster** |
| GET /map/markers, 1 in flight | 1.4 ms | 1.2 ms | 1.9 ms | 1.6 ms | 698 | 822 | **1.2× faster** |
| GET /map/markers, 16 in flight | 2.3 ms | 2.0 ms | 4.4 ms | 3.7 ms | 6572 | 7720 | **1.2× faster** |
| POST /sync/stream (full), 1 in flight | 12.9 ms | 11.5 ms | 15.3 ms | 13.8 ms | 77 | 87 | **1.1× faster** |
| POST /sync/stream (full), 16 in flight | 21.7 ms | 19.6 ms | 33.3 ms | 29.0 ms | 714 | 804 | **1.1× faster** |

Resident memory after the runs: before 453 MiB, now 236 MiB.

<!-- results:server-local:end -->

## Running them

```sh
bench/fixtures/fetch.sh            # the photos, and their 1440 px previews
(cd bench/js && bun install)       # gallery's libraries at gallery's versions
(cd bench/js && bun run gallery)   # gallery's email templates from github at v5.7.0, bundled
bun bench/run.ts local             # every suite, imora and gallery in turns, into bench/results/local.jsonl
bun bench/report.ts local          # the tables above
cargo bench -p imora-media         # one crate's side on its own, `BENCH_TIME_MS` per case
node bench/js/media.mjs            # the gallery side of one suite
python3 bench/profile.py p.json.gz # a samply profile of a benchmark, summarised in the terminal
dev/docker-parity.sh bench         # the server comparison, against gallery's docker image
dev/local-parity.sh up             # two builds side by side locally, for http-bench and the flows
```

The machine learning suite needs both services running on the same model cache and on the CPU provider
(CoreML cannot start from every macOS sandbox, and production has none):

```sh
PYTHONPATH=bench/py/cpu-only MACHINE_LEARNING_CACHE_FOLDER=$PWD/.dev/ml-cache IMMICH_PORT=3003 \
  python -m immich_ml                                  # gallery's service, from its machine-learning folder
IMORA_ML_PROVIDERS=CPUExecutionProvider IMORA_ONNXRUNTIME_PATH=<the wheel's libonnxruntime> \
  MACHINE_LEARNING_CACHE_FOLDER=$PWD/.dev/ml-cache IMORA_ML_PORT=3013 cargo ml
bun bench/run.ts local ml
```
