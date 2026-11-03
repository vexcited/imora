> Hi! Imora is still in pre-release stage (0.x) so expect bugs, breaking changes or features rehaul.

## Features

All the features listed below are supported right now by Imora.
Yes it's huge and it'll be rewritten later to be less verbose but it might help you get a first eye on what's currently in there.

### Library

- Timeline of every photo and video, with a drag scrubber, live updates and thumbhash placeholders.
- Archive, favorites, recently added, trash with restore and automatic emptying, and a locked folder behind a PIN.
- Favorites are per user: anyone can favorite a photo they can see, shared ones included.
- Stacks, with a cover photo that moves on when the cover is trashed.
- Multi-select with keyboard shortcuts and bulk actions: add to album, share, download, favorite, stack, change location, move to the locked folder and trash with undo.
- Live photos, motion photos, HDR videos and RAW, HEIC, JPEG XL and every format libvips, ImageMagick and FFmpeg read.
- Map of every geotagged photo with clusters and filters, a places page, and a geolocation utility to fix missing or wrong locations.
- Duplicate detection with a review page that keeps the best copy, merges its metadata and stacks or trashes the rest.
- Large files utility.
- Library Cleanup: a daily rewind of the photos taken on this day to keep, favorite or trash, plus queues for blurry photos, screenshots, space hogs, bursts and duplicates, with undo and a review streak.

### Upload and backup

- Upload from the file picker, drag and drop or paste, with a progress panel.
- Resumable chunked uploads, so large files survive a dropped connection.
- Checksum deduplication, sidecar files and live photo pairing.

### Viewer and editing

- Full screen viewer with zoom, swipe navigation, keyboard shortcuts and a detail panel with EXIF, camera, lens, place, people and albums.
- Video playback with HLS streaming and transcoding.
- Text found in photos, shown as selectable boxes and searchable.
- Spatial Scene: photos with a clear subject turn into a 3D parallax scene that follows the mouse or the phone's tilt.
- Non-destructive editor: crop, rotate, mirror, exposure, contrast, saturation and invert, rendered into every thumbnail and download and undoable at any time.
- Non-destructive video trim.
- Description, rating, date and location edits from the detail panel.

### People and pets

- Face detection and recognition, with people you can name, merge, hide, give a birthday and a cover face.
- Face suggestions to review with the photo's context and keyboard shortcuts, and suggestions while naming a person that offer a merge.
- Moving faces to another or a new person, drawing faces by hand and reassigning them.
- People sharing within a group of users: share a person with a role, see the same human as one card, and keep names in sync.
- Pet detection and recognition, with species.
- Admin face cleanup: a guided scan that finds mismatched faces and proposes fixes, with a review queue.

### Search

- Smart search by content, with CLIP and SigLIP models.
- Search by file name, description, path or text in photos.
- Filters for people, places, cameras, lenses, dates, ratings, media type, favorites and archive, with live counts for every option.
- A command palette reachable everywhere, with search modes, typed filters, recent searches and previews.
- Automatic classification of photos into categories you configure.

### Memories

- On this day memories, birthday memories, trips, trip anniversaries, month recaps, themed memories and people together.
- A story viewer with autoplay, swipe and keyboard navigation.

### Albums and sharing

- Albums with covers, descriptions, sorting, owners, editors and viewers.
- Comments and likes on shared albums.
- Public links to albums or single photos, with passwords, expiry, custom slugs, metadata visibility, download and upload permissions.
- Visitors of a link can upload into it when allowed.
- Email notifications for album invites and updates, with customizable templates.

### Accounts and security

- Password, OAuth and passkey sign in, plus PIN codes.
- Native apps sign in through the web login, so passkeys work in them too.
- API keys with scoped permissions, and session management with device names.
- Storage quotas and storage labels per user.
- In-app notifications and a realtime socket for live updates.

### Administration

- Onboarding for the first admin.
- User management: create, edit, reset passwords and PIN codes, delete and restore.
- Job queues with pause, resume, run all or missing, and per queue concurrency.
- Server statistics and per user usage.
- System settings for every part of the server, searchable down to each setting.
- Storage template to organize files on disk, with a migration job.
- Integrity checks for missing, untracked and corrupted files on a schedule, with a report.
- Maintenance mode.
- Nightly tasks, trash and user deletion schedules.

### Machine learning and media processing

- A separate machine learning service in Rust for CLIP, face recognition, OCR with PP-OCR models, pet recognition and depth estimation.
- Runs on the CPU, CUDA, TensorRT-RTX, OpenVINO, ROCm MIGraphX and CoreML.
- Thumbnails and previews in JPEG, WebP or JPEG XL, resampled in linear light.
- Video transcoding to H.264, HEVC, VP9 or AV1, with NVENC, Quick Sync, VAAPI and RKMPP hardware acceleration and HDR tone mapping.
- Reverse geocoding of places, done offline.

## Install

Imora is two programs: `imora`, the server with the web app built in and `imora-ml`, the machine learning service.

Every release carries both binaries for `amd64` and `arm64`, as `imora-linux-<arch>` and `imora-ml-linux-<arch>`, each with its `.sha256`.

The machine learning service is also built for Apple silicon Macs as `imora-ml-darwin-arm64`, to run on CoreML as one of the machine learning servers set in the admin settings, with the `libonnxruntime.dylib` of onnx runtime 1.24.1 next to it, set in `IMORA_ONNXRUNTIME_PATH`.

To build both from source, the requirements are in [CONTRIBUTING.md](CONTRIBUTING.md):

```sh
cd web && bun install --frozen-lockfile && bun run build && cd ..
cargo build --release --locked --bin imora --bin imora-ml
```

## Migrating from Immich or Noodle Gallery

Imora runs on Noodle Gallery 5.10's schema with Immich 3.4.0-rc.1's migrations, and migrates the database there on
its first start like Gallery does. It takes over these directly:

- **Noodle Gallery 5.7 to 5.10**, including a database an earlier Imora ran on.
- **Immich 3.2 to 3.4.0-rc.1**, with every Gallery migration, like Gallery takes over Immich.

Immich's person sharing and cluster groups come across as they are, people shared between users included, and
work in Imora. Gallery 5.10 keeps one person per person group and leaves them off; Imora drops that rule with its
own migrations, recorded in `imora_migrations`, which Gallery does not read.

A database migrated by a newer Immich or Gallery is refused and left as it is. Gallery 5.10 refuses the Immich 3.4
migrations, so going back means restoring the dump. For a build on the same Immich base without Imora's own
migrations, `imora hand-back` undoes them while the server is stopped: people that share a person group are split
apart as Gallery splits them, and their shares are kept for the next upgrade to restore.

Make a database dump before anything, Imora has no backup feature:

```sh
pg_dumpall --clean --if-exists --username=postgres | gzip > dump.sql.gz
```

On its first start Imora renames what Immich named after itself: the database function `immich_uuid_v7`
becomes `imora_uuid_v7`, with the triggers that call it, the `.immich` markers of the storage folders become
`.imora`, and the queues move from `immich_bull` to `imora_bull` in redis. Gallery and Immich do not start on that
database afterwards without renaming them back, and their mobile apps do not connect to Imora.

### Environment variables

Immich's and Gallery's `IMMICH_*` variables are named `IMORA_*` in Imora, which warns about any `IMMICH_*` one
left at startup. `DB_*`, `REDIS_*` and `MACHINE_LEARNING_*` keep their names. The machine learning service listens on
`IMORA_ML_HOST` and `IMORA_ML_PORT` where Immich's read `IMMICH_HOST` and `IMMICH_PORT`.

```sh
sed -i 's/^IMMICH_/IMORA_/' .env
```

### Switching

1. Stop the old server and machine learning service.
2. Rename the variables in `.env` as above, with `DB_*` pointing at the existing database and
   `IMORA_MEDIA_LOCATION` at the existing media folder. Moving the media is fine: Imora rewrites the stored paths on
   its first start, like Immich does when its media folder moves.
3. Start `imora` and `imora-ml`. Point the machine learning url in the admin settings at `imora-ml` if it moved.
4. Once it works, remove the old install. Keep the database dump until you are sure.

## Inspiration

- [Immich](https://github.com/immich-app/immich)
- [Noodle Gallery](https://github.com/open-noodle/gallery)
