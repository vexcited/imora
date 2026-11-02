# Imora compared with Noodle Gallery

Written on 2026-09-27. The reference is Noodle Gallery 5.7.0 as it was deployed on pct 106, which is Immich with the fork's
additions. Every item below is something Gallery does, checked against Imora's source.

- `[x]` Imora has it and behaves the same way.
- `[~]` Imora has part of it. The note after `Imora:` says what differs.
- `[ ]` Imora does not have it yet.
- `[fork]` marks things only Noodle Gallery has, upstream Immich does not.

The server part lists every operation in Gallery's OpenAPI spec. The web part is an inventory of 2,228 user facing
features read from Gallery's SvelteKit source, from whole pages down to single shortcuts, tooltips and empty states.
Each one was checked against Imora's web and server code by reading it, so a few calls may be off by a shade between
`[~]` and `[x]`. Sections end with an "Imora only" list for things Imora does that Gallery does not.

Some of Gallery's features will not come to Imora: external libraries, database backups, shared spaces, workflows,
Google Takeout and iCloud imports, licensing and payments, folders, tags, partners, user groups and the Android APK
links for Obtainium. Their 108 API operations and 496 web items are listed under "Not planned" at the end and left
out of the counts, so the web lists below hold the remaining 1,733 features.

## Summary

| Area | Same | Partial | Missing |
| --- | ---: | ---: | ---: |
| Server API operations | 271 | | 0 |
| Route map | 33 | 1 | 1 |
| App shell | 64 | 38 | 61 |
| Auth | 25 | 4 | 2 |
| User settings | 17 | 24 | 23 |
| Timeline and timeline pages | 64 | 63 | 96 |
| Asset viewer | 41 | 71 | 103 |
| Memories | 21 | 6 | 2 |
| Albums | 21 | 30 | 50 |
| Explore | 3 | 5 | 0 |
| Sharing | 22 | 22 | 20 |
| People and faces | 24 | 35 | 40 |
| Search | 9 | 21 | 14 |
| Command palette | 5 | 25 | 71 |
| Utilities | 32 | 7 | 6 |
| Fork concepts | 12 | 9 | 14 |
| Administration | 298 | 120 | 64 |
| **Web total** | **691** | **481** | **567** |

Read the web numbers with the scope in mind. Large blocks are missing on purpose or wait on one missing foundation:

- **Background jobs are ported.** Imora works Gallery's queues with the thumbnail, metadata, sidecar, smart
  search, duplicate, face, people identity, OCR, pet, classification, transcoding, storage template and file
  migration jobs, each compared against Gallery on real samples, and runs them in production in place of Gallery.
  The notification jobs send Gallery's emails, the nightly scheduler queues Gallery's nightly jobs, the integrity
  checks run on their configured schedules, deleted users are purged, and memories are generated and cleaned up. The
  web app has admin pages for users, queues, server stats, storage migration and maintenance, and a system
  settings page for every Gallery section in scope, machine learning, video transcoding and images included.
- **Upload is done.** The file picker, drag and drop, paste, the upload panel, album and shared link uploads and
  profile pictures work like Gallery's.
- **Shared spaces are not planned.** Imora's queries still follow Gallery's rules for spaces where they meet them,
  and refuse requests that would reach a space; the production instance has none.
- **Bulk actions.** Most `[~]` lines in the timeline, viewer and albums are selection bars that offer add to album,
  share and download, while Gallery also offers favorite, archive, trash, stack, rotate, date, location and more.
- **Admin settings.** Every system settings section in scope has a page. The settings lines that stay `[~]` differ
  in details such as help links, confirmations, the auto-classification editor and a few memory and server settings
  the page does not show yet; most other `[~]` lines in Administration are in face cleanup and user management.

## Server API

All 263 operations in scope are implemented, out of Gallery's 371. Every implemented route answers like Gallery byte for byte:
status, body, key order, headers, cookies, validation messages and database writes. That was checked by 87 flows and single
requests replayed against an isolated Gallery, and against Gallery's OpenAPI schemas.

On 1 October 2026 they ran on one machine against Gallery 5.7.0's docker image: 81 of
the 87 flows came out identical, the 6 others differ only by the Immich 3.3 changes below (hidden assets in large
file search, `AuthUsersV2` in enum lists, the new `on_asset_update`, `.jfif` in the media types, linear light
profile pictures and the integrity `limit`). Memory generation matched Gallery on 48 of 48 memories with the
birthday rule set aside, and the 97 end to end checks passed.

On 2 October 2026 all 33 job flows ran on Immich's e2e assets plus 28 production files (named people seen in several
photos, live photos and videos, `PARITY_EXTRA_SAMPLES`), with nothing skipped: 28 came out identical. Thumbnails,
edits, edits undo and the face repair thumbnail differ by their linear light pixels and thumbhashes. HLS differs in
segment bytes only: both servers run the same ffmpeg command, and x265 gives other bytes for the same command run
twice in Gallery's image.

### Differences inside implemented routes

- [x] Like Gallery's api, Imora always queues the jobs Gallery queues after a write, the people routes included
  (person thumbnails, file deletes, space person metadata backfills, suggestion scans, and a merge's follow ups
  after its commit). Redis is required with Gallery's defaults, and `IMORA_WORKERS_INCLUDE` and `IMORA_WORKERS_EXCLUDE`, Gallery's
  `IMMICH_WORKERS_*`, choose whether the process serves http (`api`) and works the queues (`microservices`).
- [x] Album notifications go through Gallery's `NotifyAlbumInvite` and `NotifyAlbumUpdate` jobs and emails. Emails
  match Gallery's html and text, custom templates included: the text comes from a port of html-to-text 9.0.5 and
  htmlparser2, and a template it throws on fails the job or the preview like it does in Gallery.
- [x] Session device names come from a port of ua-parser-js 2.0.10's browser, device type and os rules, checked
  against Gallery's own install on 7,980 user agents.
- [x] Profile pictures, uploaded or imported from the OAuth provider, go through the same libvips pipeline as
  Gallery's and come out byte for byte the same.
- [x] `/server/about` reports the versions of the tools Imora runs, read like Gallery reads them: ExifTool, FFmpeg,
  libvips and ImageMagick, which libvips loads for formats it cannot read itself. Node.js is left out, Imora does not
  run it.
- [x] Visitors of a link that allows uploads can upload, into the link's album or its list of photos.
- [x] The admin face cleanup routes, including the scan job, answer like Gallery; Nest's `ParseUUIDPipe` errors included.
- [x] `/sync/stream` sends every shared space and library stream like Gallery (deletes, upserts and backfills), for
  whatever spaces and libraries the database holds. A deprecated type asked for after lines went out leaves the
  response open like Gallery's, and compressed streams send their headers at once and bytes as the encoder emits them.
- [x] A config save runs Gallery's worker listeners before answering: classification categories removed or made
  stricter lose their tags, a new clip model drops or resizes the embeddings, a new pet recognition model purges
  and reprocesses, and turning suggestions or the version check on queues their jobs. The same listeners run at
  startup, and Imora runs Gallery's hourly release check.
- [~] `/server/version` adds `product: "imora"` and `features`, the optional api areas Imora serves, after Gallery's
  fields. Clients such as Imora for iOS already read this public route, so they tell Imora apart from Gallery and
  Immich, whose answer stops at `prerelease`, without a second request, and gate on `features` for what Imora leaves
  out. It also carries Immich 3.4's `featureLevel` after `prerelease`, at 2 since it has passkeys, and so do the
  socket's `on_server_version` and the versions of `on_new_release`.
- [~] Imora reports its own version, 0.0.0, where Gallery reports its release: `/server/version`, `/server/about`,
  the socket's `on_server_version` and the version history it records at startup. The release check and the
  release links read Imora's repository on code.vexcited.com, where no release is published yet. Clients that
  compare the server version with Gallery's releases see an older server.

### Changes taken from Immich 3.3

Gallery 5.7.0 is built on Immich 3.2. Imora takes these changes from Immich v3.3.0-rc.1 ahead of Gallery, so on
them it answers like Immich 3.3 rather than like Gallery:

- [x] Reverse geocoding names countries after GeoNames' `countryInfo.txt` (`The Netherlands`, `Czechia`, `Kosovo`...)
  instead of i18n-iso-countries. The names already stored are rewritten at startup, like Immich's
  `RenameGeoNamesCountries` migration.
- [x] An OAuth login syncs the storage quota claim, and the storage label claim when it is not the default
  `preferred_username`, of an existing user on every login, not only at registration. A quota claim of `-1` means
  unlimited, and a storage label another user holds is left alone.
- [x] Birthday memories follow Immich 3.3: the photos of a named person taken on their birthday in earlier years, up
  to five a year and 25 in all, shown from three days before the birthday until its end, Feb 29 birthdays observed
  on Feb 28 in other years. They are stored as Gallery's `birthday` rule memories, which Gallery's web and mobile
  apps already show, rather than as Immich's new `birthday` memory type, which Gallery's mobile app cannot read.
- [x] Thumbnails, previews, thumbhashes, face crops and profile pictures are resampled in linear light, byte for byte
  like Immich 3.3's sharp pipeline.
- [x] Rotated videos are scaled by their displayed orientation, and hardware decoding by their stored one.
- [x] Samsung videos get their make and model from `SamsungModel` and `Author`, and Samsung's HEIF rotation tag is
  ignored.
- [x] `.jfif` files upload as jpegs.
- [x] Large file search leaves hidden assets out unless asked for them.
- [x] Updating an asset without changing its metadata sends `on_asset_update` instead of queueing a sidecar write.
- [x] The integrity check matches untracked files whatever their unicode normalization, and the report `limit` is
  coerced from the query string.
- [x] The `AuthUsersV2` sync type of Immich 3.3's mobile app is accepted, its `oauthId` is null when unset.
- [x] The expired trash check logs how many assets it queued.
- [x] The machine learning service always runs Immich's `v2` model exports, where Gallery and Immich default to
  `main`: downloaded from that revision into `<model>/v2`, fp16 on every provider but the cpu, and the rewrites of
  Immich's `immich-model` for each provider, ported in `crates/imora-onnx`. 96 prepared graphs (16 models, 6
  providers) are bit for bit `immich-model`'s, and the service answers byte for byte like Immich 3.3's on the cpu
  and on openvino. Gallery's pet models only exist as `main` and run as they are. A library indexed with `main`
  embeddings runs Smart Search again on all assets, as v2's clip embeddings differ slightly. See `docs/benchmarks.md` for the timings.
- [x] Clip models whose preprocessing config says `resize_mode: squash`, the SigLIP ones, are squashed onto their
  square instead of cropped, on both revisions, like Immich 3.3 and open_clip.

### Changes taken from Immich 3.3 and 3.4

Taken from Immich up to v3.4.0-rc.1, where it answers like Immich rather than like Gallery 5.7.0:

- [x] A database newer than Gallery 5.7.0 is refused at startup: a `gallery_migrations` table, which Gallery 5.9 adds,
  or a `kysely_migrations` row the bootstrap dumps do not hold. A null `user.oauthId`, which Immich 3.3 writes, reads
  as `""`.
- [x] `PUT /users/me` ignores `password`. The forced password change asks for the current one and goes through
  `POST /auth/change-password`.
- [x] Shared links: `GET /albums/:id` answers `albumUsers: []` without `contributorCounts`, every asset mapping leaves
  out `owner` and `people` and strips metadata when the link hides it, `/search/metadata` included, and archive
  downloads always zip the edited files.
- [x] Every shared link response shows the album owner in `album.albumUsers`, `/shared-links/me` and the link login included.
- [x] `GET /assets/:id` ends with `canEdit`, whether the caller may update the asset, like Gallery 5.10. Shared link sessions do not get it.
- [x] Custom email templates escape the values they insert, lodash style, and the preview text has its tags stripped.
  The default templates are unchanged.
- [x] Resolving a duplicate group only touches the caller's own assets.
- [x] `POST /oauth/authorize` only sets the state cookie when the server made the state, and the verifier cookie only
  when there is a verifier.
- [x] `POST /assets` from a link without upload rights answers 400 before the checksum lookup, and linking a motion
  video needs update access on it.
- [x] The admin notification routes need `notification.create`.
- [x] The integrity walk does not follow symbolic links.
- [x] Storage labels keep their dots, sanitized like the `sanitize-filename` package.
- [x] Assets seen through a shared album can be shared, into one's own albums for example.
- [x] The storage template sanitizes make, model and lens model, and checks the destination by path components.
- [x] Re-extracting a motion photo only deletes the old motion video from disk when Imora extracted it.
- [x] OCR search text survives edits and thumbnail regeneration, tokenized so CJK text becomes overlapping pairs.
- [x] Smart Search encodes edited assets from their edited preview.
- [x] With software decoding, VAAPI and QSV convert to nv12 before `hwupload`.
- [x] TensorRT-RTX runs one session at a time and CUDA is not used next to it. OCR max resolutions are rounded up to a
  multiple of 32. Model names that differ only by an `immich-app/` prefix share one cached model.
- [x] PP-OCRv6 tiny, small and medium models.
- [x] Thumbnails and previews can be JPEG XL, served as `image/jxl`, when libvips has `jxlsave`.
- [x] `isUpcoming` memories compare against the server's wall clock read as UTC.
- [x] ISO values above 65535 are read, from `RecommendedExposureIndex` then `StandardOutputSensitivity`.
- [x] Storage usage counts `f_frsize` blocks, right on virtiofs.
- [x] Metadata faces win over machine learning duplicates when matching faces.
- [x] Facial recognition and duplicate detection take Immich's advisory locks 900 and 1000.
- [x] `/sync/stream` accepts `AssetFacesV3` and sends `AssetFaceV3`.
- [x] `GET /people` takes a `name` filter.
- [x] Passkeys: the `/passkeys` routes, the `auth_challenge` rows that live 5 minutes and the nightly
  `AuthChallengeCleanup`, the `passkey` admin config with its domain and additional domains, `passkey.enabled` in the
  user and public config, and `featureLevel` 2. Ceremonies are verified like `@simplewebauthn/server` 14 on Node 24:
  ML-DSA-44, EdDSA, ES256 and RS256 keys, `none`, `packed` and `fido-u2f` attestation. The `android-key`, `tpm`,
  `apple` and `android-safetynet` formats, which browsers do not send when no attestation is asked for, are refused.
  The relying party is named `Imora`, mobile apps without an origin header still get Immich's `my.immich.app`.
- [x] The user config shows `oauth.accountManagementUrl` and `notifications.smtp.enabled`. The public config shows
  `ffmpeg.realtime.enabled` and `map`, and neither holds `theme` anymore. `/custom.css` still serves it.

### Changes taken from Gallery 5.8 to 5.10

Fixes from Gallery up to v5.10.0-rc.1 that need no schema change:

- [x] Trashing a stack's cover makes the oldest member still outside the trash the cover, and a stack only shows as
  one while two or more members are outside the trash.
- [x] Files with no zone use the server's TZ: videos where exiftool only assumed UTC, and dateless files falling back
  to file times.
- [x] Timeline, facets, suggestions, the filtered map and search share one taken range on `localDateTime`, its end
  exclusive. `/server/features` has `localTakenRange: true`. Gallery's index for it is a migration Imora leaves out.
- [x] Video playback serves the original with `no-cache` until the encoded video exists.
- [x] A face cleanup scan whose worker vanished reads as failed and can be run again.
- [x] Face reassignment is one transaction. Drawing a face by hand drains pending suggestions and clears negative
  verdicts, and a name made of spaces is not scanned for suggestions.

### Outside the OpenAPI spec

- [x] `/.well-known/imora`, which imora's mobile app reads to find the api, and `/custom.css` with the admin's custom
  css, both served outside `/api` like Gallery's `AppController`.
- [x] `/.well-known/webauthn`, the origins of the passkey domains for related origin requests, 404 without a domain.
- [x] Express `compression` 1.8.1 on everything Nest answers: `Vary: Accept-Encoding` on compressible types (as
  mime-db 1.54 flags them), then br, gzip or deflate from 1 KB on, negotiated like negotiator 0.6.4.
- [x] The correlation id is echoed on `/api` routes only. Body parser errors carry `x-correlation-id: undefined`
  and no `Vary`, as in Gallery where the parser answers before either middleware runs.
- [x] `/favicon.ico` and `/favicon.svg` are served from Imora's own web app, with the Imora mark, in place of
  Gallery's static web files.
- [x] Resumable uploads, listed as `chunkedUploads` in `/server/version`: `POST /assets/uploads` takes the fields of
  `POST /assets` as json with the file's `filename`, `size` and `checksum`, and answers `{ uploadId, offset }`, or
  Gallery's duplicate answer. Asking again for the same checksum resumes the open session. Each
  `PATCH /assets/uploads/{id}` sends raw bytes at its `Upload-Offset` header and lands whole or not at all, a wrong
  offset gets 409 with the server's. The chunk that completes the file answers like `POST /assets`. Sessions live in
  `upload-sessions/` and go after 7 days without writes.

### Realtime socket

- [x] Socket.IO at `/api/socket.io` with the websocket transport only, as Gallery configures it, including its
  answers to polling, CORS preflight and the client bundle downloads.
- [x] The same handshake authentication as Gallery: session cookie, bearer token or API key header. Shared links
  are refused and API keys need the `all` permission.
- [x] `on_server_version` and `on_new_release` on connect, with Gallery's version check rules.
- [x] `on_session_delete` after sign out, OAuth back channel logout and session removal, half a second later like
  Gallery.
- [x] `on_asset_trash`, `on_asset_restore`, `on_asset_stack_update`, `on_album_update`, `on_notification` and `on_config_update` for every
  action Imora performs that emits them in Gallery.
- [x] Imora joins Gallery's Redis adapter cluster, so events Gallery's workers emit (`on_upload_success`,
  `on_asset_update`, `on_person_thumbnail`, `on_asset_delete`, `on_user_delete`, `on_asset_stack_update`,
  `AppRestartV1`, `AssetUploadReadyV2`, `AssetEditReadyV2`) reach clients connected to Imora, and the other way round.
- [x] A config save tells Gallery's nodes through the cluster (`ConfigUpdate`), so they reload it at once, and
  Imora answers Gallery's `AppRestart` cluster request.
- [x] Imora's workers emit the events Gallery's jobs do: `on_upload_success`, `AssetUploadReadyV2`,
  `on_asset_update`, `on_asset_hidden` and `on_person_thumbnail`.
- [x] Imora's jobs also emit `on_asset_delete` after a permanent delete and `AssetEditReadyV2` once edits are rendered.
- [x] Imora emits `on_user_delete` from its user purge job, and `AppRestartV1` when it enters or leaves maintenance mode,
  then restarts itself the way Gallery's workers do.

### Operations

#### API keys (7 of 7)

- [x] `GET /api-keys` getApiKeys
- [x] `POST /api-keys` createApiKey
- [x] `GET /api-keys/me` getMyApiKey
- [x] `DELETE /api-keys/{id}` deleteApiKey
- [x] `GET /api-keys/{id}` getApiKey
- [x] `PUT /api-keys/{id}` updateApiKey, deprecated
- [x] `POST /api-keys/{id}/rotate` rotateApiKey

#### Activities (4 of 4)

- [x] `GET /activities` getActivities
- [x] `POST /activities` createActivity
- [x] `GET /activities/statistics` getActivityStatistics
- [x] `DELETE /activities/{id}` deleteActivity

#### Albums (14 of 14)

- [x] `GET /albums` getAllAlbums
- [x] `POST /albums` createAlbum
- [x] `PUT /albums/assets` addAssetsToAlbums
- [x] `GET /albums/names` getAlbumNames
- [x] `GET /albums/statistics` getAlbumStatistics
- [x] `DELETE /albums/{id}` deleteAlbum
- [x] `GET /albums/{id}` getAlbumInfo
- [x] `PATCH /albums/{id}` updateAlbumInfo
- [x] `DELETE /albums/{id}/assets` removeAssetFromAlbum
- [x] `PUT /albums/{id}/assets` addAssetsToAlbum
- [x] `GET /albums/{id}/map-markers` getAlbumMapMarkers
- [x] `DELETE /albums/{id}/user/{userId}` removeUserFromAlbum
- [x] `PUT /albums/{id}/user/{userId}` updateAlbumUser
- [x] `PUT /albums/{id}/users` addUsersToAlbum

#### Asset files (4 of 4)

- [x] `GET /asset-files` searchAssetFiles
- [x] `DELETE /asset-files/{id}` deleteAssetFile
- [x] `GET /asset-files/{id}` getAssetFile
- [x] `GET /asset-files/{id}/download` downloadAssetFile

#### Assets (26 of 26)

- [x] `DELETE /assets` deleteAssets
- [x] `POST /assets` uploadAsset
- [x] `PUT /assets` updateAssets, deprecated
- [x] `POST /assets/bulk-upload-check` checkBulkUpload
- [x] `PUT /assets/copy` copyAsset
- [x] `POST /assets/jobs` runAssetJobs
- [x] `DELETE /assets/metadata` deleteBulkAssetMetadata
- [x] `PUT /assets/metadata` updateBulkAssetMetadata
- [x] `GET /assets/statistics` getAssetStatistics
- [x] `GET /assets/{id}` getAssetInfo
- [x] `PUT /assets/{id}` updateAsset, deprecated
- [x] `DELETE /assets/{id}/edits` removeAssetEdits
- [x] `GET /assets/{id}/edits` getAssetEdits
- [x] `PUT /assets/{id}/edits` editAsset
- [x] `GET /assets/{id}/metadata` getAssetMetadata
- [x] `PUT /assets/{id}/metadata` updateAssetMetadata
- [x] `DELETE /assets/{id}/metadata/{key}` deleteAssetMetadata
- [x] `GET /assets/{id}/metadata/{key}` getAssetMetadataByKey
- [x] `GET /assets/{id}/ocr` getAssetOcr
- [x] `GET /assets/{id}/original` downloadAsset
- [x] `GET /assets/{id}/thumbnail` viewAsset
- [x] `GET /assets/{id}/video/playback` playAssetVideo
- [x] `GET /assets/{id}/video/stream/main.m3u8` getMainPlaylist
- [x] `DELETE /assets/{id}/video/stream/{sessionId}` endSession
- [x] `GET /assets/{id}/video/stream/{sessionId}/{variantIndex}/playlist.m3u8` getMediaPlaylist
- [x] `GET /assets/{id}/video/stream/{sessionId}/{variantIndex}/{filename}` getSegment

#### Authentication (17 of 17)

- [x] `POST /auth/admin-sign-up` signUpAdmin
- [x] `POST /auth/change-password` changePassword
- [x] `POST /auth/login` login
- [x] `POST /auth/logout` logout
- [x] `DELETE /auth/pin-code` resetPinCode
- [x] `POST /auth/pin-code` setupPinCode
- [x] `PUT /auth/pin-code` changePinCode
- [x] `POST /auth/session/lock` lockAuthSession
- [x] `POST /auth/session/unlock` unlockAuthSession
- [x] `GET /auth/status` getAuthStatus
- [x] `POST /auth/validateToken` validateAccessToken
- [x] `POST /oauth/authorize` startOAuth
- [x] `POST /oauth/backchannel-logout` logoutOAuth
- [x] `POST /oauth/callback` finishOAuth
- [x] `POST /oauth/link` linkOAuthAccount
- [x] `GET /oauth/mobile-redirect` redirectOAuthToMobile
- [x] `POST /oauth/unlink` unlinkOAuthAccount

#### Authentication (admin) (1 of 1)

- [x] `POST /admin/auth/unlink-all` unlinkAllOAuthAccountsAdmin

#### Imora only, app sign in through the web login

A native passkey prompt needs the server's domain built into the app, which a self-hosted server cannot give. So
Imora's apps open `/auth/app` in a web authentication session such as iOS's `ASWebAuthenticationSession`, where the
browser sees the server's real domain and the passkeys made on the web work, as do password and OAuth logins. The
flow is OAuth's authorization code flow with S256 PKCE, and `appLogin` in `/server/version` says the server has it.

- [x] `/auth/app` with `redirect_uri`, `state`, `code_challenge` and `code_challenge_method=S256`. Only a
  `redirect_uri` on the `app.imora` scheme is accepted, anything else shows an error and never redirects. A visitor
  who is not signed in goes through the usual login page first, with only the methods the server enables, then
  confirms the account. Continue redirects to `redirect_uri?code=...&state=...`, Cancel to
  `redirect_uri?error=access_denied&state=...`.
- [x] `POST /auth/app/code` createAppLoginCode, `{ codeChallenge, redirectUri }` from a signed in session only,
  answers `{ code }`. The code is single use, lives 5 minutes in redis under its sha256 so every api process sees it,
  and is bound to the user, the challenge and the redirect uri.
- [x] `POST /auth/app/token` exchangeAppLoginCode, public, `{ code, codeVerifier, redirectUri }`. The code is taken
  out of redis in one step, so a replay or a wrong verifier spends it. Answers 201 with `POST /auth/login`'s body and
  cookies, the session named after the app's user agent and `imora_auth_type` set to `app`. Failures answer 400,
  "Invalid or expired code", "Redirect uri does not match" or "Code verifier does not match", and are logged with
  the client's ip address like failed logins.

#### Classification (1 of 1)

- [x] `POST /classification/scan` scanClassification

#### Config (admin) (3 of 3)

- [x] `GET /admin/config` getAdminConfig
- [x] `PUT /admin/config` updateAdminConfig
- [x] `GET /admin/config/defaults` getAdminConfigDefaults

#### Config (public) (2 of 2)

- [x] `GET /public/config` getPublicConfig
- [x] `GET /public/config/defaults` getPublicConfigDefaults

#### Config (user) (2 of 2)

- [x] `GET /config` getUserConfig
- [x] `GET /config/defaults` getUserConfigDefaults

#### Download (2 of 2)

- [x] `POST /download/archive` downloadArchive
- [x] `POST /download/info` getDownloadInfo

#### Duplicates (4 of 4)

- [x] `DELETE /duplicates` deleteDuplicates
- [x] `GET /duplicates` getAssetDuplicates
- [x] `POST /duplicates/resolve` resolveDuplicates
- [x] `DELETE /duplicates/{id}` deleteDuplicate

#### Faces (22 of 22)

- [x] `POST /admin/face-repair` runFaceRepair
- [x] `DELETE /admin/face-repair/decline` removeFaceRepairDeclines
- [x] `GET /admin/face-repair/decline` getFaceRepairDeclines
- [x] `POST /admin/face-repair/decline` declineFaceRepair
- [x] `GET /admin/face-repair/faces/{assetFaceId}/preview` getFaceRepairFacePreview
- [x] `GET /admin/face-repair/faces/{assetFaceId}/thumbnail` getFaceRepairFaceThumbnail
- [x] `GET /admin/face-repair/owner/{ownerId}/people` getFaceRepairOwnerPeople
- [x] `POST /admin/face-repair/owner/{ownerId}/people` createFaceRepairOwnerPerson
- [x] `GET /admin/face-repair/person/{personId}` getFaceRepairPersonMetadata
- [x] `GET /admin/face-repair/resolutions` getFaceRepairResolutions
- [x] `POST /admin/face-repair/resolutions/remove` removeFaceRepairResolutions
- [x] `POST /admin/face-repair/resolve` resolveFaces
- [x] `POST /admin/face-repair/scan` triggerScan
- [x] `GET /admin/face-repair/scan/defaults` getFaceRepairScanDefaults
- [x] `GET /admin/face-repair/scan/latest` getLatestScan
- [x] `GET /admin/face-repair/scan/person/{personId}` getFaceRepairPersonFaces
- [x] `POST /admin/face-repair/scan/person/{personId}/cluster-faces` getFaceRepairClusterFaces
- [x] `POST /admin/face-repair/unconfirm` unconfirmFaceRepairFaces
- [x] `GET /faces` getFaces
- [x] `POST /faces` createFace
- [x] `DELETE /faces/{id}` deleteFace
- [x] `PUT /faces/{id}` reassignFacesById

#### Gallery Map (1 of 1)

- [x] `GET /gallery/map/markers` getFilteredMapMarkers

#### Jobs (3 of 3)

- [x] `GET /jobs` getQueuesLegacy, deprecated
- [x] `POST /jobs` createJob
- [x] `PUT /jobs/{name}` runQueueCommandLegacy, deprecated

#### Maintenance (admin) (9 of 9)

- [x] `GET /admin/integrity/report` getIntegrityReport
- [x] `DELETE /admin/integrity/report/{id}` deleteIntegrityReport
- [x] `GET /admin/integrity/report/{id}/file` getIntegrityReportFile
- [x] `GET /admin/integrity/report/{type}/csv` getIntegrityReportCsv
- [x] `GET /admin/integrity/summary` getIntegrityReportSummary
- [x] `POST /admin/maintenance` setMaintenanceMode
- [x] `POST /admin/maintenance/login` maintenanceLogin
- [x] `GET /admin/maintenance/detect-install` detectPriorInstall
- [x] `GET /admin/maintenance/status` getMaintenanceStatus

#### Map (2 of 2)

- [x] `GET /map/markers` getMapMarkers
- [x] `GET /map/reverse-geocode` reverseGeocode

#### Memories (8 of 8)

- [x] `GET /memories` searchMemories
- [x] `POST /memories` createMemory
- [x] `GET /memories/statistics` memoriesStatistics
- [x] `DELETE /memories/{id}` deleteMemory
- [x] `GET /memories/{id}` getMemory
- [x] `PUT /memories/{id}` updateMemory, deprecated
- [x] `DELETE /memories/{id}/assets` removeMemoryAssets
- [x] `PUT /memories/{id}/assets` addMemoryAssets

#### Notifications (6 of 6)

- [x] `DELETE /notifications` deleteNotifications
- [x] `GET /notifications` getNotifications
- [x] `PUT /notifications` updateNotifications
- [x] `DELETE /notifications/{id}` deleteNotification
- [x] `GET /notifications/{id}` getNotification
- [x] `PUT /notifications/{id}` updateNotification

#### Notifications (admin) (3 of 3)

- [x] `POST /admin/notifications` createNotification
- [x] `POST /admin/notifications/templates/{name}` getNotificationTemplateAdmin
- [x] `POST /admin/notifications/test-email` sendTestEmailAdmin

#### Passkeys (8 of 8)

- [x] `GET /passkeys` searchPasskeys
- [x] `POST /passkeys/authentication/finish` finishAuthentication
- [x] `POST /passkeys/authentication/start` startAuthentication
- [x] `POST /passkeys/registration/finish` finishRegistration
- [x] `POST /passkeys/registration/start` startRegistration
- [x] `DELETE /passkeys/{id}` deletePasskey
- [x] `GET /passkeys/{id}` getPasskey
- [x] `PATCH /passkeys/{id}` updatePasskey

#### People (24 of 24)

- [x] `DELETE /people` deletePeople
- [x] `GET /people` getAllPeople
- [x] `POST /people` createPerson
- [x] `PUT /people` updatePeople
- [x] `POST /people/detach-profile` detachScopedPerson
- [x] `GET /people/face-statistics` getPeopleFaceStatistics
- [x] `POST /people/merge` mergePeople
- [x] `POST /people/same-person` mergeScopedPeople
- [x] `GET /people/statistics` getPeopleStatistics
- [x] `DELETE /people/{id}` deletePerson
- [x] `GET /people/{id}` getPerson
- [x] `PUT /people/{id}` updatePerson, deprecated
- [x] `GET /people/{id}/face-suggestions` getPersonFaceSuggestions
- [x] `POST /people/{id}/face-suggestions/{assetFaceId}/confirm` confirmPersonFaceSuggestion
- [x] `POST /people/{id}/face-suggestions/{assetFaceId}/dismiss` dismissPersonFaceSuggestion
- [x] `POST /people/{id}/face-suggestions/{assetFaceId}/ignore` ignorePersonFaceSuggestion
- [x] `POST /people/{id}/face-suggestions/{assetFaceId}/reject` rejectPersonFaceSuggestion
- [x] `GET /people/{id}/faces` getPersonFaces
- [x] `GET /people/{id}/faces/{faceId}/thumbnail` getPersonFaceThumbnail
- [x] `POST /people/{id}/merge` mergePersonLegacy, deprecated
- [x] `PUT /people/{id}/reassign` reassignFaces
- [x] `PUT /people/{id}/representative-face` updateRepresentativeFace
- [x] `GET /people/{id}/statistics` getPersonStatistics
- [x] `GET /people/{id}/thumbnail` getPersonThumbnail

#### Imora only, upstream's people sharing and cluster groups

Gallery keeps these dormant behind its one person per person group index, Imora drops the index and answers them like
Immich 3.4.0-rc.1. Checked on 2 November 2026 by replaying the same reads and writes on a stock Immich 3.4.0-rc.1 and on
Imora running a copy of its database: statuses and bodies match, and the person, share, face, group and cluster rows
come out the same, but for Gallery's own differences: `type` and `species` on people, `faces` in person statistics,
Gallery's order of the people list, identity wide person statistics, and a merge that picks a portrait for a merged
person without one.

- [x] `GET /people/users` getUsersForPeople
- [x] `PUT /people/users` upsertPeopleUsers, `type: everyone` shares all of the caller's people
- [x] `DELETE /people/users` removeUsersFromPeople
- [x] `PUT /people`, `PUT /people/{id}`, `DELETE /people` and `DELETE /people/{id}` with `userId`, and the `sharedById`, `sharedWithId`, `isFavorite` and `isHidden` filters of `GET /people`
- [x] `GET /cluster-groups/requests` getClusterGroupRequests
- [x] `POST /cluster-groups/requests/{id}/accept` acceptClusterGroupRequest
- [x] `DELETE /cluster-groups/requests/{id}` deleteClusterGroupRequest
- [x] `GET /cluster-groups/{id}/requests` getClusterGroupRequestsForGroup
- [x] `PUT /cluster-groups/{id}/requests` createClusterGroupRequest, with its notification
- [x] `GET /cluster-groups/{id}/users` getClusterGroupUsers
- [x] `POST /cluster-groups/{id}/regenerate-people` clusterGroupRegeneratePeople, recognition runs again for that cluster's users only
- [x] `POST /cluster-groups/{id}/leave` leaveClusterGroup

#### Queues (5 of 5)

- [x] `GET /queues` getQueues
- [x] `GET /queues/{name}` getQueue
- [x] `PUT /queues/{name}` updateQueue
- [x] `DELETE /queues/{name}/jobs` emptyQueue
- [x] `GET /queues/{name}/jobs` getQueueJobs

#### Search (13 of 13)

- [x] `GET /search/cities` getAssetsByCity
- [x] `GET /search/explore` getExploreData
- [x] `POST /search/large-assets` searchLargeAssets, deprecated
- [x] `POST /search/metadata` searchAssets
- [x] `GET /search/person` searchPerson
- [x] `GET /search/places` searchPlaces
- [x] `POST /search/random` searchRandom
- [x] `POST /search/smart` searchSmart
- [x] `POST /search/smart/facets` searchSmartFacets
- [x] `POST /search/statistics` searchAssetStatistics
- [x] `GET /search/suggestions` getSearchSuggestions
- [x] `GET /search/suggestions/filters` getFilterSuggestions
- [x] `GET /search/suggestions/tags` getTagSuggestions

#### Server (11 of 11)

- [x] `GET /server/about` getAboutInfo
- [x] `GET /server/config` getServerConfig, deprecated
- [x] `GET /server/features` getServerFeatures, deprecated
- [x] `GET /server/media-types` getSupportedMediaTypes
- [x] `GET /server/ml-health` getMlHealth
- [x] `GET /server/ping` pingServer
- [x] `GET /server/statistics` getServerStatistics
- [x] `GET /server/storage` getStorage
- [x] `GET /server/version` getServerVersion
- [x] `GET /server/version-check` getVersionCheck
- [x] `GET /server/version-history` getVersionHistory

#### Sessions (6 of 6)

- [x] `DELETE /sessions` deleteAllSessions
- [x] `GET /sessions` getSessions
- [x] `POST /sessions` createSession
- [x] `DELETE /sessions/{id}` deleteSession
- [x] `PUT /sessions/{id}` updateSession, deprecated
- [x] `POST /sessions/{id}/lock` lockSession

#### Shared links (9 of 9)

- [x] `GET /shared-links` getAllSharedLinks
- [x] `POST /shared-links` createSharedLink
- [x] `POST /shared-links/login` sharedLinkLogin
- [x] `GET /shared-links/me` getMySharedLink
- [x] `DELETE /shared-links/{id}` removeSharedLink
- [x] `GET /shared-links/{id}` getSharedLinkById
- [x] `PATCH /shared-links/{id}` updateSharedLink
- [x] `DELETE /shared-links/{id}/assets` removeSharedLinkAssets
- [x] `PUT /shared-links/{id}/assets` addSharedLinkAssets

#### Stacks (7 of 7)

- [x] `DELETE /stacks` deleteStacks
- [x] `GET /stacks` searchStacks
- [x] `POST /stacks` createStack
- [x] `DELETE /stacks/{id}` deleteStack
- [x] `GET /stacks/{id}` getStack
- [x] `PUT /stacks/{id}` updateStack, deprecated
- [x] `DELETE /stacks/{id}/assets/{assetId}` removeAssetFromStack

#### Storage Migration (admin) (4 of 4)

- [x] `GET /storage-migration/estimate` getEstimate
- [x] `POST /storage-migration/rollback/{batchId}` rollback
- [x] `POST /storage-migration/start` start
- [x] `GET /storage-migration/status` getStatus

#### Sync (4 of 4)

- [x] `DELETE /sync/ack` deleteSyncAck
- [x] `GET /sync/ack` getSyncAck
- [x] `POST /sync/ack` sendSyncAck
- [x] `POST /sync/stream` getSyncStream

#### System config (4 of 4)

- [x] `GET /system-config` getConfig, deprecated
- [x] `PUT /system-config` updateConfig, deprecated
- [x] `GET /system-config/defaults` getConfigDefaults, deprecated
- [x] `GET /system-config/storage-template-options` getStorageTemplateOptions

#### System metadata (4 of 4)

- [x] `GET /system-metadata/admin-onboarding` getAdminOnboarding
- [x] `POST /system-metadata/admin-onboarding` updateAdminOnboarding
- [x] `GET /system-metadata/reverse-geocoding-state` getReverseGeocodingState
- [x] `GET /system-metadata/version-check-state` getVersionCheckState

#### Timeline (3 of 3)

- [x] `GET /timeline/bucket` getTimeBucket
- [x] `GET /timeline/bucket-covers` getTimeBucketCovers
- [x] `GET /timeline/buckets` getTimeBuckets

#### Trash (3 of 3)

- [x] `POST /trash/empty` emptyTrash
- [x] `POST /trash/restore` restoreTrash
- [x] `POST /trash/restore/assets` restoreAssets

#### Users (13 of 13)

- [x] `GET /users` searchUsers
- [x] `GET /users/me` getMyUser
- [x] `PUT /users/me` updateMyUser, deprecated
- [x] `GET /users/me/calendar-heatmap` getMyCalendarHeatmap
- [x] `DELETE /users/me/onboarding` deleteUserOnboarding
- [x] `GET /users/me/onboarding` getUserOnboarding
- [x] `PUT /users/me/onboarding` setUserOnboarding
- [x] `GET /users/me/preferences` getMyPreferences
- [x] `PUT /users/me/preferences` updateMyPreferences, deprecated
- [x] `DELETE /users/profile-image` deleteProfileImage
- [x] `POST /users/profile-image` createProfileImage
- [x] `GET /users/{id}` getUser
- [x] `GET /users/{id}/profile-image` getProfileImage

#### Users (admin) (12 of 12)

- [x] `GET /admin/users` searchUsersAdmin
- [x] `POST /admin/users` createUserAdmin
- [x] `DELETE /admin/users/{id}` deleteUserAdmin
- [x] `GET /admin/users/{id}` getUserAdmin
- [x] `PUT /admin/users/{id}` updateUserAdmin, deprecated
- [x] `GET /admin/users/{id}/calendar-heatmap` getUserCalendarHeatmapAdmin
- [x] `GET /admin/users/{id}/library-manifest` getLibraryManifest
- [x] `GET /admin/users/{id}/preferences` getUserPreferencesAdmin
- [x] `PUT /admin/users/{id}/preferences` updateUserPreferencesAdmin, deprecated
- [x] `POST /admin/users/{id}/restore` restoreUserAdmin
- [x] `GET /admin/users/{id}/sessions` getUserSessionsAdmin
- [x] `GET /admin/users/{id}/statistics` getUserStatisticsAdmin

# Web app

The sections follow the order of the Gallery inventory.

## 0. Route map

Asset routes accept an optional `/photos/<assetId>` suffix that opens the asset viewer over the page.

### Public and auth
- [x] `/` welcome page on an uninitialized server; redirects to /photos when logged in, /auth/login when initialized, /maintenance in maintenance mode
- [x] `/auth/login` with `?continue=` and `?autoLaunch=0|1`
- [x] `/auth/register` admin registration, only on an uninitialized server
- [x] `/auth/change-password` forced first-login password change
- [x] `/auth/logout` with `?continue=`. Imora: signs out and follows the server redirect, `?continue=` comes back after signing in again; the account menu and a revoked session go through it
- [x] `/auth/onboarding` with `?step=`
- [x] `/auth/pin-prompt` with `?continue=`
- [~] `/maintenance` maintenance mode and restore flow screen. Imora: the maintenance screen, the database restore flow is not planned
- [x] `/link?target=home|unsubscribe|view_asset|activate_license` deep-link redirector. Imora: `activate_license` goes to /photos, licensing is not planned
- [x] `/share/<key>` and `/s/<slug>` public shared link viewers, each with its own error page
- [x] Global error page. Imora: gallery's error page, for missing pages and for anything thrown while rendering

### User area
- [x] `/photos[/<assetId>]` main timeline, with `?at=`, `?city=`, `?country=`, `?q=`, `?sort=` and filter params. Imora: the filter params narrow the timeline with removable chips, `?sort=asc` shows oldest first, `?at=` scrolls to the asset, and `?q=` opens the same smart search on the search page
- [x] `/recently-added` [fork]
- [x] `/explore`
- [x] `/map` with `?spaceId=`, `?q=`, filter params and `#zoom/lat/lng` hash. Imora: gallery's filter params are read into its `?query=<json>`, `?q=` narrows the markers to the smart search when it has a distance cutoff and shows gallery's notice otherwise; `?spaceId=` belongs to shared spaces, not planned
- [x] `/places`
- [x] `/memories` with `?isSaved=`, and `/memories/<id>` viewer. Imora: `?isSaved=true` is carried between the list and the viewer like gallery, the viewer takes the current photo as `?assetId=`
- [x] `/memory` legacy redirect to /memories
- [x] `/people`, `/people/manage`, `/people/<personId>` with `?previousRoute=` and `?action=merge`. Imora: `/people/manage` is the people page in its show and hide mode, `?previousRoute=` sets the back link and `?action=merge` opens the merge picker
- [x] `/albums` and `/albums/<albumId>`
- [x] `/sharing`; `/sharing/sharedlinks` redirects to /shared-links. Imora: shared albums with their owner, "Shared links" and "New album"; partner cards are not planned
- [x] `/shared-links` with `?filter=`, and `/shared-links/<id>/edit`. Imora: All, Albums and Individual shares tabs, the edit page opens the edit dialog over the list
- [x] `/favorites`, `/archive`, `/trash`, `/locked`
- [x] `/search` with `?query=<json>`
- [x] `/utilities`, `/utilities/duplicates` with `?index=`, `/utilities/large-files`, `/utilities/geolocation`; `/utilities/geolocation/photos/<id>` redirects to the asset
- [x] `/user-settings` with `?isOpen=oauth|notifications|sharing|user-purchase-settings|...`. Imora: sections are paths, `?isOpen=` opens the matching section; sharing and purchase settings are not planned and open the account section
- [ ] `/buy` and `/install`

### Admin area
- [x] `/admin` redirects to system settings; `/admin/user-management` redirects to /admin/users; `/admin/jobs-status` redirects to /admin/queues
- [x] `/admin/users`, `/admin/users/new`, `/admin/users/<id>`, `/admin/users/<id>/edit`. Imora: `/new` and `/edit` open the create and edit dialogs over the list and the user's page
- [x] `/admin/queues` and `/admin/queues/<kebab-queue-name>`
- [x] `/admin/system-settings` with `?isOpen=`. Imora: redirects to `/admin/settings/<section>`; every accordion key maps to its section, and backup and external library, which are not planned, open the first one
- [x] `/admin/server-status`
- [x] `/admin/maintenance` and `/admin/maintenance/integrity-report/<type>`
- [x] `/admin/storage-migration` [fork]
- [x] `/admin/face-cleanup`, `/scan`, `/<personId>`, `/people`, `/people/<personId>`, `/resolutions`; `/declined` redirects to /resolutions [fork]. Imora: `/scan` shows the overview, which holds the scan

### Imora only
- [x] `/auth/app`, where Imora's apps sign in through the web login, see the server's app sign in section
- [x] Settings sections are addressable paths (`/user-settings/security`, `/admin/settings/memories` and so on) instead of accordion query params

## 1. App shell

### Root layout and global behavior
- [x] Page title is shown as `<page title> - Noodle Gallery`, with Open Graph description, title and image meta tags for shared pages. Imora titles read `<page> · Imora`; the server injects the same Open Graph tags on /share and /s pages
- [x] PWA manifest link plus light and dark `theme-color` meta tags. Imora: gallery's manifest with the imora name and icons
- [ ] A service worker is registered that installs with skipWaiting, claims clients and handles messages
- [~] Toasts appear at the top, below the navbar. Imora: toasts appear at the bottom
- [x] The websocket connects when the user is authenticated, when the server is restarting, or on the maintenance page, and disconnects otherwise
- [x] Server restarting modal ("This page will refresh momentarily") shows when the server restarts, and the page reloads automatically once it is back
- [x] Redirect into or out of maintenance mode according to the server config
- [x] Deleting the current session remotely (websocket `on_session_delete`) forces a logout
- [x] Notifications refresh live on the websocket `on_notification` event
- [~] The open mobile sidebar overlay closes on every navigation. Imora: it closes when one of its links is followed, not on other navigation
- [ ] Media player (media-chrome) labels are translated into the UI language. Imora: native video controls, no i18n
- [~] The command palette is enabled globally. Imora: a global search palette, no command palette
- [~] Upload panel and download panel are mounted globally. Imora: the upload panel is in the signed in layout and on shared link pages; downloads go straight to the browser with a toast
- [x] A top loading bar appears during route changes after a 100ms delay, so fast loads do not flicker
- [x] The grid page stays in the DOM but is hidden while the asset viewer is open, and the `?at=` param scrolls the grid to an asset. Imora: the viewer covers the grid, which stays mounted; `?at=` works on the library timelines and on album, person, shared link and search pages

### Global keyboard shortcuts
- [ ] Ctrl+Shift+M copies a link to the current page on this instance. [fork] Upstream builds a my.immich.app link instead
- [x] Shift+T toggles light and dark theme
- [~] Ctrl+K on non-Apple platforms, or Cmd+K on Apple, opens the global search modal when the search feature flag is on [fork]. Imora: both combinations work on every platform, no feature flag check
- [x] `/` or Shift+/ opens global search unless focus is in an editable field [fork]
- [~] Ctrl+/ cycles the search mode smart, metadata, description, OCR while search is open [fork]. Imora: Tab and Shift+Tab cycle smart, file name, description and text modes
- [ ] Shift+? opens the keyboard shortcuts modal from timeline and gallery grids
- [ ] Ctrl+K selects the input in the legacy search bar. Imora: no legacy search bar, Ctrl+K opens the palette
- [x] Paste files anywhere (Ctrl+V) to upload them, ignored while typing in inputs

### Keyboard shortcuts modal (every documented entry)
- [ ] The modal has General, Actions and Scope prefixes columns under a logo header. Imora: no shortcuts modal
- [~] General: Left and Right arrows go to the previous or next photo. Imora: works in the viewer, not documented anywhere
- [ ] General: D or d moves a day forward or back
- [ ] General: M or m moves a month forward or back
- [ ] General: Y or y moves a year forward or back
- [ ] General: g opens Navigate to Time
- [ ] General: x selects
- [~] General: Esc goes back, closes or deselects. Imora: closes the viewer and palette, clears the memory selection; the timeline selection has no Esc
- [~] General: Ctrl+k opens global search [fork]. Imora: works, not documented
- [~] General: `/` opens global search [fork]. Imora: works, hinted on the search button
- [ ] General: Ctrl+/ cycles the search mode [fork]. Imora: Tab does this inside the palette
- [ ] General: Ctrl+Shift+k is listed as "Open the search filters", but no handler for it exists in the source
- [~] Actions: f favorites or unfavorites a photo or the timeline selection. Imora: works in the viewer and on the library timelines, not documented
- [~] Actions: i shows or hides info. Imora: works in the viewer, not documented
- [~] Actions: s stacks the selected photos. Imora: works on Photos and Recently added, not documented
- [ ] Actions: l adds to album
- [~] Actions: Shift+l removes the selection from the album. Imora: works on the album page, not documented
- [ ] Actions: p tags people
- [ ] Actions: Shift+a archives or unarchives a photo
- [ ] Actions: Shift+d downloads
- [~] Actions: Space plays or pauses a video. Imora: Space pauses a playing memory; the viewer has no Space shortcut
- [x] Actions: Del trashes or deletes an asset, with a tooltip saying to hold Shift to delete permanently. Imora: Del trashes, or deletes after confirmation when the photo is trashed or locked or the trash is off, Shift+Del always deletes after confirmation
- [ ] Actions: 1 to 5 rate an asset and 0 clears the rating, listed only when the Ratings feature is enabled
- [ ] Scope prefix `@` searches people [fork]. Imora: the palette matches people as you type, without a prefix
- [ ] Scope prefix `/` searches albums and spaces [fork]. Imora: albums are matched without a prefix
- [ ] Scope prefix `>` jumps to pages [fork]
- [ ] The modal can be opened from the user settings header action, the command palette, the global search footer, the duplicates page, and Shift+?

### Welcome, error and link routes
- [x] The welcome page on an uninitialized server shows "Welcome to Noodle Gallery" with a "Getting Started" button that goes to admin registration. Imora: "Welcome to Imora"
- [x] The root route redirects to /photos when logged in, to /login when initialized, or to maintenance mode
- [x] The error page shows the message, HTTP code and stack trace, for a missing page and for anything thrown while rendering
- [x] The error page has a copy-error button that copies message, code and stack to the clipboard
- [~] Error page links: Get Help (Discord), Read Changelog (open-noodle/gallery releases) [fork], Check Logs (docs). Imora: Get help opens its issues and Read changelog its releases, no logs link
- [x] The error page header logo links to /photos
- [x] `/link?target=home` redirects to /photos
- [x] `/link?target=unsubscribe` opens user settings with the Notifications section expanded. Imora: the notifications section
- [x] `/link?target=view_asset&id=` opens that asset

### Drag and drop upload
- [x] Dragging files over the app shows a full-screen "Drop files to upload" overlay with a bouncing logo
- [x] Dropping recursively collects files from dropped folders
- [x] Files dropped on an album page upload into that album
- [x] Files dropped in the locked folder upload as locked assets
- [x] On shared-link pages, dropped files are routed to the shared-link upload flow
- [x] Dragging elements inside the app does not trigger the overlay

### Top navigation bar
- [x] A "Skip to content" accessibility link
- [~] The hamburger main menu button toggles the sidebar overlay, or in rail mode toggles the rail overlay [fork], and is hidden in the expanded layout. Imora: opens the overlay below lg, no rail mode
- [x] The logo links to /photos; it is the inline wordmark in the expanded layout and the icon only otherwise
- [~] From xl width up, a full-width global search trigger field is embedded in the bar [fork]. Imora: a fixed width search button from sm up
- [ ] On searchable pages, a search sort dropdown sits next to the search field and switches to compact below lg [fork]
- [x] Below xl, a magnifier icon button opens search instead of the field. Imora switches to the icon below sm
- [~] Upload button: text button from lg up, icon button below; hidden on admin pages. Imora: shown on admin pages too
- [ ] The theme switcher button appears only when the theme preference is not "System"
- [x] The notifications bell shows a badged icon and an unread count bubble when there are unread items
- [ ] The Cast button appears only when a Google Cast destination is available, and is highlighted while casting
- [~] The avatar button opens the account panel and its tooltip shows name and email. Imora: no tooltip, the name shows beside the avatar from sm up
- [~] Notification and account panels close on outside click or Escape and trap focus. Imora: both are native popovers that close on outside click or Escape, no focus trap
- [ ] The navbar is shorter on small screens (max-md height variable)

### Notifications panel
- [x] Lists unread notifications only, loaded on mount and after login
- [ ] A "Mark all as read" button, disabled when the list is empty, shows a confirmation toast
- [x] Empty state: bell icon with "No notifications"
- [x] Clicking a notification marks it as read and removes it from the list
- [x] AlbumInvite and AlbumUpdate notifications navigate to the album named in their data
- [ ] ClusterGroupRequest notifications open user settings with the Sharing section expanded
- [x] Per-type icons: BackupFailed, JobFailed, SystemMessage, Custom, AlbumInvite, AlbumUpdate
- [x] Icon color follows the level: error, warning, info or success
- [x] Each item shows title, optional description, relative time with the exact date as a tooltip, and an unread dot
- [ ] The list animates as items are removed

### Account menu panel
- [x] Shows a large avatar, name and email
- [~] A pencil button on the avatar opens the avatar color picker. Imora: the color picker is on the account settings page
- [x] "Account Settings" links to /user-settings
- [~] "Administration" links to system settings, admin only, and is marked current on /admin pages. Imora: links to /admin/users, not marked current
- [x] "Sign Out" goes to /auth/logout
- [ ] The "Support & Feedback" link opens the help modal
- [ ] The panel traps focus

### Help, about and version modals
- [ ] Help and feedback modal links to fork docs, source and the issue tracker on open-noodle/gallery [fork]
- [ ] Help modal shows third-party packager links (docs, source, support, bugs) when the server reports them, with a warning to report there first
- [ ] Help modal has an upstream section linking to Immich GitHub, docs and Discord [fork]
- [ ] Server about modal lists Noodle Gallery, ExifTool, Node.js, Libvips, ImageMagick and FFmpeg versions. Imora: `GET /server/about` exists, no UI
- [ ] Server about modal shows repository, source ref@commit, build and build image links when available. Imora: API exists, no UI
- [ ] Server about modal shows the last 5 version history entries with localized dates
- [ ] Server about modal warns when running a development build from `main`
- [x] New version announcement modal, for admins only; skipped for patch and prepatch releases; shown once per version, remembered in localStorage
- [x] The announcement links to the fork's latest release notes and shows server version against latest version [fork]

### Sidebar (user)
- [x] Photos entry
- [~] Explore entry, shown only when the search feature flag is on. Imora: always shown, no feature flag check
- [x] Map entry, shown only when the map feature flag is on
- [x] Memories entry, when memories are enabled and set to show in the sidebar
- [x] People entry, when people is enabled and set to show in the sidebar
- [x] Shared links entry, when shared links are enabled and set to show in the sidebar
- [x] Sharing entry
- [~] "Library" group heading, drawn as a divider line in rail mode [fork]. Imora: the heading exists, no rail mode
- [x] Favorites entry
- [x] Albums entry with a collapsible recent albums subtree
- [x] Recently added entry, when enabled in the sidebar [fork]
- [x] Utilities entry
- [x] Archive entry
- [x] Locked folder entry
- [x] Trash entry, shown only when the trash feature flag is on
- [~] The active entry is highlighted with a filled icon variant. Imora: highlighted, same outline icon
- [~] The subtree expand chevron is hidden on small screens and in rail mode; expanded state is persisted. Imora: state persisted in localStorage, the chevron always shows
- [~] Recent albums: the 3 most recently updated albums with a thumbnail and name. Imora: names only, no thumbnail

### Sidebar layouts (rail, expanded, overlay) [fork]
- [ ] Sidebar mode setting: Automatic, Always expanded or Always compact, persisted in localStorage [fork]
- [ ] Automatic mode is expanded at 1279px and wider and a rail between 850 and 1279px [fork]. Imora: fixed sidebar from 1024px up, overlay below
- [~] Below 850px the sidebar is a hidden overlay opened by the hamburger, with focus trap, and closes on outside click, Escape or navigation. Imora: overlay below 1024px, closes on backdrop click or a followed link; no focus trap, no Escape
- [ ] The rail shows icons only with tooltips and expands over the content on hover or keyboard focus without reflowing it [fork]
- [ ] In rail mode the hamburger pins the rail open as an overlay [fork]
- [ ] Recent album and space rows collapse to thumbnails in the rail [fork]
- [ ] The rail replaces the storage meter with a cloud icon whose tooltip shows usage [fork]
- [ ] The scrollbar is hidden while the rail is collapsed; transitions respect reduced motion [fork]

### Sidebar bottom info
- [~] Storage meter showing used of available, using the user quota when one is set and server disk otherwise. Imora: a meter against the quota; without a quota only the used size, no server disk (`GET /server/storage` is missing)
- [~] The storage meter turns warning color at 80% and danger at 95%. Imora: danger color above 90%, no warning step
- [ ] "Support Noodle Gallery" button for accounts older than 14 days opens the fork Discord [fork]
- [ ] Hovering the support button opens a "Support the project" panel with a Join Discord button [fork]
- [ ] The support panel has "Never show again" and "Remind me in 30 days" buttons, stored in user preferences
- [x] Server status shows a green online dot or a red offline dot
- [~] The server version label opens the server about modal. Imora: the version is shown, not clickable
- [ ] Shows a warning icon and the source ref instead of the version when running a `main` build of the fork [fork]
- [x] Admins see a "New update!" card linking to the fork GitHub release when an update is available [fork]. Imora shows it as an inline "vX available" link in place of the version

### Page layouts
- [~] User page header with title, optional description and trailing slot, and custom buttons. Imora: each page draws its own title and description, no shared layout
- [~] Header actions show as ghost buttons from md up and collapse into a "..." context menu on mobile. Imora: action labels hide on small screens and leave icon buttons, no overflow menu
- [~] Pages can hide the navbar and float a control bar instead. Imora: the album page floats its controls, the navbar always stays
- [x] Auth page layout: centered card with the giant logo, blurred logo backdrop and title. Imora uses a soft radial glow as the backdrop
- [~] Admin layout sidebar: Users, External Libraries, Queues, Face cleanup [fork], Settings, Maintenance, Storage Migration [fork], Server stats, plus the bottom info. Imora: Users, Job queues, Server stats, Storage migration, Face cleanup, Maintenance and System settings in an Administration group of the main sidebar

### Mobile specific UI
- [ ] Open-in-app banner on iOS or Android (iPadOS detected too) for signed-in users on a cold entry, deep-linking via `noodle-gallery://` [fork]
- [ ] The banner supports asset, album, person, memory and space routes; "Open" launches the app and "Don't have the app?" links to App Store or /install [fork]
- [ ] The banner can be dismissed for 30 days, uses a dark style in the asset viewer, and hides after in-app navigation [fork]
- [ ] /install page shows the mobile app download options [fork]
- [~] Swipe left or right navigates between assets in the photo viewer, except when zoomed or the OCR overlay is on. Imora: blocked only while zoomed, not by the OCR overlay
- [x] Coarse pointer devices get a wider scrubber and a date label shown while scrolling
- [~] Below md the timeline uses smaller rows (100px) and headers, plus a mobile grouping control. Imora: 112px rows and smaller headers below 640px, no grouping control
- [ ] Hover-only affordances are adapted on touch devices
- [x] The map page has a mobile filter sheet below 640px. Imora: the same sheet at every width

### Theme and i18n
- [x] Light, dark and system theme preference through @immich/ui themeManager. Imora: kept in the browser, like gallery
- [ ] Command palette commands: toggle theme, set system theme, toggle screencast mode (key and mouse indicators), copy page link
- [ ] The language list is built from every i18n JSON file with native names, sorted by code, plus "Development (keys only)". Imora: English only
- [ ] The fork hand-maintains 9 locales: de, es, fr, it, nl, pl, ru, zh_Hans, zh_Hant [fork]
- [ ] The default language is picked from browser languages, with zh aliases (zh-CN, zh-TW and so on)
- [ ] RTL languages switch the document direction, and onboarding arrows flip
- [ ] A list of about 130 regional locales is available for date and number formatting. Imora: dates and numbers follow the browser locale, no choice

### Mobile app download modals
- [ ] App download modal links to GitHub releases, Google Play (de.opennoodle.gallery) and the App Store [fork]

### Calendar heatmap
- [~] GitHub-style calendar heatmap with locale-aware first day of week and weekday labels. Imora: on the admin user page, weeks start on sunday whatever the locale
- [x] Five intensity levels scaled to the maximum count, with a less-to-more legend and a total label
- [x] Each cell tooltip shows the date and count

### Imora only
- [x] The Explore sidebar entry expands into People, Places, Memories and Recently added, so those pages stay one click away when their own entries are hidden
- [x] "You" and "Administration" sidebar groups list every user settings section and, for admins, Users and each system settings section
- [x] The account menu has a Shared links entry
- [x] The restart overlay says "Entering maintenance" instead of "Server restarting" when the restart is into maintenance mode

## 2. Auth

### Login
- [x] Email and password login form
- [~] The admin-configured login page message is shown as HTML at the top. Imora: shown as plain text, with a default line when none is set
- [x] Inline error alert on bad credentials
- [x] OAuth button with configurable text; secondary style when password login is also on
- [x] OAuth callback handling with an error alert on failure
- [x] OAuth auto-launch when enabled server-side, overridable with `?autoLaunch=0` or `1`
- [~] Passkey button with `@simplewebauthn/browser`, secondary style when password login is also on, shown when the
  public config enables passkeys and the browser supports them. Imora: the browser WebAuthn api directly, "Sign in with
  a passkey"
- [x] "Login has been disabled" warning when no method is on
- [x] After login: onboarding if needed, forced password change for a first login, else the `continue` URL
- [x] Already signed-in users are redirected; an uninitialized server redirects to register
- [x] Unauthenticated access to protected pages redirects to login with a `continue` param

### Register, password change, logout
- [x] Admin registration: admin email, password, confirm password and name, with a mismatch error
- [x] Registration is only available while the server is uninitialized
- [x] Forced password change page greets the user and asks for a new password plus confirmation, then logs out
- [~] Logout page shows a spinner, logs out, and follows the server redirect URI, which covers OAuth logout. Imora: the account menu signs out and follows the redirect URI (OAuth logout included), no logout page or spinner

### PIN prompt
- [x] Enter a 6-digit PIN to unlock the session, with a lock icon that turns red on a wrong PIN
- [x] Unlock animation, then redirect to `continue` (default: locked folder)
- [x] Users without a PIN are asked to create one inline
- [x] Cancel button returns to /photos

### Onboarding
- [x] Multi-step flow with a progress bar, previous and next buttons named after the adjacent steps, and Done at the end
- [x] Steps are addressable via `?step=`
- [x] Server-role steps run only for an admin on a server that is not yet onboarded
- [x] Hello step: a welcome with the user's name and a server or user description
- [x] Theme step: large Light and Dark choice buttons
- [ ] Language step: language combobox. Imora: left out, it is English only
- [x] Server privacy step (admin): toggles for map and for the new version check
- [ ] User privacy step: Google Cast toggle, saved on leave. Imora: left out, it has no Google Cast
- [x] Storage template step (admin): minified storage template editor, saved on close
- [~] Mobile app step: "App stores" and "Obtainium configurator" buttons. Imora: app stores only, no Obtainium configurator
- [x] Finishing marks the admin and user as onboarded, then goes to /photos
- [x] Backup step (admin): 3-2-1 backup explanation with links

### Imora only
- [x] A failed OAuth callback clears the used code from the address bar and turns auto launch off for the retry
- [x] `continue` survives the OAuth round trip, kept in the tab's session storage
- [x] The app sign in page confirms the account with Continue and Cancel, and offers another account through logout

## 3. User settings

### Page structure
- [~] Settings page of collapsible accordion sections, with a keyboard shortcuts header action. Imora: separate pages per section (Account, Password and PIN, Devices, API keys, Preferences) with sidebar and tab navigation; no shortcuts action
- [~] Sections can be deep-linked open via `?isOpen=` (for example oauth, notifications, sharing, purchase). Imora: deep links are paths such as `/user-settings/security`

### App settings
- [x] "Theme selection" toggle: follow the system theme or pin the current one. Imora: a select in Preferences
- [ ] Language combobox, which reloads data
- [ ] "Use browser locale" toggle
- [ ] Custom locale combobox with a live date and time preview, shown when the browser locale is off
- [ ] Sidebar mode selector: Automatic, Always expanded, Always compact [fork]
- [ ] "Display original photos" toggle
- [ ] "Crop faces from photo" toggle
- [ ] "Play video on hover" toggle
- [ ] Video autoplay toggle
- [ ] Loop videos toggle
- [ ] "Play original video" toggle
- [ ] Permanent deletion warning toggle

### Account and avatar
- [ ] User ID shown read-only
- [x] Edit email and name, then save
- [x] Storage label shown read-only
- [~] Avatar color picker grid; picking a color removes any profile picture. Imora: the grid is on the account page and keeps the picture, which has its own "Remove photo" button
- [ ] Set profile picture from an asset in the cropper modal (pan and zoom); images with transparency are rejected. Imora: the account page uploads a picture from the computer, there is no cropper

### Usage statistics
- [~] Photos, videos and total counts for Timeline, Favorites, Archive and Trash. Imora: one line with photo and video totals for the timeline and archive together
- [ ] Owned and shared album counts. Imora: API exists, no UI
- [ ] Uploads calendar heatmap, lg and wider only
- [ ] Assets-taken calendar heatmap, lg and wider only

### API keys
- [~] Table of name, permissions (JSON in the tooltip), created date and actions. Imora: list with name, created date and "full access" or a permission count
- [~] New API key modal with name (default "API Key") and a permissions picker. Imora: name only (default "API key"), keys always get `all`
- [x] The secret is shown once in a modal with Copy to clipboard and Done
- [~] Edit key: rename and change permissions. Imora: rename only
- [ ] Rotate key after confirmation, which shows the new secret. Imora: API exists, no UI
- [x] Delete key after confirmation
- [~] Warnings on an empty name or no permissions. Imora: an empty name silently falls back to "API key", permissions cannot be empty
- [ ] Permissions picker: select all, a search filter with a clear button, and per-group select all
- [ ] Individual permission checkboxes in a responsive grid; selecting everything is saved as `all`

### Passkeys
- [~] Passkeys accordion when the server enables them, a table of name, created, last used and actions. Imora: a list
  in the Password and PIN page
- [x] New passkey, hidden without WebAuthn support, then the name modal
- [x] Edit the name, an empty name clears it
- [x] Delete after confirmation, with a "Removed passkey" toast

### Authorized devices
- [x] Current device card
- [~] Other devices listed with a log-out trash button after confirmation. Imora: a Sign out button without confirmation
- [~] "Log out all devices" after confirmation. Imora: "Sign out of all other devices" without confirmation
- [~] Device card shows an OS icon (Android, Apple, Safari, Windows, Linux, Ubuntu, Chrome, Google Cast), OS, type and app version. Imora: a desktop or phone icon, then type, OS and app version
- [~] Device card shows last seen as relative and absolute time. Imora: relative time only

### Download settings
- [~] Archive size limit in GiB. Imora: a menu of 1, 2, 4, 8, 16 and 32 GB, other stored values kept
- [ ] "Include embedded motion videos" toggle

### Feature settings
- [x] Albums: default asset sort order, oldest or newest first
- [x] Memories: enable, show in sidebar, and duration in seconds
- [~] Memories: per-type toggles for types the server offers (on this day, this month, birthdays, favorite moments, place, people together, person throwback, recent trips, season recap, themes, trip anniversaries, video moments) [fork]. Imora: a fixed list of all twelve types, not filtered by what the server offers
- [~] People: enable, show in sidebar, and minimum faces [fork]. Imora: sidebar and minimum faces, no enable toggle
- [ ] Ratings: enable
- [~] Shared links: enable, plus show in sidebar. Imora: sidebar toggle only
- [ ] Cast: Google Cast toggle
- [x] Recently added: show in sidebar [fork]

### Notifications
- [x] Master email notifications toggle
- [x] "Album added" email toggle, disabled when the master toggle is off
- [x] "Album updated" email toggle, disabled when the master toggle is off

### OAuth, password, PIN
- [x] OAuth section appears only when OAuth is enabled; it handles the link callback on return
- [x] "Link to OAuth" or "Unlink OAuth" button
- [ ] "Manage OAuth account" button when the server sets an account management URL
- [~] Password change: current, new and confirm fields plus an optional "log out all devices" toggle; Save stays disabled until the fields match. Imora: same fields and toggle, a mismatch is reported in a toast on save
- [~] PIN setup: new PIN and confirm PIN (6 digits), with Clear and Create. Imora: one PIN field, no confirmation or Clear
- [~] PIN change: current, new and confirm PIN, with Clear and Save. Imora: current and new PIN only, no confirmation or Clear
- [~] "Forgot PIN?" opens a reset modal, protected by password when password login is on and explanation only otherwise. Imora: "Remove PIN code" needs the current PIN, no password based reset

### Client-side preferences (localStorage)
- [~] Browser-persisted keys: locale, lang, map settings, video volume and mute, album, people and places view settings. Imora: only the map settings, under the same key
- [~] Browser-persisted flags: delete confirmation, load originals, hover play, loop, autoplay, crop faces, recent albums and spaces open state. Imora: only the open state of sidebar subtrees, recent albums included
- [~] Browser-persisted viewer state: asset detail panel open, show asset path, show album asset owners, memories viewer settings (upcoming, favorites only). Imora: detail panel open state and the memories upcoming and favorites switches, no asset path or album owner toggles

### Imora only
- [x] Each settings section has its own URL and shows up as a subtree of the Settings sidebar entry
- [x] The password card tells accounts without a password that they sign in through their identity provider
- [x] The search palette remembers its mode and the last six searches in the browser

## 4. Timeline and timeline-style pages

### Timeline core (grid, layout, loading)
- [x] Virtualized timeline: only months in or near the viewport are rendered, the rest are absolutely positioned placeholders
- [x] Unloaded months show an animated skeleton with the month title
- [~] Justified row layout per day, with 235px row height and 48px headers on desktop, 100px and 32px on mobile. Imora: justified per day, but rows are 220px (180px under 1100px wide, 112px on phones) with 40px or 34px day headers and separate 76px or 56px month headers
- [x] Assets are grouped into day sections inside month buckets
- [~] Day titles are relative: "Today", "Yesterday", the weekday name within the last week, a short date this year, a medium date with weekday for older days. Imora: "Today" and "Yesterday", then a short date with weekday (plus the year for other years), no weekday-only titles within the last week
- [ ] Hovering a day title shows the full date as a tooltip
- [~] Month titles are formatted "short month + year" in the user's locale. Imora: long month name plus year, in the browser locale
- [ ] Assets animate with flip and scale when added or removed, and the animation is suspended while navigating or changing grouping
- [x] Top section slot for page content such as the memories strip, a retention notice or an empty state. Imora: `header`, `heading` and `empty` props, used by album, person, recently added, archive and favorites
- [~] Deep link `?at=<assetId>` scrolls to that asset and focuses it. Imora: scrolls to the asset and flashes its tile on the library timelines and on album, person, shared link and search pages, without giving it focus
- [~] Scroll position is restored after closing the asset viewer, and the returned-to asset gets focus. Imora: the grid stays mounted under the viewer and scrolls the last shown asset into view, but nothing gets focus
- [x] Opening an asset in the viewer preloads that asset's month in the timeline
- [x] Live updates over websocket: uploaded, trashed, updated and deleted assets are applied without a reload. Imora: batched every 2.5s; upload and update events only come from Gallery's workers through the shared redis cluster
- [x] Live-inserted assets are skipped on scoped timelines (album, person, space) and on other users' timelines
- [x] Unarchive and asset-update events are reflected in the timeline right away

### Grouping and zoom levels [fork]
- [ ] Years / Months / All pill control switches timeline grouping [fork]
- [ ] Left and right arrow keys cycle the grouping pill modes [fork]
- [ ] Years and Months views render large representative cover cards per bucket with title, thumbhash placeholder and photo count badge [fork]. Imora: `/timeline/bucket-covers` API exists, no UI
- [ ] Cover images for cards are lazy-requested only for buckets near the viewport [fork]
- [ ] Clicking a year card zooms into Months anchored on that year, and clicking a month card zooms into All anchored on that month [fork]
- [ ] Switching grouping keeps the top visible date as the scroll anchor [fork]
- [ ] Card activation and the grouping control are disabled while a selection is active [fork]
- [ ] On mobile, a floating grouping control sits at the bottom, hidden during selection or when viewing an asset [fork]
- [ ] Route grouping bar on Archive, Favorites, Trash, Locked, Partners, Tags and the map panel, hidden when empty or while selecting [fork]
- [ ] Route grouping bar shows temporal filter chips and an "Add all N to..." button where supported [fork]

### Scrubber
- [x] Vertical scrubber on the right: 60px on desktop, 20px on touch devices where it only appears while scrolling
- [x] Year labels are placed at year boundaries with a minimum spacing, plus month dots
- [x] Hovering shows a floating month/year label that follows the cursor
- [x] Click and drag scrubs the timeline, and the hit area expands to full width while dragging
- [x] Touch drag scrubbing uses a pill handle with a date bubble on mobile
- [x] A position indicator line shows the current scroll month, with a label while scrolling
- [x] Hovering the lead-in or lead-out padding labels the first or last month
- [ ] Keyboard on the focused scrubber: ArrowUp/ArrowDown jump to the previous or next month. Imora: the scrubber is focusable but handles no keys
- [ ] Other scrubber keys scroll by 50px, or 500px with Shift, and Tab moves focus out properly
- [x] ARIA scrollbar role with value text

### Thumbnails
- [x] Thumbhash blur placeholder until the image loads, with fade-out
- [ ] Broken image fallback when the thumbnail fails to load
- [~] Video thumbnails show the duration (m:ss, mm:ss or h:mm:ss) and count down while playing. Imora: static duration badge in the same formats, no playback so no countdown
- [ ] Videos autoplay muted on hover when the "play video thumbnail on hover" preference is on; otherwise they play only while hovering the play icon
- [ ] Video playback shows a loading spinner and an error icon on failure
- [~] Motion (live) photos get a motion play/pause icon and play their video on hover. Imora: static live photo badge, no hover playback
- [ ] Animated images (GIF) show a GIF badge and play the original on hover
- [ ] 360 panorama badge on equirectangular images
- [~] Favorite heart badge, hidden on shared links. Imora: the heart is not hidden on shared link pages, where the server flags the link owner's favorites
- [ ] Archive badge where enabled, for example in the map panel
- [x] Stack badge with the asset count on stacked assets
- [ ] Owner name overlay on album timelines with multiple users
- [ ] Hover gradient overlay on images
- [~] Select checkbox appears on hover, when selected, or as a range candidate. Imora: on hover, when selected and on every tile while a selection is active, no range candidates
- [x] Selected thumbnails shrink to 85% with rounded corners
- [ ] Disabled state: an asset already in the album shows a greyed checkbox and cannot be selected. Imora: the album "Add photos" timeline lets you pick assets already in the album
- [ ] Shift-range candidates get a translucent primary overlay. Imora: no range selection
- [ ] Focus ring outline on keyboard focus. Imora: tiles are not focusable, only their checkbox
- [ ] Ctrl or Cmd click opens the asset in a new tab
- [ ] A real link href is exposed on hover for middle-click and copy link
- [ ] During selection, a "Preview asset" magnifier button on hover opens the viewer without toggling selection
- [ ] Dimmed thumbnail support, used by other surfaces

### Multi-select
- [x] Click the checkbox to select, and click any thumbnail while a selection is active to toggle it
- [ ] Long press for 350ms on touch selects an asset; moving 10px or scrolling cancels it
- [ ] Shift + hover previews the range from the last selected asset, and Shift + click selects or deselects the whole range across months, loading unloaded months
- [ ] Text selection is suppressed while shift-selecting
- [ ] Day header circle checkbox, shown on hover, selects or deselects the whole day
- [ ] Day checkbox auto-checks when all of its assets are selected individually
- [ ] Select all loads every month and can be cancelled; it toggles to "Unselect all"
- [~] Selection bar replaces the navbar, showing "N selected" (just N on small screens) and a close X to clear. Imora: a floating pill under the header with a close X and "N selected" on every screen size
- [x] Selection clears on app navigation
- [ ] Single-select mode hides the day checkboxes, used by pickers. Imora: no day checkboxes and no single-select mode
- [x] No drag-rectangle (marquee) selection exists
- [~] GalleryViewer supports the same click, shift-range and select-all selection over a flat list. Imora: the search results grid supports click selection only

### Keyboard shortcuts on timelines
- [ ] `Shift+?` opens the shortcuts modal. Imora: timelines have no keyboard shortcuts
- [ ] `Ctrl+A` selects all
- [ ] `ArrowRight` / `ArrowLeft` focus the next (earlier) or previous (later) asset
- [ ] `D` / `Shift+D` jump focus to the earlier or later day; `Shift+D` only works when nothing is selected
- [ ] `M` / `Shift+M` jump to the earlier or later month
- [ ] `Y` / `Shift+Y` jump to the earlier or later year
- [ ] `G` opens the Navigate to date/time modal
- [ ] `Escape` clears the selection
- [ ] `Delete` with a selection trashes it, or permanently deletes if any selected asset is already trashed or trash is disabled
- [ ] `Shift+Delete` with a selection permanently deletes, with confirmation
- [ ] `Ctrl+D` with a selection deselects all
- [x] `S` with a selection stacks the selected assets
- [ ] `Shift+A` with a selection toggles archive
- [ ] `Shift+D` downloads the selection whenever the Download action is mounted
- [ ] `L` opens "Add to album or space"
- [ ] `Delete` removes assets from a shared link on shared link selection bars
- [ ] On a focused thumbnail: `Enter` opens it, `x` toggles selection, and `Escape` moves focus out of the grid
- [ ] Shortcuts are disabled while search is open, the viewer is open or a modal is open
- [ ] GalleryViewer has its own set: `Shift+?`, `Ctrl+A`, the arrow keys, `Escape`, `Ctrl+D`, `Delete`, `Shift+Delete` and `Shift+A`

### Navigate to date
- [ ] Modal with a datetime-local input; confirm jumps to and focuses the closest asset to that date

### Selection bar actions (per-action behavior)
- [~] Share: creates a shared link from the owned subset, and the modal reports how many were excluded. Imora: creates the link from every selected asset, no owned filtering or excluded count
- [ ] Share: warns with a toast when none of the selected assets are owned
- [~] Add to album or space opens the collection picker. Imora: opens an album picker, no spaces
- [ ] Favorite / Unfavorite applies to owned assets only, with a count toast; the label flips when all are favorites
- [~] Download: a single asset downloads the file directly (edited version). Imora: a single asset is still downloaded as a zip
- [x] Download: multiple assets download as a zip archive
- [ ] Archive / Unarchive applies to owned assets only; archiving shows an Undo toast. Imora: archive only from the viewer
- [x] Move to locked folder, and Move out of locked folder, with a confirmation dialog
- [x] Stack: needs 2 or more selected; the toast has a "View stack" button
- [x] Unstack: needs exactly 1 selected asset that is a stack
- [ ] Link motion video: needs exactly 1 image + 1 video, all owned
- [ ] Unlink motion video: needs 1 selected live photo
- [ ] Rotate right, rotate left and rotate 180 in bulk on owned images through non-destructive edits, with a success/failed count toast
- [ ] Change date: set an absolute datetime or shift by a relative offset, plus a timezone combobox. Imora: date editing only for one asset in the viewer's details panel
- [ ] Change date: when exactly 1 asset is selected, the modal starts from its current date
- [ ] Change description: bulk-sets the description on owned assets. Imora: description editing only in the viewer
- [x] Change location: pick a point on the map and bulk-set lat/lng on owned assets
- [ ] Metadata actions skip assets you do not own and warn with a count
- [x] Delete (move to trash) shows an Undo toast for 5s
- [~] Permanently delete when trash is disabled or forced, with a confirm modal that has a "Do not show again" checkbox. Imora: a confirmation, no "Do not show again"
- [~] Remove from album: confirmation, then reports partial success or failure per asset. Imora: removes at once with no confirmation and no per-asset report
- [~] Set as album cover, or set as space cover [fork], when exactly 1 asset is selected and you can edit. Imora: album cover only
- [ ] Admin job menu items on owned selections: refresh thumbnails, refresh metadata, refresh encoded videos (videos only). Imora: needs background jobs, intentionally left out
- [ ] Refresh faces job action is available through the command palette. Imora: needs background jobs, intentionally left out
- [ ] Capability rules: favorite, metadata, tag and delete need an all-owned selection; share needs at least one owned asset. Imora: no ownership rules, the few selection actions are offered for any selection
- [ ] Bulk selection actions are registered in the command palette, including add to album, add to space, add to current space, favorite, archive and delete [fork]. Imora: its palette is search only
- [x] Set stack primary and remove-from-stack are only available in the asset viewer opened from the timeline
- [x] There is no "assign person" selection action; PeoplePickerModal exists but no route in this area uses it. Imora: none on timelines either, its person page can move selected photos to another person

### Add to album or space picker [fork]
- [~] One searchable list of albums and writable spaces, with the 3 most recent at the top. Imora: searchable list of owned albums and albums shared with you as editor, no spaces and no recent section
- [~] Create a new album or a new space inline from the search text. Imora: new album only
- [ ] Keyboard: arrows to move, Enter to pick, Ctrl to toggle multi-select, then an "Add to N collections" button
- [~] Legacy album-only picker with the same recent/search/multi-select behavior, used by the workflow album picker. Imora: its only picker is album only with search, no recents or multi-select, and there are no workflows

### Timeline filter panel [fork]
- [ ] Collapsible left panel; its collapsed state is persisted, and a header filter button reopens it. Imora: no filter panel on timelines, the search page has a modal filter sheet instead
- [ ] The filter button shows a dot when any filter is active
- [ ] Sections menu to show or hide individual sections, with "Show all"; a dot marks sections holding filters; stored per surface
- [ ] Each section expands and collapses, and that state is persisted
- [~] Sections that can never apply are hidden; sections narrowed to nothing are greyed with "(0)". Imora: on the search sheet, empty people, rating and tag sections are hidden and lists are narrowed by the other filters, nothing is greyed
- [ ] Refetch indicator and debounced suggestion refresh: 50ms, or 200ms for date changes
- [ ] Timeline filter: year grid with volume bars
- [ ] Timeline filter: drill into a month grid with volume bars and an "All" breadcrumb
- [~] Timeline filter: custom From/To date inputs (YYYY-MM-DD) with validation errors. Imora: From/To date inputs on the search sheet, no validation messages
- [~] People filter: multi-select with search, avatars (initials fallback), top 5 plus "Show more". Imora: multi-select avatar grid on the search sheet, no search, initials or "Show more"
- [ ] People filter: stale selections are kept, and a "Name people to use this filter" hint appears
- [~] Location filter: country radio list; selecting expands its cities, loaded lazily and scoped to the other filters. Imora: country and city selects on the search sheet, cities fetched per country with the other filters
- [ ] Location filter: search across countries and cities, 10 shown plus "Show more", state row for URL-supplied states
- [~] Camera filter: makes list; selecting a make expands its models, loaded lazily. Imora: make and model selects on the search sheet
- [~] Tags filter: multi-select with search, 10 shown plus "Show more", tooltip on long names. Imora: tag pill toggles on the search sheet, no search, "Show more" or tooltip
- [~] Rating filter: 1 to 5 stars; clicking the selected star clears it. Imora: same, on the search sheet only
- [~] Media type filter: All / Photos / Videos. Imora: same, on the search sheet only
- [~] Favorites filter: All / Favorites. Imora: "Only favorites" toggle on the search sheet
- [~] Albums filter: All / Has album / Has no album. Imora: "In an album" and "Not in any album" toggles on the search sheet
- [~] Text filter: description, file name and OCR text fields, debounced 250ms, max 200 characters. Imora: description, file name and text modes in the search palette, not panel fields
- [~] Active filter chip bar with a result count, removable chips and "Clear all". Imora: the search page header has the count and removable chips, "Clear filters" sits in the sheet footer
- [~] Chip types: person, location, camera, lens, tag, rating, media type, favorites or not favorite, album or no album, has album, description, filename, OCR, date range or year/month, album, owner. Imora: all but year/month, not favorite and owner chips, plus similar photos and archive chips
- [~] Album and owner chips resolve names from ids, so no raw UUIDs are shown. Imora: album, person and tag names are resolved, there are no owner chips
- [~] Every filter round-trips through URL params, so filtered views are shareable and back/forward works. Imora: on the search page only
- [ ] "Add all N results to..." sends every match to an album or space
- [ ] The same button exists on Archive and Favorites without active filters
- [ ] Toolbar "search this surface" button opens global search, desktop only
- [ ] The panel is hidden when the timeline has no assets at all

### Photos page
- [~] Personal timeline including partner and shared-space assets, with a Favorites filter narrowing to own assets. Imora: partner assets are included, a user in a shared space gets a 500 instead, and there is no favorites filter
- [ ] Memories carousel at the top when memories are enabled and no filter is active. Imora: memories are on Explore and the memories page
- [ ] Smart search query mode (`?q=`): results replace the timeline, with a clearable query chip [fork]. Imora: smart search lives on the search page
- [ ] In query mode, filter facets come from the smart search
- [ ] Sort order from the URL (newest, oldest, relevance)
- [x] Empty state "Click to upload your first photo" opens the file picker
- [~] Selection bar: share, select all, add to album or space, then for all-owned selections favorite plus the full menu. Imora: add to album, share and download only
- [~] Full menu: download, stack/unstack, link/unlink, rotate, date, description, location, archive, tag, delete, locked folder, jobs. Imora: download, stack and un-stack, location, move to locked folder and delete
- [~] With non-owned assets in the selection, only a top-level Download is offered. Imora: the same three actions are offered whatever the ownership

### Recently added page [fork]
- [x] Timeline ordered and day-grouped by upload date, own plus partner assets only, with no shared-space assets
- [~] Item count in the header, hidden when empty and unfiltered. Imora: shows "0 items" when empty
- [ ] Full filter panel and smart search query mode like Photos; the date picker uses taken dates
- [~] Selection bar like Photos without rotate. Imora: add to album, share, download, stack and un-stack, location, lock and delete

### Archive page
- [~] Timeline of archived assets, with the empty state "Archive photos and videos to hide them from your Photos view". Imora: generic "No photos yet." empty state under a heading about archived photos
- [~] Selection bar: Unarchive, share, select all, add to album or space, favorite. Imora: share and add to album only, no unarchive, select all or favorite
- [~] Selection menu: download, rotate, move to locked folder, delete. Imora: download and move to locked folder
- [x] Unarchiving from the viewer removes the asset from the list

### Favorites page
- [~] Timeline of favorites with stacks, and a favorites empty state. Imora: generic "No photos yet." empty state
- [ ] Unfavorite removes assets from the view. Imora: unfavoriting in the viewer leaves the photo in the grid until reload
- [~] Selection menu: download, rotate, date, description, location, archive, tag, locked folder, delete with undo. Imora: download, location, move to locked folder and delete, next to share and add to album

### Trash page
- [x] Only available when trash is enabled; otherwise it redirects to Photos
- [x] Retention notice "Trashed items will be permanently deleted after N days"
- [x] Header actions: Empty trash and Restore all, each with a confirmation dialog and a count toast
- [~] Selection bar: select all, permanently delete, restore selected with a count toast. Imora: restore and permanent delete, no select all
- [~] Empty state "Trashed photos and videos will show up here." with an illustration. Imora: the text with an icon

### Locked folder
- [x] PIN gate: redirects to the PIN prompt with a continue URL unless the session is elevated and a PIN is set
- [x] "Lock" header action re-locks the session and returns to Photos
- [~] Selection bar: select all (text button), move out of locked folder with confirmation. Imora: move out with confirmation, no select all
- [~] Selection menu: download, change date, change location, permanently delete. Imora: download, location and permanent delete with confirmation, no date changes
- [x] Files dropped on the locked page upload directly as locked
- [x] Empty state "Nothing here yet"

### Map page
- [x] Gated by the map feature flag
- [x] Clustered markers showing a count bubble (radius 35)
- [x] Single markers show round thumbnails that zoom on hover
- [x] There is no heatmap
- [x] Clicking a single marker opens the asset viewer
- [~] Clicking a cluster opens a side timeline panel for that cluster's area, which re-widens or narrows as filters change [fork]. Imora: the panel keeps the cluster's bounds when filters change
- [~] "Show photos in this area" control opens the panel for the viewport and follows map moves. Imora: the panel keeps the area it opened with, it does not follow map moves
- [x] Map controls: zoom/compass, globe, geolocate, scale and attribution
- [x] Map position is kept in the URL hash
- [x] Light/dark map style toggle button on the map page
- [~] Map filter panel [fork] with all sections; on mobile it is a drawer overlay. Imora: the search page's filter sheet, a modal side sheet at every width
- [~] Map active filters bar [fork] with the marker count and "Add all to...". Imora: removable chips and the photo count, no "Add all to..."
- [ ] Smart search `?q=` narrows markers when the server has a CLIP cutoff, otherwise a notice explains it is not applied [fork]
- [~] "No matching photos" overlay and an "unable to load map" alert. Imora: a failed marker load shows a toast instead of an alert
- [~] Cluster panel: asset count header, close, grouping bar with a temporal chip clear, and the full selection bar. Imora: a "Photos in this area" header with a close button, no count, grouping bar or selection
- [ ] Map settings modal: allow dark mode, only favorites, include archived, include partners, include shared albums, show asset panel, and a relative or custom date range. Imora: no settings modal, only the dark mode setting is kept, toggled by the theme button
- [~] On the map page the filter panel replaces the settings modal, which shows only where showSettings is on, for example the location picker [fork]. Imora: the map page has the filter sheet, but no map offers the settings modal
- [ ] Markers reload after delete or archive events

### Places page
- [x] One card per city with a thumbnail and city name, plus a place count in the header. Imora: the header counts cities and countries
- [~] A city card opens Photos filtered by that city and country [fork]. Imora: opens the search page filtered by city only
- [ ] Search places by city name
- [~] Group by none or by country, with unknown country last. Imora: always grouped by country, sorted by name, with unknown countries as "Elsewhere" sorted among them
- [ ] Collapsible country groups, persisted, with expand all and collapse all
- [x] Empty state "No places". Imora: "No photos with a location yet."

### Upload
- [x] File picker restricted to the server-supported image and video extensions
- [~] Unsupported files are rejected with a toast. Imora: the toast lasts 3.5s
- [x] Drag and drop anywhere, with a full-screen "Drop files to upload" overlay
- [x] Recursive folder drop
- [x] Paste files from the clipboard to upload
- [x] Drops on an album page add the files to that album; drops on a shared link go to the shared link uploader
- [x] Deduplication: the file is SHA1-hashed in a worker and checked against the server; duplicates are skipped (trashed ones marked "In trash")
- [x] Upload panel with processed/total, uploaded/errors/duplicates counts, and per-file progress % with speed and ETA
- [~] Upload concurrency: 2 by default, adjustable from 1 to 50 in the panel settings cog. Imora: always 2
- [x] Minimize the panel to floating remaining and error counters
- [x] Per-file retry and dismiss on errors, and "dismiss all errors"
- [x] Duplicates get an open-in-new-tab link; finished files drop off after 1s
- [~] End-of-batch toasts for errors, success and skipped duplicates. Imora: one toast at a time, the duplicates one follows
- [ ] Screen wake lock is held while uploads remain
- [x] Logout cancels uploads and clears the queue

### Download
- [x] A zip archive is split by the user's archive-size preference
- [x] A single archive downloads immediately with a size toast
- [~] Multiple archives are listed in a "Prepared Archives" panel with sizes and per-archive download/retry buttons. Imora: every archive starts downloading one after another behind a single toast with the total size and archive count, no panel or retry
- [ ] The Prepared Archives panel can be closed; there is no per-archive progress bar or cancel. Imora: no panel

### Imora only
- [x] Archive and Favorites pages have a heading with the item count

## 5. Asset viewer

### Viewer shell and layout
- [~] Full-screen black viewer with a focus trap. Opening it adds an `asset-viewer-open` class to the page body. Imora: full screen black modal dialog that makes the page under it inert and stops its scrolling, no body class.
- [~] Top bar shows only when no slideshow is running and the editor is closed. Imora: there is no slideshow, and the editor covers the whole viewer; the bar fades out on a touch tap instead.
- [~] Picks a viewer by asset kind: photo, video, live photo video, 360 image, video trim area, crop area, or a hovered stack item preview. Imora: all but the 360 image, the crop and trim areas live in the full screen editor.
- [~] The detail panel and the editor panel share one right-hand column: 90 wide for info, 100 wide for the editor. Imora: the detail panel is 90 wide (full screen on phones), the editor opens full screen over the viewer.
- [~] Preloads the next and previous assets and cancels preloads that point the wrong way when you navigate. Imora: preloads both neighbour previews, never cancels them.
- [~] Refreshes OCR data and face data every time the shown asset changes. Skipped on shared links. Imora: OCR is refetched per asset and skipped on shared links, faces are only loaded while tagging people.

### Top bar buttons (left to right)
- [~] Go back / close. The arrow flips for RTL languages. Hidden while in face edit mode or while the edit faces panel is open. Shortcut Escape. Imora: close arrow and Escape work, no RTL flip, stays visible while tagging people.
- [ ] "Edited" pill shown on assets that have non-destructive edits.
- [~] Loading dots while the preview loads, or while the original loads when zoomed in. Imora: a spinner while the asset info loads, nothing while the full size image loads.
- [ ] Cast button. Shown only when a Google Cast device is available. Highlighted, with a "connected" icon, while casting. Opens the Cast device picker.
- [~] Share: creates a shared link for this asset. Owner only (or ownership unknown on a no-metadata shared link). Hidden for trashed or locked assets. Imora: "Share link" item in the overflow menu, owner only, hidden for locked assets, not for trashed ones.
- [ ] "Asset Offline" warning button, red, shown for offline assets. It toggles the detail panel.
- [ ] Zoom in button. Shown only when zoom is available and the zoom level is 1. Imora: zoom by wheel, pinch or double click only.
- [ ] Zoom out button. Shown only when zoomed in.
- [x] Play motion photo. Live photos only.
- [~] Stop motion photo. Shown while the motion part is playing. Imora: no stop button, the motion part stops when it ends or when the pointer leaves the play button.
- [ ] Copy image to clipboard. Shown only when the browser supports clipboard images and the image is loaded.
- [~] Download button in the top bar. Shown to the owner, or on a shared link that allows downloads. Imora: shown to every signed in viewer and on shared links that allow downloads, always the original file.
- [~] Info button: toggles the detail panel. Needs `hasMetadata`. Shortcut i. Imora: toggle and i work, the button is shown even without `hasMetadata`.
- [~] Favorite / Unfavorite heart. Owner only. Shortcut f. Shows a toast. Imora: owner only with f, no toast.
- [ ] Rating shortcuts are bound here. Owner only, and only when ratings are enabled in preferences.
- [ ] Quick rotate right 90 degrees. Owner, editable images only, not on shared links.
- [~] Editor button (opens the editor). Owner only. Available for editable images (not live, not 360, not .insp, .gif or .svg) and for videos of 2 seconds or longer. Shortcut e. Imora: also hidden for trashed assets, no e shortcut.
- [x] Delete button. Owner only. Moves to trash, or deletes permanently (with a different icon) when the asset is already trashed or trash is disabled
- [x] Overflow "More" menu. Hidden on shared links.

### Overflow menu items
- [ ] Slideshow: starts a slideshow. Hidden for locked assets.
- [~] Download (the edited version). Logged-in users. Shortcut Shift+D. Imora: the top bar download gives the original, not the edited version, and there is no Shift+D.
- [ ] Download original (the unedited file). Only shown for edited assets.
- [ ] Rotate left 90 degrees. Editable images only.
- [ ] Rotate 180 degrees. Editable images only.
- [x] Restore from trash. Trashed, non-locked assets only. Shows a toast.
- [~] "Add to album or space". Shortcut l. Hidden for locked or trashed assets. On a space surface, a non-owner sees only that space's albums, and space viewers do not get the item at all. [fork] Imora: "Add to album" (owned albums and albums you edit, or a new one), hidden for locked assets, no l shortcut, no spaces, not hidden for trashed assets.
- [~] Remove from album, with a confirmation dialog. Shown when viewing inside an album, to the asset owner or the album owner. Imora: shown to album owners and editors, removes without confirmation.
- [x] Add upload to stack: pick files to upload and stack them with this asset. Owner only.
- [x] Unstack. Owner only, when the asset is in a stack. Closes the viewer.
- [x] "Keep this, delete others", with a confirmation dialog. Owner, stacked assets.
- [x] Set as stack primary asset. Owner, when this asset is not already the primary.
- [x] Remove from stack. Owner, not the primary, and the stack has more than 2 assets.
- [x] Set as album cover. Shown when viewing inside an album.
- [ ] Set as featured photo of a person. Shown when viewing from a person page. Shows a toast. Imora: the portrait is picked from a face grid on the person page instead.
- [ ] Set as profile picture. Images that are not locked. Opens a crop modal.
- [~] Archive / Unarchive. Owner, not locked. Shortcut Shift+A. Imora: owner only, hidden for locked assets, no Shift+A.
- [ ] View in timeline: jumps to /photos at this asset, or at the stack primary. Owner, not locked, archived or trashed. Imora: only the memory viewer has a "View in timeline" button.
- [~] View similar photos: runs a smart search by this asset. Needs smart search enabled; not for locked, archived or trashed assets. Imora: "Show similar photos" for signed in viewers, hidden for locked assets, not gated on smart search, archive or trash.
- [x] Move to locked folder / Move out of locked folder, with a confirmation dialog. Owner, not trashed.
- [ ] Play original video / Play transcoded video toggle. Videos only.
- [ ] Refresh faces job. Owner only. Imora: needs background jobs, intentionally left out.
- [ ] Refresh metadata job. Owner only. Imora: needs background jobs, intentionally left out.
- [ ] Refresh thumbnails job. Owner only. Imora: needs background jobs, intentionally left out.
- [ ] Refresh encoded videos job. Owner, videos only. Imora: needs background jobs, intentionally left out.

### Actions reachable without a button
- [~] Tag people (turns on face edit mode). Owner, images, not trashed. Shortcut p. Imora: a "Tag people" button in the top bar for owners on images, no p shortcut.
- [ ] The command palette lists every viewer action, plus Close and Cast, under "Assets".

### Keyboard shortcuts in the viewer
- [~] Escape: close the viewer, or close the editor, face editor or slideshow when one is open. Imora: closes the viewer, the editor or face tagging, there is no slideshow.
- [~] ArrowLeft or a: previous asset. Imora: ArrowLeft only, ignored while zoomed.
- [~] ArrowRight or d: next asset. Imora: ArrowRight only, ignored while zoomed.
- [x] ArrowUp / ArrowDown: previous / next asset inside a stack.
- [ ] z: toggle zoom between 1x and 2x, animated.
- [ ] s: start a slideshow.
- [ ] Ctrl+C or Cmd+C: copy the image. Skipped when text is selected, for example OCR text.
- [x] f: favorite or unfavorite.
- [x] i: show or hide info.
- [ ] l: add to album or space.
- [ ] p: tag people.
- [ ] e: open the editor.
- [ ] Shift+D: download.
- [ ] Shift+A: archive or unarchive.
- [x] Delete: move to trash.
- [ ] Shift+Delete: delete permanently.
- [ ] 1 to 5: set the star rating. 0 clears it.
- [~] Space: play or pause a video. Imora: only through the browser's native controls when the video has focus.
- [ ] Shift+ArrowLeft / Shift+ArrowRight: step the video back or forward by 0.4 s.
- [ ] The shortcuts help modal lists the viewer shortcuts.

### Navigation
- [~] Previous and next chevron buttons on the left and right edges. They flip for RTL and are hidden in the editor, in face edit mode and during a slideshow. Imora: shown from small screens up, hidden while zoomed, no RTL flip, still shown while tagging people.
- [x] Swipe left or right on a photo to go to the next or previous asset. Turned off while zoomed in or while the OCR overlay is on.
- [ ] Swipe on a video to go to the next or previous asset. Imora: videos use the plain native player.
- [x] Rapid key presses are ignored while a navigation is still running.
- [x] Closing returns you to the stack primary asset in the grid.

### Zoom and image loading
- [~] Mouse wheel zoom, pinch zoom and drag to pan, up to 10x. Imora: same gestures (trackpad pinch included), up to 8x.
- [x] Double click toggles zoom. On touch, the double-tap zoom is handled by the library instead.
- [x] Zoom and pan gestures are not triggered on interactive overlays such as OCR boxes and the face editor.
- [~] Progressive loading: thumbhash, then thumbnail, then preview, then the original. The original loads automatically once you zoom past 1x. Imora: thumbhash, thumbnail, preview, then the full size rendition (not the original) once zoomed past 1.4x.
- [ ] Falls back to the original if the preview fails to load. Shows a broken-asset placeholder on error.
- [ ] "Always load original" preference is honored.
- [ ] Chromium HDR tile-seam workaround for sharp zooming.
- [x] Each image quality is drawn as its own stacked layer.

### Motion (live) photos
- [~] Play or stop the motion part inline. It loops unless a slideshow is running. Imora: plays once over the still, on click or hover of its button, no loop.
- [ ] Downloading a live photo also downloads the video as `name-motion.ext`. Android embedded videos are included only when the "include embedded videos" preference is on.

### Video player
- [~] media-chrome controls: play/pause, time and duration, a volume slider that expands on hover, and mute. Imora: the browser's native video controls.
- [~] Fullscreen button and a settings menu. The main viewer only. Imora: fullscreen through the native controls, no settings menu.
- [~] Playback speed menu: 0.5x, 1x, 1.5x, 2x. Imora: only where the browser's native controls offer it.
- [ ] Video quality (rendition) menu. Shown when realtime HLS transcoding is enabled.
- [~] Realtime HLS streaming with adaptive quality. Keeps only efficient renditions, restarts the session on a 404 and releases the session when you leave. Imora: every rendition is kept, and a 404 rebuilds the session only once.
- [ ] Scrub bar that seeks only when you release it, and debounces keyboard seeking.
- [ ] Loop video preference. Looping is off during a slideshow.
- [~] Autoplay preference. If the browser blocks autoplay, it retries muted. Imora: always autoplays, no preference and no muted retry.
- [ ] Mute state and volume are remembered across videos.
- [~] Plays the transcoded file by default, or the original when toggled or when "always load original video" is on. Imora: plays `/video/playback`, or the HLS stream when realtime transcoding is on, no toggle or preference.
- [~] Preview image as poster, a loading spinner, and picture-in-picture disabled. Imora: preview poster and a spinner while the asset loads, picture-in-picture left on.
- [x] Hovering a video in the stack strip previews it, looping.

### Panoramas and 360
- [ ] Equirectangular images and .insp files open in an interactive 360 viewer (Photo Sphere Viewer).
- [ ] Equirectangular videos play in a 360 video viewer with its own navbar.
- [ ] Resolution setting (Default or Original). Switches to the original automatically at 75% zoom.
- [ ] The z key and the zoom buttons animate the 360 field of view.
- [ ] Face boxes are drawn on the sphere, and the view pans smoothly to a highlighted face.
- [ ] OCR boxes on the sphere. Click a box to show its text, which you can select.

### OCR (text recognition)
- [~] Text recognition toggle button at the bottom right. Images only, when OCR data exists, outside the editor and slideshows. Imora: the toggle sits in the top bar, images only, when OCR data exists.
- [x] Draws text boxes positioned over the image to match each detected text area.
- [~] Desktop: text is hidden until you hover, then shows in white on a dark background and can be selected and copied. Imora: hovering shows the text in a caption at the bottom, clicking a box copies its text, no in place selection.
- [~] Touch: text is always visible, and tapping a box selects all of it. Imora: text is not drawn, tapping a box copies its text.
- [~] Vertical text support: CJK vertical text and rotated text, with font size fitted to the box. Imora: boxes follow rotated polygons, but no text is drawn inside them.
- [~] OCR boxes can be focused with the keyboard and carry the text as their label. Imora: boxes carry the text as a title, they cannot be focused.

### Faces overlay
- [~] Hovering a face on the photo outlines it and shows the person's name. Imora: face boxes with names are only drawn while tagging people.
- [ ] Highlighting a face dims the rest of the image.
- [ ] Faces of hidden people show only while "show hidden people" is on. Imora: while tagging, every face is drawn.
- [ ] Hovering or focusing a person in the detail panel highlights their faces on the image.

### Face tagging and creating people
- [~] Face edit mode: draw or move a box on the image or on a paused video. If zoomed in, the image zooms back out first. Imora: drag to draw a new box on photos only, boxes cannot be moved, no zoom reset.
- [~] A person picker next to the box, with search, lists all people. Picking one asks for confirmation, then tags the face. Imora: a "Who is this?" dialog with search and the closest people first, tags without confirmation.
- [~] "Create person" button opens a modal with a cropped preview and a name field, then creates the person and tags the face. Imora: the picker creates a person from the typed name, no cropped preview.
- [x] Cancel button, or Escape, leaves face edit mode.
- [~] Edit faces side panel: lists every face on the asset, including unassigned ones. Imora: every face, unassigned included, is drawn as a box on the photo, no side panel.
- [~] For each face: reset, reassign ("select new face"), or delete (with confirmation). "Done" applies the changes. Imora: clicking a box reassigns or removes the face at once, no reset, no confirmation.
- [x] Reassign panel: search existing people, create a new person, or pick from all people.
- [~] Representative face picker modal: paged face grid, load more, "use inherited thumbnail". Opened from person pages and space person pages. [fork] Imora: paged grid with "Show more" on person pages, no inherited thumbnail option, no spaces.
- [x] People picker modal (single or multiple, with search). No importers found.

### Stacks
- [x] Stack strip of thumbnails along the bottom. The current item is bordered and marked with a dot.
- [~] Hovering a stack thumbnail previews that asset. Clicking it switches to it. Imora: the photo previews, the top bar and details stay on the current asset.
- [x] Stack actions are in the overflow menu: add upload, unstack, keep this and delete others, set primary, remove from stack.

### Detail (info) panel
- [x] Close button and an "Info" header.
- [ ] Offline alert with the file path. Admins see a different explanation.
- [~] Description: editable text area for the owner that saves when you leave the field or press Ctrl+Enter, then shows a toast. Read-only text for everyone else. Imora: saves on blur or Enter, no toast.
- [~] Star rating: editable by the owner, read-only for others. Hidden on shared links or when ratings are turned off. Imora: read-only stars when a rating exists, no editing, not tied to the preference.
- [~] People grid with name, age at the time of the photo, and birth date on hover. Imora: name and age, no birth date on hover.
- [ ] Pet badge (paw icon with species) on pet entries. [fork]
- [ ] Toggle between profile faces and faces cropped from this photo, remembered as a preference. [fork]
- [ ] Show or hide hidden people. Owner, when hidden people exist. Imora: hidden people are always left out.
- [~] "+" tag people button and a pencil button for edit people. Owner only. Imora: one "Tag people" button in the top bar instead.
- [x] People and tags are visible to any viewer with read access. Editing stays owner only. [fork]
- [~] Person links go to the person page, or to the space person page on a space. [fork] Imora: person page only, no spaces.
- [~] Date and time with weekday, seconds and time zone offset. The owner gets a pencil that opens the date modal. Imora: weekday and zone without seconds, the pencil opens an inline editor.
- [~] Edit date modal: date and time input plus a searchable time zone picker. Imora: inline date and time input with a plain UTC offset list.
- [~] File name, with a button that shows the full path. Clicking the path opens that folder. Imora: file name only.
- [x] Megapixels, dimensions and file size.
- [x] Camera make and model, exposure time and ISO.
- [x] Lens model, f-number and focal length.
- [x] Location as city, state and country. The owner gets a pencil to edit it.
- [x] "Add a location" button for an owner's asset with no location.
- [x] Location picker modal: place search with suggestions, "lat, lng" input, click on the map, and coordinate inputs.
- [ ] "View in map" pin that keeps the current space and filters. [fork] Imora: only the mini map's button opens the map.
- [~] Embedded mini map with a location pin. The popup shows coordinates and links to Google Maps, Apple Maps and OpenStreetMap. Imora: no popup, the coordinates under the place link to OpenStreetMap.
- [~] Mini map button that opens the full map view, keeping context. Imora: opens /map at the photo's position, without the page's filters.
- [x] "Shared by" owner avatar and name, shown in albums with several members.
- [~] "Appears in" list of albums with thumbnail, item count and a shared marker. Refreshes after the asset is added to an album. Imora: "In albums" with thumbnail and count, refreshed after adding, no shared marker.
- [~] Whether the panel is open is remembered as a user preference. Imora: remembered in the browser's local storage.

### Contextual filters from the detail panel [fork]
- [ ] Clicking a value applies it as a filter on the current page (photos, space or map) and closes the viewer. Not available on shared links. [fork]
- [ ] Filter by description. [fork]
- [ ] Filter by rating. [fork]
- [ ] Filter by person, with a separate "View person" link. [fork] Imora: the person only links to their page.
- [ ] Filter by the day shown in the date row. [fork]
- [ ] Filter by file name without the extension, to find RAW/JPEG pairs. [fork]
- [ ] Filter by camera, plus a "Search everywhere" button when you are not on /photos. [fork]
- [ ] Filter by lens, plus "Search everywhere". [fork]
- [ ] Filter by city, state or country. [fork]
- [ ] Filter by owner, from "Shared by". [fork]
- [ ] Filter by album. Not offered on album pages or on a space map. [fork] Imora: albums only link to the album.

### Activity (comments and likes) in shared albums
- [ ] Floating like and comment counters. Shown in shared albums when activity is enabled or when comments already exist. Imora: activity exists only at album level, not in the viewer.
- [ ] Like / unlike the asset. Imora: the album panel lists photo likes but cannot like a photo.
- [ ] Activity panel with comments and likes, each with avatar and relative time (full date on hover). Imora: only the album level panel, without the full date on hover.
- [ ] Add a comment. Enter sends it. Shows a "comments are disabled" placeholder when turned off. Imora: album level only.
- [ ] Remove your own comment or like. The album owner can remove anyone's. Imora: album level only.
- [ ] Opening the activity panel closes the detail panel, and the other way round.

### Slideshow
- [ ] Starts fullscreen. Leaving fullscreen stops the slideshow.
- [ ] Control bar with exit, play/pause (photos only), previous, next, settings, and a fullscreen button when not already fullscreen.
- [ ] Controls and cursor hide after 2.5 s. Moving the mouse or swiping down brings them back.
- [ ] Slideshow keys: Escape exits, arrows go to previous/next, Space pauses (photos only).
- [ ] Progress bar timer that advances to the next photo. Videos play to the end and then advance.
- [ ] Shuffle mode picks random assets and keeps a history so "previous" works.
- [ ] Repeat goes back to the first asset when the slideshow ends.
- [ ] Info overlay shows the description, date and location.
- [ ] Settings: direction (shuffle, backward, forward).
- [ ] Settings: look (contain, cover, blurred background).
- [ ] Settings: autoplay.
- [ ] Settings: show progress bar.
- [ ] Settings: show transition. The value is stored but nothing reads it.
- [ ] Settings: repeat.
- [ ] Settings: show image info overlay, and overlay content (description only or full).
- [ ] Settings: seconds per slide.
- [ ] Settings are remembered. Saving restarts the slideshow.

### Editor (non-destructive)
- [~] Editor panel with close, Save (Enter) and "Reset changes". Escape closes it. Imora: a full screen editor with Cancel, Reset and Save, no Enter shortcut for Save.
- [~] Asks before closing if there are unsaved edits. Imora: the Cancel button asks, Escape closes without asking.
- [x] Previous edits load when the editor opens. Saving waits for the server, then shows a success or error toast.
- [x] Opens the transform tool for images and the trim tool for videos.
- [~] Rotate left and right buttons. Keys [ and ]. Imora: no [ and ] keys.
- [x] Flip horizontally and vertically.
- [~] Crop aspect ratios: free, original, 5:4, 4:5, 4:3, 3:4, 3:2, 2:3, 16:9, 9:16, square. Ratios swap when the image is rotated. Imora: free, original, square, 4:3, 3:2 and 16:9, no 5:4 or portrait ratios, and they do not swap when rotated.
- [~] Crop frame you can drag to move, with edge and corner handles to resize, a grid while dragging, a dimmed outside area and a 50 px minimum size. Imora: the grid always shows and the minimum size is 24 px.
- [ ] Quick rotate from the top bar or menu adds to the rotation already saved.
- [ ] Download gives the edited version, and "download original" gives the unedited file. Imora: the download is always the unedited file.
- [x] [fork] Adjust: exposure, contrast and saturation sliders and an invert switch, previewed live with css filters. A slider resets on double click. Saved beside the edits and rendered into the edited files, byte for byte like Gallery when the decode is lossless.

### Video trim
- [~] Trim timeline with draggable start and end handles, a playhead, dimmed trimmed-off parts and time labels. Imora: start and end sliders with time labels, no timeline, handles, playhead or dimmed parts.
- [ ] Click the timeline to seek. Arrow keys nudge the focused handle by 0.5 s.
- [ ] Keys I and O set the in and out points at the playhead. Space plays or pauses.
- [~] Trimmed duration readout, editable in and out times (m:ss.t), and "Set In" / "Set Out" buttons. Imora: only the kept duration readout.
- [~] Shows the original duration. "Reset to full duration" button. Imora: Reset restores the full duration along with every other change, the original duration is not shown on its own.
- [~] Preview plays only within the trimmed range. A trim must be at least 1 s. Earlier trims load when you reopen. Imora: a trim can be as short as 0.1 s.

### Casting (Google Cast)
- [ ] Loads the Cast framework and offers the device picker.
- [ ] Casts the current photo automatically and follows along as you navigate.
- [ ] Casting a video shows "Connected to <device>", the poster, play/pause, a seek slider and a buffering spinner.
- [ ] Creates a 15-minute session token for the cast device and renews it when needed.

### Other viewer behaviors
- [ ] Undo after deleting or archiving can bring the viewer back to that asset.
- [~] Permanent delete asks for confirmation when that preference is on. Trashing shows an undo toast. Imora: undo toast and confirmation, the confirmation cannot be turned off
- [~] Only one of detail panel, activity panel or editor is open at a time. Imora: there is no activity panel, and the editor opens full screen over the viewer.
- [ ] Mobile "open in app" banner on viewer links. It hands off to the `noodle-gallery://` app, shows dark over the viewer, and can be dismissed for 30 days. [fork]
- [ ] Wake lock is used only while uploads are running, not in the viewer. Imora: uploads hold no wake lock.
- [ ] Description modal used by the multi-select action.
- [ ] Full-size map modal, used by the album map.

### Imora only
- [x] The top bar shows the photo's date, time and place.
- [x] Dragging a photo down closes the viewer, with the photo shrinking and fading as you drag.
- [x] A single tap on touch screens shows or hides the bars, chevrons and stack strip.
- [x] Hovering the live photo button plays the motion part until the pointer leaves.
- [x] Clicking an OCR box copies its text to the clipboard.
- [x] Renaming a face offers the people closest to that face first, with a "remove face" option in the same picker.

## 6. Memories

### Memories page
- [x] Grid of memory cards: cover image, title, and a "saved" heart for saved memories.
- [x] Rule-based subtitles on cards, for example photo count and trip length. [fork]
- [x] Titles translated for each memory type: birthday, recent trip, trip anniversary, month recap, favorites throwback, video moments, season recap, themed (sunset, beach, food, mountains, snow, city night), on this day at a place, people together, person throwback, and "x years ago". [fork]
- [x] "Upcoming" and "Current" sections.
- [x] Total count next to the title, and a loading spinner.
- [x] Filters button, marked when non-default preferences are active.
- [x] Settings modal: show upcoming, only favorites.
- [ ] The list refreshes automatically every hour.
- [ ] Old /memory links redirect to /memories.

### Memory viewer
- [x] Close button and memory title. Escape goes back to the list.
- [x] Play / pause for the memory.
- [x] One progress bar segment per asset. Click a segment to jump to it. "x of total" counter.
- [x] Auto-advance. Photos use the memory duration preference; videos use their own length.
- [x] Mute / unmute, shown when the memory contains videos.
- [x] Keys: ArrowRight or d for next, ArrowLeft or a for previous.
- [x] Previous and next chevrons on the current memory.
- [x] Faded preview cards for the previous and next ("Up next") memories.
- [x] Date, city and country of the current asset.
- [x] Save / unsave the memory (heart), with a toast.
- [x] Menu: remove memory, remove photo from this memory. Opening the menu pauses playback.
- [~] View in timeline. Opens the space timeline for space-only photos. [fork] Imora: always opens the photo on /photos, no shared spaces
- [~] Photo viewer with a fade-in and a delayed spinner. Imora: fades in over the thumbhash placeholder, no spinner
- [~] Video viewer that autoplays and remembers mute and volume. Imora: autoplays, but starts muted on every visit and keeps no volume
- [~] Show / hide gallery buttons. Playback pauses while the gallery is visible and resumes when you scroll back. Imora: a show gallery button only; the pause and resume on scroll work
- [x] Gallery grid of the memory's assets. Clicking one opens the full asset viewer.
- [~] Multi-select bar: select all, shared link, add to album, favorite, download, change date, description, location, archive, tag (own assets only), delete. Imora: add to album, shared link and download only
- [x] Archived or deleted assets drop out of the memory, and a memory left empty is removed.
- [x] Removing the last photo deletes the whole memory.
- [~] Invalid or empty memory links redirect to the list. An asset link that belongs to another memory redirects to that memory. Imora: invalid links go to the list; an unknown asset starts the memory at its first photo instead

### Imora only
- [x] Swiping left or right on the memory photo steps through the story
- [x] Space pauses or resumes the memory, and Escape clears a selection before leaving

## 7. Albums

### Albums list page (/albums)
- [x] The Albums page shows your own albums together with albums other people share with you.
- [~] "Show albums" filter tabs for All, Owned and Shared. The choice is saved in the album view settings, and the tabs appear in the header at xl width and above the list on smaller screens. Imora: All, My albums and Shared with me tabs above the list, the choice is not saved.
- [ ] The "Search albums" field filters by album name or description. Matching ignores case and accents.
- [~] The "Sort albums by" dropdown offers Title, Number of items, Date modified, Date created, Most recent photo (the default) and Oldest photo. Picking the active option again flips ascending and descending. Imora: Recently updated (the default), Name, Newest photo and Oldest photo, no flip.
- [ ] Each sort option has its own default direction: Title is ascending and the rest are descending. An arrow icon shows the current direction. Imora: fixed directions, no arrow.
- [x] Albums with no photo date always sort to the end for Most recent photo and Oldest photo.
- [ ] The "Group albums by" dropdown offers No grouping, Group by owner and Group by year. Picking the active option again flips the group order.
- [ ] Group by year uses each album's end date, or its start date when sorting by Oldest photo. Albums with no date go into an "Unknown year" group at the end.
- [ ] Group by year is disabled when sorting by Date created or Date modified, and the list falls back to no grouping.
- [ ] Group by owner keeps "My albums" first or last, depending on the order, and sorts the other owner groups by name.
- [ ] Group headers show the group name and an album count. Clicking a header collapses or expands that group, and collapsed groups are remembered for each grouping mode.
- [ ] "Expand all" and "Collapse all" buttons appear on xl screens when grouping is on.
- [ ] A toggle switches between the Covers and List views, and the choice is saved.
- [~] The "Create album" button creates an untitled album and opens it. Imora: "New album" asks for a name in a dialog, then creates and opens it.
- [~] The empty state reads "Create an album to organize your photos and videos". Clicking it creates an album. Imora: "No albums yet." (or a shared variant), not clickable.
- [ ] Untitled albums you own with no photos are deleted silently when the list loads.
- [ ] The list scroll position is remembered while you move around inside /albums.

### Album cards and list rows
- [~] Cover cards show the cover image, the name (up to 2 lines), the date range, the item count and a "Shared" label for shared albums. Imora: name on one line and a people icon badge instead of the label.
- [ ] The first 20 covers load eagerly. Imora: every cover loads lazily.
- [x] Clicking a card or row opens the album.
- [ ] The List view is a table with sortable columns: Title, Items, Date modified, Date created, Most recent photo and Oldest photo. Clicking a column header sorts by it or flips the direction.
- [ ] List rows show a share icon on shared albums, with a "Shared by you" or "Shared by {user}" tooltip.
- [ ] Less important columns hide on smaller screens.
- [ ] In the List view, groups can also be collapsed or expanded.

### Album context menu (right click, or the "Show album options" button on hover)
- [ ] "Edit album" appears for the owner and for editors. Imora: the menu has no edit, names and descriptions are edited on the album page.
- [~] "Share" opens the album options modal and appears for the owner only. Imora: opens the share dialog, for every member.
- [~] "Download" downloads the album as an archive and is always shown. Imora: shown when the album has photos.
- [x] "Delete" asks for confirmation first and appears for the owner only.
- [x] "Leave" asks for confirmation first and appears for albums shared with you.

### Edit album modal
- [~] Edit the album name and description, with the cover shown as a preview. Imora: name and description are edited in place on the album page, no modal.
- [ ] [fork] Edit the album "Date created" with a local date and time picker. It is only saved when the date actually changes.
- [ ] Saving shows an "Album info updated" toast with a "View album" button.

### Album detail page header
- [~] The album title can be edited in place by the owner. Enter or leaving the field saves it, and new lines are turned into spaces. Imora: single line field, Enter or blur saves, editors can edit it too.
- [~] Non-owners see the title as read-only text. Imora: read-only for viewers, editable for editors.
- [x] The summary shows the date range and item count when the album has photos.
- [~] The description can be edited in place by the owner ("Add a description"). Leaving the field or pressing Ctrl+Enter saves it. Others see it read-only. Imora: saves on blur only, editors can edit it too.
- [~] The sharing row shows avatars of the owner and editors. When the album also has viewers, an extra "View all users" button appears. For the owner, a "Manage Shared links" icon appears when the album has links. Clicking the row opens the album options, read-only for anyone who is not the owner. Imora: avatars of up to 8 members of any role, not clickable, no links icon.
- [~] The owner also gets a "Share" button in the sharing row. Imora: Share is in the top bar.
- [x] An empty album shows an "Add photos" prompt with a "Select photos" button that opens the photo picker.
- [ ] An untitled, empty album is deleted automatically when you leave for a route outside albums.

### Album detail top bar
- [x] The back arrow returns to /albums.
- [ ] The Cast button is shown.
- [x] The "Add photos" button opens the picker and appears for the owner and editors.
- [~] The "Share" button opens the album options and appears for the owner only. Imora: shown to every member, read-only members list for viewers.
- [ ] The Map button opens a map modal of the album's markers. It follows the active album filters and appears only when the map feature is on. Clicking a marker opens the asset, and closing the viewer returns to the map. Imora: no map button on albums.
- [ ] The Slideshow button starts from the first asset, or from a random one in shuffle mode. It appears only when the album has photos.
- [x] The Download button downloads the whole album as an archive and appears only when the album has photos.
- [~] The "Album options" menu appears for the owner, or when the album has editors. Imora: the menu is always shown, with "Leave album" for non-owners.
- [ ] Menu item "View asset owners" or "Hide asset owners" appears only when the album is shared with editors. When on, it shows owner avatars on the timeline.
- [~] Menu item "Select album cover" appears for the owner when the album has photos. It enters a single-select cover mode with a "Select album cover" bar and a close button. Imora: no cover mode, select one photo and use "Set as cover", or use the viewer menu.
- [~] Menu item "Options" opens the album options modal and appears for the owner when the album has photos. Imora: no options modal, display order and activity are direct menu items.
- [~] Menu item "Delete album" appears for the owner. It asks for confirmation (separate wording for untitled albums) and then returns to /albums. Imora: a browser confirm with the same wording for untitled albums.

### Album options modal (share and settings)
- [~] The "Display order" setting offers Newest first or Oldest first. Imora: a menu item toggles it, offered to owners and editors.
- [~] The "Comments & likes" switch ("Let others respond") turns album activity on or off. Imora: an owner menu item toggles it.
- [x] The People list shows each member's avatar and name, with a role picker offering Editor, Viewer, Owner (disabled) and "Remove user".
- [x] Changing a role updates the album user's role right away.
- [~] "Remove user" asks for confirmation ("Remove user") before removing the member. Imora: removes without confirmation.
- [~] The "Invite People" button opens the add users modal. Imora: an "Invite people" section inside the share dialog.
- [x] The Shared links section lists the album's links and has a "Create link" button that opens the create shared link modal.
- [~] Read-only mode for non-owners hides the invite and link sections and disables the controls. The title changes to "Album". Imora: viewers get a read-only members list, editors can invite and manage links, the title stays "Share album".

### Invite users modal
- [~] The modal lists all users who are not yet members, sorted by name, each with avatar, name and email. Imora: same list inside the share dialog, in server order.
- [ ] A search field filters users by name.
- [x] Clicking users selects several at once. The "Add" button is disabled until at least one user is selected.
- [~] When nobody is left to invite, the modal shows "Looks like you have shared this album with all users...". Imora: the invite section simply hides.

### Photo picker (add photos mode)
- [x] The picker's top bar shows "Add to album", or "{count} selected" once photos are picked, plus a close button.
- [x] The "Add assets" button adds the picked photos to the album.
- [~] "Select from computer" uploads files from your computer and adds them to the album. Imora: "Upload photos" in the album menu, or a drop on the page
- [ ] [fork] The picker has its own filter panel with every section, including "not in any album" to find photos that are not in any album yet. An active filter chips bar and a "Clear all filters" empty state come with it.
- [~] [fork] Add-to-album toasts are exact: all added, already in the album, partly added ("{n} of {total}") or none added, each with a "View album" button. Imora: the viewer says added or already in, the picker shows no toast, no counts or "View album".
- [~] Escape closes the picker and returns to the previous scroll position. Imora: only the close button closes it, the album keeps its scroll under the layer.

### Album timeline filters and page search
- [ ] [fork] A side filter panel covers timeline, people, location, camera, tags, rating, media, favorites and text. The albums section is left out because every photo is already in this album. Filters are stored in the URL.
- [ ] [fork] Filter suggestions only offer values found in this album.
- [ ] [fork] The filter panel can be collapsed, and a header filter button brings it back.
- [ ] [fork] An active filters chip bar shows the result count, lets you remove chips one by one and has "Clear all". An owner chip shows the member's name.
- [ ] [fork] When no photos match, the page shows "No photos match your filters" with a "Clear all filters" button.
- [ ] [fork] The Years, Months or All grouping control changes the timeline grouping and keeps your place.
- [ ] [fork] Clicking a year or month bucket zooms into a finer grouping, but not while photos are selected.
- [ ] [fork] The "Search here" button opens the command palette limited to this album.
- [ ] [fork] Adding `?q=` to the URL runs a smart search inside the album and shows the results in place of the timeline. The filter panel then suggests values from the search results, and the result total appears in the chip bar.
- [ ] [fork] Escape clears an active album search.
- [ ] [fork] A `?sort=` in the URL overrides the album's own display order.
- [ ] [fork] "Add all to album or space" adds every asset in the album that matches the current filters, or every search result.

### Selection bar inside an album
- [ ] The bar has Create shared link, Select all (which also selects all search results in search mode) and Add to album. Imora: the album selection bar has Download, Set as cover and Remove only.
- [ ] Favorite or Unfavorite appears only when every selected photo is yours.
- [x] The Download menu item uses the album name as the file name.
- [ ] Rotate, Change date, Change description, Change location, Archive or Unarchive, and Set visibility appear only when every selected photo is yours.
- [x] "Set as album cover" appears for owners and editors when exactly one photo is selected.
- [~] "Remove from album" appears for the album owner or when every selected photo is yours. It asks for confirmation, and the toast reports removed, partly removed or failed. Imora: shown to owners and editors, no confirmation and no toast.
- [ ] Delete appears only when every selected photo is yours, and it can be undone.
- [ ] The selection's bulk actions are registered as an "Assets" command palette provider.

### Album activity (comments and likes)
- [~] The activity status bubble shows a like button and a comment count on shared albums when activity is on, or when comments already exist. Imora: a plain activity button in the top bar on every album, no counts.
- [x] The like button likes or unlikes the album.
- [x] The bubble opens the Activity side panel, which lists comments and likes. It has a comment box ("Say something"), where Enter sends, and is read-only with "Comments are disabled" when activity is off.
- [x] You can remove your own comments and likes, and the album owner can remove anyone's.
- [ ] The activity panel closes automatically when activity is off and there are no comments.

### Album in the asset viewer
- [x] The asset viewer's menu has "Set as album cover" when an asset is opened from an album.
- [x] In a shared album, the detail panel shows "Shared by" with the owner's avatar and name.
- [ ] [fork] Clicking the owner's name adds a "Filter by this owner" filter.

### Album keyboard shortcuts and palette
- [ ] Escape works in steps: it leaves cover selection, then closes the picker, then clears the selection, then returns to /albums.
- [ ] The album page registers an "Album" command palette provider with Add assets, "Select from computer" and "Go back" (Escape).
- [~] The album picker modal supports ArrowUp and ArrowDown to move, Enter to choose or to create a "New album" from the typed name, and Ctrl to multi-select, with a footer hint for these keys. Imora: typing filters and the first row creates a "New album" from the typed name, no keyboard navigation or multi-select.
- [~] The album picker shows a "Recent" section (the 3 most recently updated albums) when the search is empty, an "All albums" list and an "Add to {n} albums" button when several are chosen. Imora: one list of albums you can add to, a single album per pick.

## 8. Explore

- [~] The People row shows one row of person thumbnails, with a heart on favorites and a "View all" link to /people. Imora: up to eight named, visible people with a "View all" link, no favorite heart
- [~] [fork] The People row includes people from shared spaces, and person links and thumbnails follow each person's primary identity. Imora: identity based list, no shared spaces
- [~] The Places row shows one row of city thumbnails, with a "View all" link to /places. Imora: a multi-row grid of every city explore returns
- [~] [fork] Clicking a place opens /photos filtered by that city and country. Imora: opens /search filtered by the city only
- [x] [fork] The Memories row is a carousel of up to 12 memories, newest first, with a "View all" link to /memories
- [~] [fork] The "Recently added" strip shows recent thumbnails. Clicking one opens it in the asset viewer without next or previous navigation, and "View all" goes to /recently-added. Imora: opens the photo over the recently added page, where next and previous work
- [x] When there are no people, places or recent uploads, the page shows the "no explore results" empty message
- [x] People thumbnails refresh live when a new face thumbnail is ready

### Imora only
- [x] Quick links at the top for Favorites, Videos, Not in any album and Archive, each opening a search

## 9. Sharing

### Sharing page (/sharing)
- [~] The Albums section lists albums shared with you as covers, sorted by most recent photo, newest first, with the owner shown on each card. Imora: no /sharing page, the Albums page has a "Shared with me" filter with its own sort and a shared badge, but no owner on the cards
- [~] With no shared albums, an empty placeholder says "no shared albums". Imora: only on the Albums page "Shared with me" filter ("Nobody shared an album with you yet.")
- [ ] A "Create album" header action is shown. Imora: no /sharing page, albums are created from the Albums page
- [~] A "Shared links" header action opens the shared links list. Imora: no /sharing page, the sidebar has a "Shared links" entry
- [ ] The old URL /sharing/sharedlinks redirects to /shared-links

### Shared links list (/shared-links)
- [x] The page lists every shared link you own
- [ ] Filter tabs for All, Albums and Individual shares are stored in `?filter=` and shown on xl screens
- [x] The empty state says "You don't have any shared links"
- [x] The list updates right away when a link is edited or deleted
- [x] Each card has a cover: the album cover, the first shared asset or a placeholder
- [~] Each card shows when the link expires: "Expired" in red, "Expires {relative date}" or "Expires ∞". Imora: links that never expire show nothing
- [~] The card title is the album name, or "Individual share". Imora: individual links use their description as the title, or "Selected photos"
- [x] The card shows the link description on one line when there is one
- [~] Tags on each card show what the link allows: Upload, Download, EXIF and Password. Imora: Password, Downloads, Uploads and "No metadata" badges
- [~] Clicking a card opens the public link. Expired links cannot be clicked. Imora: an "Open link" button opens it, and expired links are not blocked
- [x] Each card has "Edit link", "Copy link" and "Delete link" buttons on sm screens and up
- [~] On mobile the same actions sit in a "Shared link options" menu. Imora: the buttons stay visible on mobile, no menu
- [x] "Copy link" copies the full URL, using the external domain when one is set
- [~] "Delete link" asks for confirmation and then shows a "Deleted shared link" toast. Imora: confirmation only, no toast

### Edit shared link (/shared-links/[id]/edit)
- [~] The edit form opens as a modal over the list, with the header "Public album | {name}" or "Individual share | {description}". Imora: a dialog titled "Edit link", with no URL of its own
- [~] Every field of the link can be changed: custom URL, password, description, expiration, metadata, download and upload. Confirm saves with a "Saved" toast. Imora: expiration only through presets or keep, and a "Link ready" step instead of a toast
- [x] Closing or saving returns to the list
- [ ] An unknown link id redirects to the list. Imora: the edit form has no URL

### Create shared link modal and form fields
- [~] The "Create link to share" modal explains who can see what, with separate wording for album links and individual links. Imora: the wording ("Anyone with this link can see the album / these photos") only shows once the link is made
- [x] A new link starts with download on, metadata on, upload off and no expiration
- [~] A QR code modal opens right after the link is created. Imora: a "Link ready" step shows the address with a Copy button, no QR code
- [~] The "Custom URL" field sets the /s/{slug} address and shows a live preview. A warning appears when it contains a forward slash. Imora: the field shows the /s/ prefix, no full preview and no slash warning
- [x] A password field protects the link
- [x] A description field is available
- [x] A "Show metadata" switch is available
- [x] The "Allow public user to download" switch is turned off and locked while metadata is hidden
- [x] An "Allow public user to upload" switch is available
- [ ] An "Expire after" date picker sets a custom expiration date. Imora: presets only
- [x] Expiration presets are Never, 1 day, 7 days, 30 days, 3 months and 1 year

### Creating links from other pages
- [x] The share icon in the selection toolbar creates an individual link for the selected photos
- [ ] [fork] Outside spaces, only the photos you own are shared. If you own none of them, you get a warning toast instead. Imora: the whole selection is sent
- [~] The asset viewer "Share" action is shown only when you are signed in, you own the photo and it is not trashed or locked. Imora: "Share link" checks sign in, ownership and locked, not trashed
- [~] Each existing album link in the album options shows its description or the album name, the creation date and what it allows, with "View QR code", "Copy link" and "Delete link". Imora: description or slug, expiry and flags, copy field, edit and delete, no creation date and no QR code

### QR code modal
- [ ] The modal shows a QR code for the link URL, sized to fit the modal
- [~] A read-only URL field has a "Copy link to clipboard" button. Imora: the same read-only field and Copy button, without a QR code

### Public share viewer (/share/[key] and /s/[slug])
- [x] A link opens either by its key or by its custom slug
- [x] The page title, description and preview image come from the album or the shared photos
- [~] Password-protected links show a "Password required" screen with a password field and a Submit button. It also has a logo that links home and a theme toggle. Imora: no theme toggle
- [~] An invalid link shows "Page not found :/" with the error message from the server. Imora: a generic "This link does not work" message
- [x] The album link viewer shows the album title, summary and description above the album timeline
- [ ] The album link toolbar has a Cast button
- [~] The album link toolbar has an "Add photos" button when uploads are allowed. Imora: an "Upload" button in the page header, for album and individual links
- [ ] The album link toolbar has a Slideshow button when downloads are allowed and the album has photos
- [~] The album link toolbar has a download-album button when downloads are allowed and the album has photos. Imora: "Download all" shows whenever downloads are allowed
- [ ] The album link toolbar has a Map button when metadata is shown and the map feature is on
- [~] The album link toolbar has a theme toggle and a logo that links home. Imora: logo only
- [x] Files dropped onto an album link are uploaded into the album
- [ ] When photos are selected on an album link, a bar offers select all and download (download only when downloads are allowed). Imora: no selection on share pages
- [ ] An individual share with one photo and uploads off opens straight into the photo viewer
- [x] Other individual shares show a photo grid
- [ ] Individual shares have an "Add photos" button when uploads are allowed. Imora: needs upload
- [x] Individual shares can download everything as an archive when downloads are allowed
- [ ] Files dropped onto an individual share are uploaded to the link. Imora: needs upload
- [ ] When photos are selected on an individual share, a bar offers select all and download (download only when downloads are allowed). Imora: no selection on share pages
- [ ] The link owner can remove selected photos from the link after confirming. Imora: API exists, no UI
- [ ] Archiving, deleting or trashing the only photo in the viewer takes you to /photos

### Sharing keyboard shortcuts
- [ ] Delete removes the selected photos from a shared link. Only the owner can do this
- [ ] Shift+D downloads the selected photos when downloads are allowed
- [ ] Escape clears the selection in the album link viewer and on the partner timeline

### Imora only
- [x] Expiration presets also include 30 minutes, 1 hour and 6 hours
- [x] When editing a link, the expiry list starts on "Keep" and says when the link currently expires
- [x] Each card on the shared links page shows the full link address in a read-only field with its own Copy button

## 10. People and faces

### People list page
- [x] The People page shows a grid of named and unnamed people, without hidden ones
- [~] [fork] The header shows how many people are visible, plus the face count when the peopleStatistics flag is on. Imora: shows the people count and the hidden count, never the face count
- [ ] [fork] An info popover shows face statistics: detected, assigned to visible people, named, assigned to hidden people and unassigned. It closes on an outside click or Escape. Imora: API exists, no UI
- [ ] [fork] The face statistics are hidden while a name search is active. Imora: no face statistics
- [x] More people load as you scroll, with no duplicates
- [ ] Your scroll position and the loaded pages come back when you return to the page
- [~] The "Search people" field searches by name or nickname. The search is stored in the URL and comes back on reload. Imora: the search is not kept in the URL
- [ ] Resetting the search clears it from the URL. Imora: the search is not in the URL
- [~] [fork] A "Filter people by" dropdown offers All, People and Pets, and the choice is saved. Imora: All, People and Pets tabs, the choice is not saved
- [ ] [fork] A "Sort people by" dropdown offers Most photos and Name, and the choice is saved
- [~] The "Show & hide people" button opens the manage page. Imora: "Show and hide people" switches the same grid into a hide mode
- [x] [fork] The toolbar stays visible when the Pets filter finds nothing, so you can switch back
- [x] Empty states read "No people", "No people named "{name}"" or, as a [fork] addition, "No pets"
- [x] Favorite people show a heart badge
- [~] [fork] Pets show a paw badge with their species: dog, cat, bird, horse, sheep, cow, elephant, bear, zebra or giraffe, falling back to "Pet". Imora: paw icon only, no species
- [~] [fork] Clicking a tile opens the person page. A person whose main identity is a space profile opens that profile. Imora: no space profiles
- [ ] You can type a name right on each tile. It saves when you leave the field or press Enter. Imora: names are edited on the person page
- [ ] If the new name matches existing people, a merge suggestion opens with up to 3 of them. Imora: only when renaming on the person page
- [ ] Clearing the name removes it. Imora: only on the person page
- [x] Thumbnails update right away when the server finishes one

### Person tile context menu (on hover or focus, your own people only)
- [ ] Hide person. Imora: from the hide mode or the person page
- [ ] Set date of birth. Imora: on the person page
- [ ] Merge people, which opens the person page in merge mode. Imora: from the person page
- [ ] Favorite or Unfavorite. Imora: on the person page

### Manage people visibility (/people/manage)
- [~] The page shows every person, hidden ones included, with a total count. Imora: a mode of the People page with the people and hidden counts, not a separate page
- [~] Clicking a person switches them between hidden and shown. Nothing is saved until you press Done. Imora: each click saves at once
- [ ] A button cycles through "Hide all people", "Hide unnamed people" and "Show all people"
- [ ] "Reset people visibility" throws away unsaved changes. Imora: changes save at once
- [ ] Done saves everything at once and shows a count toast, with a warning if some changes failed. Imora: changes save one by one, no toast
- [~] Close or Escape returns to /people. Imora: a Done button leaves the mode, Escape does nothing
- [x] More people load as you scroll
- [x] [fork] Pets show a paw badge here too

### Person detail page
- [~] The header shows the thumbnail, the name or "Add a name", the photo count, the face count as a [fork] addition, and "Born on {date}". Imora: no face count, and the birthday is an inline date field with the age
- [~] Clicking the name or thumbnail lets you edit the name, if you are allowed to. Imora: the name is always an editable field, the thumbnail opens the portrait picker, no permission check
- [ ] While you type, up to 5 matching people are suggested. Arrow keys move through them, and picking one opens a merge suggestion
- [ ] Clicking outside or pressing Escape cancels the name edit. Imora: leaving the field saves it
- [x] Saving a name that exactly matches another person offers to merge them. If you say no, only the rename happens
- [~] The back arrow goes to the previous page, or to Explore. Imora: a "People" link always goes to /people
- [ ] Escape clears the selection first, then goes back
- [ ] Opening the page with `?action=merge` starts merge mode
- [~] The person's timeline includes partner photos and, as a [fork] addition, shared space photos. Imora: no partners, and shared spaces fail with a 500
- [ ] [fork] A grouping switcher offers Years, Months and All. It stays at the top and hides while selecting or merging
- [ ] [fork] Clicking a year or month opens a closer grouping
- [ ] [fork] "Add all to album or space" adds every photo of the person
- [ ] If the person is hidden somewhere else, the page goes back

### Person detail menu
- [x] [fork] "Select representative face" is available if you can edit the person
- [x] "Hide person" or "Unhide person" is available if you can edit the person
- [x] "Set date of birth" is available if you can edit the person
- [x] "Merge people" starts merge mode, if you can edit the person
- [ ] [fork] "Separate from grouped person" asks for confirmation, then splits this profile from its identity group. Imora: API exists, no UI
- [x] Favorite or Unfavorite is available only for people who are not from a space

### Person detail selection bar
- [ ] The bar has Create shared link, Select all, Add to album and Favorite or Unfavorite. Imora: the bar only has "Not {name}"
- [~] The menu has Download (named after the person), Fix incorrect match, Change date, Change description, Change location, Archive, Tag (when tags are on and all photos are yours), Set visibility and Delete with undo. Imora: only fix incorrect match, as "Not {name}"
- [ ] The bulk actions are added to the command palette under "Assets"

### Fix incorrect match (unmerge)
- [x] "Create new person" moves the selected faces to a new unnamed person
- [~] You can pick a target person and press "Reassign". Clicking the same person again deselects them. Imora: picking a person moves the faces at once, no separate confirm
- [x] The target list can be searched by name and leaves out the current person
- [~] On mobile the buttons move to a bottom bar. Imora: the same dialog on every screen size

### Merge people selector
- [~] You can pick up to 5 people to merge into this one. Going over shows a limit toast. Imora: no limit
- [x] Clicking a picked person again removes them
- [ ] A "Swap merge direction" button appears when exactly one person is picked
- [ ] If this person has no name and the first pick has one, the direction swaps on its own so the named person is kept
- [ ] [fork] Swapping opens the target person's page, or their space person page for space profiles
- [~] A search box finds people on the server, including hidden people and shared spaces. Imora: filters the loaded list by name, without hidden people
- [ ] A "Sort people by similarity" toggle is available
- [~] Merging asks for confirmation because it cannot be undone, then shows a "Merged N people" toast. Imora: the toast only, no confirmation

### Cross-owner merge safeguards [fork]
- [ ] [fork] A merge that mixes other users' people, or people in a space you cannot edit, shows a strong "Merge people across owners" warning. Imora: merges follow upstream's rule as Gallery's design for adopting upstream's person groups decides, the caller needs a person of their own in every group and other owners' people of those groups merge unless both are named or both have a birth date
- [ ] [fork] When the server does not allow it, a toast says an administrator can enable cross-owner merges. Imora: no cross-owner setting, a stored `mergePeopleAcrossOwners` is ignored
- [ ] [fork] "Not accessible" and "someone else changed it" errors get their own toasts
- [ ] [fork] If you decline or the merge is blocked, you stay in the selector and nothing changes

### Merge suggestion modal
- [x] The modal asks "Are these the same person?" with Yes and No buttons
- [ ] A "Swap merge direction" button is available
- [ ] When several people share the name, you can choose which one to merge into. Imora: the first match is used
- [ ] Yes is focused first. [fork] The merge goes through the cross-owner check and the space merge when needed

### Face suggestions [fork]
- [~] [fork] A banner reads "Faces found that could be {name}" and shows the count and up to 5 face previews. Imora: "N more photos might be {name}. Review" with the count, no previews
- [~] [fork] The banner only shows if you can edit the person, and space people use the space suggestions. Imora: shown whenever suggestions load, no space suggestions
- [ ] [fork] "Not now" hides the banner for about 30 days for that person. It comes back early if more suggestions show up
- [~] [fork] "Review" opens the full photo with the candidate face highlighted, next to the reference face and the candidate crop. Imora: the person's portrait next to a crop of the candidate face, no full photo
- [x] [fork] The review buttons are Same person, Different person and Ignore face, and each one moves to the next suggestion
- [ ] [fork] Review shortcuts: ArrowRight means same person, ArrowLeft means different person, ArrowDown ignores the face, "]" goes to the next suggestion and "[" to the previous one
- [ ] [fork] You can go back and forth, and suggestions you already handled show a "Reviewed" badge
- [~] [fork] A "{current} of {total}" counter tracks progress, each confirmation shows a toast, and the modal says "All suggestions reviewed" and closes when nothing is left. Imora: "N suggestions left", no toast, and "Nothing left to review." without closing
- [~] [fork] The person's counts and thumbnail refresh after a confirmation. Imora: the banner count drops at once, the rest refreshes when the review closes

### Representative face picker [fork]
- [~] [fork] A grid shows the person's faces, with a check on the current one and a spinner while saving. Imora: a ring marks the current face, no saving spinner
- [x] [fork] A "Load more" button shows more faces
- [~] [fork] The picker has loading, error and "No faces found" states. Imora: loading only

### Date of birth modal
- [~] The date picker cannot go past today. The help text says the date is used to show the person's age in each photo. Imora: an inline date field capped at today, no help text
- [~] A Clear button appears when a date is set, and saving shows a "Date of birth saved" toast. Imora: the browser date field clears it, no toast

### Edit faces in the asset viewer
- [~] The "Edit faces" panel lists every face in the photo, with the person or "Unassigned" and a face crop. Imora: a tagging mode labels each face box on the photo ("Unknown" when unassigned), no side list or crops
- [~] Hovering or focusing a face highlights it on the photo. Imora: every face box stays outlined while tagging
- [~] The pencil ("Select new face") reassigns the face, and a reset icon undoes the change. Imora: tapping a face reassigns it at once, no undo
- [~] The trash icon ("Delete face") removes the face after confirmation. Imora: "Not a face" in the person picker, no confirmation
- [~] Done applies the changes and shows a toast. Imora: each change applies at once with a "Tagged {name}" toast, Done only leaves the mode
- [x] Escape closes the assign panel first, then the side panel
- [~] The assign panel lists people sorted by how close they are to the face, with hidden people marked. Imora: sorted by closeness, hidden people left out
- [x] The assign panel can search existing people by name
- [x] The assign panel can create a new person from the face
- [~] The create person modal ("Tag face") names a new person for a face box you drew and shows a preview. Imora: a drawn box opens the person picker to pick or name someone, no preview

### Pickers
- [x] The people picker modal ("Select person" or "Select people") has a name filter and single or multiple selection. Nothing in the app opens it

### Imora only
- [x] People tiles and the person picker show each person's photo count
- [x] The person page shows the person's current age next to the birthday
- [x] Immich's person sharing, which Gallery keeps dormant: a person page "Manage access" dialog shares the person with members of your cluster group as viewer, editor or manager, changes or removes a share, and says sharing a person shares no photos
- [x] Shared people show who shared them and with whom, and the names the other owners gave them
- [x] The same human is one card however it reaches you: your own person, one shared with you and one from a merge sit on one identity
- [x] The People page selects several people to share, hide, show or delete your copies, shares all your people at once, and filters people shared by you, with you or by a given user. Cards of shared people carry a small shared mark
- [x] Name and birth date edits follow the "update everyone with shared access" or "only me" preference

## 11. Search

### Search results page (/search)
- [x] Results come from a JSON `query` parameter in the URL. The page uses smart search when there is a text query or a query photo, and metadata search otherwise
- [~] Smart search requests include your interface language. Imora: sends the browser language
- [x] Results cover timeline photos only unless the search asks for other visibility, so archived and locked photos are left out by default
- [~] More results load as you scroll, shown in a grid grouped by date. Imora: justified rows in ranked order, not grouped by date
- [x] An empty search shows "No results" with the hint "Try a synonym or more general keyword", and a spinner shows while loading
- [~] Filter chips cover dates, in archive, favorite, not in any album, in any album, media type, context, city, country, state, camera make, model, lens, people, tags, file name, path, description, query photo and OCR. Imora: no path chip
- [~] People chips show names ("No name" when unnamed), tag chips show values ("Untagged" when empty), and the rating chip shows stars. Imora: no "Untagged"
- [x] The "Remove filter" button on a chip drops that filter and searches again
- [ ] The back arrow goes to the previous page. From People it goes to Photos, and from Albums it goes to Explore
- [x] Your scroll position comes back after closing a photo
- [ ] [fork] A notice reads "Use ⌘K to search." with an "Open palette" button
- [~] The selection bar has create shared link, select all and add to album. Imora: share, add to album and download, no select all
- [ ] When all selected photos are yours, the bar adds favorite and a menu with Add to album, Download, Rotate, Change date, Change description, Change location, Archive, Set visibility, Tag (when tags are on), Delete, Regenerate thumbnail, Refresh metadata and Transcode video
- [ ] When some selected photos are not yours, only Download is offered. Imora: the same bar whoever owns the photos
- [~] Deleted or hidden photos leave the results right away, and undoing a delete runs the search again. Imora: photos trashed from the viewer leave the results, the undo restores them without running the search again
- [~] Archiving removes photos from results that are filtered to another visibility. Adding photos to an album removes them from "not in any album" results. Imora: archiving does, adding to an album does not
- [ ] [fork] The bulk actions are added to the command palette under "Assets", along with the selection commands

### Searching inside a page [fork]
- [ ] [fork] Search stays on the page on /photos, /recently-added, album pages, space pages, space photos and space albums, using `?q=` and `?sort=`. Imora: every search opens /search
- [ ] [fork] Results can be sorted by Relevance, Newest first or Oldest first. Relevance is the default while searching and Newest first otherwise
- [~] [fork] Filter panel choices are saved in the page URL. Imora: on /search only, inside the `query` JSON
- [ ] [fork] A sort dropdown next to the navbar search field offers Relevance only while you are searching, and shrinks below lg width
- [ ] [fork] Smart search results replace the timeline while you search, and start after a short pause in typing
- [~] [fork] Results load 100 at a time with "load more" and no duplicates. Imora: on /search, pages load as you scroll and duplicates are dropped
- [~] [fork] The search runs again when the query, filters, sort or language change, and old results clear right away. Imora: on /search, when the terms change, no sort
- [~] [fork] Smart search can be limited to one space or one album. Imora: /search honours an album filter in the URL, nothing in the UI sets it, no spaces
- [~] [fork] Filters that work together with a text search: people, city, country, camera make, model, lens, state, album, owner, OCR, tags, rating, media type, favorite, in or not in album, sort and dates. Description and file name filters cannot be combined with a text search. Imora: on /search, no owner or sort filter, and only one text mode at a time
- [~] [fork] While you search, the filter panel only suggests values found in the results. Imora: on /search, through the smart search facets
- [~] [fork] Filter panel choices are turned into search filters. Imora: on /search only
- [ ] [fork] The "Search here" button on album and space timelines opens the palette limited to that page
- [ ] [fork] An "Add all N results to..." button appears in the grouping bar when there are results
- [ ] [fork] "Add all" asks for an album or space, collects every result ("Preparing assets...") and adds them. It works on photos, albums, archive, favorites, map, people, spaces and space albums
- [ ] [fork] You can select every search result, and results update right after bulk actions

### Upstream search bar and filter modal (kept in the code but never shown)
- [ ] Nothing in the fork loads the upstream search bar, history and filter modal. Imora: no such bar either, the palette and the /search filter panel cover it
- [~] Unused: search bar shortcuts Ctrl+K, Escape, arrows, Enter and Alt+ArrowDown. Imora: the palette handles Ctrl+K, Escape, arrows and Enter, no Alt+ArrowDown
- [~] Unused: recent searches, up to 5, with remove and "Clear all". Imora: up to 6 in the palette with Clear, no single remove
- [~] Unused: text search modes Smart, Filename, Description, Full path and OCR. Imora: no Full path mode
- [x] Unused: people filter with "See all people"
- [~] Unused: location filter by country, state and city. Imora: country and city, no state
- [~] Unused: camera filter by make, model and lens. Imora: make and model, no lens
- [~] Unused: date filter with This year, Last year and a custom range that checks the order. Imora: custom range only, no order check
- [x] Unused: media type All, Image or Video
- [x] Unused: display options Not in album, Archive and Favorites
- [x] Unused: rating filter, when ratings are on
- [~] Unused: tags filter with Untagged. Imora: no Untagged

### Imora only
- [x] The search page header and the filter panel show the total number of matching photos

## 12. Command palette (global search) [fork]

### Opening and layout
- [~] [fork] The palette is available everywhere in the app and needs the server's search feature to be on. Imora: everywhere once signed in, without checking the feature flag
- [~] [fork] Ctrl+K, or Cmd+K on Apple devices, opens and closes the palette. Imora: opens it only
- [~] [fork] `/` or Shift+`/` opens the palette when you are not typing in a field. Imora: `/` only
- [ ] [fork] On xl screens the navbar field shows results in a dropdown, which closes on an outside click or Escape. Tapping it on a touch screen opens the full palette instead. Imora: the header button always opens a modal
- [x] [fork] Below xl, a magnifier button opens the palette
- [~] [fork] A ⌘K or Ctrl+K hint shows in the field, but not on touch screens. Imora: a `/` hint on sm screens and up
- [~] [fork] The placeholder reads "Search Gallery: try @ for people, # tags, / albums, > pages", and input is limited to 256 characters. Imora: the placeholder describes the current mode, no prefixes and no length limit
- [ ] [fork] On a searchable page the palette starts with the page's current query. After you submit, the next opening starts empty. Imora: always starts empty
- [~] [fork] The palette closes when you move to another page, but not when only the sort changes. Imora: it closes when a result is opened
- [ ] [fork] The clear button empties the text, or closes the palette when it is already empty
- [ ] [fork] On lg screens and up, a preview of the highlighted result shows beside the list
- [ ] [fork] A loading shimmer only appears when a search takes longer than 200 ms
- [ ] [fork] Screen readers hear the result counts and the active scope
- [~] [fork] The footer shows the "@ # / >" hint and a keyboard shortcuts button. Imora: the footer lists the arrow, Enter, Tab and Escape keys

### Keyboard shortcuts in the palette
- [ ] [fork] `?` opens the keyboard shortcuts help
- [~] [fork] Escape cancels a pending confirmation first, then clears the text, then closes the palette. Imora: Escape closes the palette at once
- [~] [fork] Ctrl+/ switches between the Smart, Filename, Description and OCR modes. Imora: Tab and Shift+Tab switch modes
- [~] [fork] ArrowUp and ArrowDown move through results, and Home and End jump to the first or last one. Imora: arrows only, and they wrap around
- [x] [fork] Enter runs the top "Search for ..." row when nothing else is highlighted
- [ ] [fork] Enter on an empty field clears the current page search, when there is one
- [ ] [fork] Delete or Backspace on an empty field removes the highlighted recent entry
- [ ] [fork] ArrowUp, ArrowDown and Enter pick a suggestion while you type a person, tag, country or city filter. Imora: no typed filters

### Search modes
- [~] [fork] You can choose Smart, Filename, Description or OCR. The modal shows them as a row of buttons and the navbar field as a menu that works with arrows, Home, End, Enter and Escape. Imora: the row of buttons (OCR is called Text), no navbar menu
- [x] [fork] The chosen mode is remembered on your device
- [ ] [fork] The mode control is dimmed while a prefix like @ or # is in use. Imora: no prefixes
- [ ] [fork] When the machine learning service is down, Smart is dimmed and the palette says "Smart search is unavailable" with a "Try Filename mode" button. This can also kick in during a session after a timeout or error
- [~] [fork] A Filename, Description or OCR search adds a text filter to the current page, or opens /photos. Imora: opens /search with that text filter
- [~] [fork] A Smart search adds `?q=` to the current page, opens `/map?q=` on the map when no filters are set, or opens /photos. Imora: opens /search
- [ ] [fork] Changing the mode only reruns the photo results. Imora: no live photo results

### Prefixes
- [ ] [fork] `@` shows only people. On its own it lists people, favorites first, then by name
- [ ] [fork] `/` shows only albums and spaces. On its own it lists recent albums and spaces
- [ ] [fork] `>` shows only pages and commands. On its own it lists all of them in alphabetical order

### Result sections
- [ ] [fork] Photos: the top 5 results from smart or text search, shared spaces included, from the first character typed. Text modes add "See all results". Imora: no live photo results, Enter opens /search
- [~] [fork] People: the top 5 named people, shared spaces included, after 2 characters. Imora: the top 4
- [x] [fork] Places: the top 3 places, after 2 characters
- [~] [fork] Albums: the top 5 of your own and shared albums, with a "Shared" badge and item count. Imora: the top 3 with item count, no "Shared" badge
- [ ] [fork] Commands: loose matches on the name and description
- [ ] [fork] Navigation, grouped under System Settings, Admin and Navigation
- [~] [fork] Sections always come in this order: Top result, Photos, Albums, Spaces, People, Places, Tags, Commands, Navigation. Imora: fixed order of search row, people, places, albums, tags, without section headings
- [ ] [fork] A "See all N" link appears when a section has more matches than it shows
- [ ] [fork] Each section can say "Search is slow, results may be incomplete" (after 15 seconds) or "Couldn't load X. Retry"
- [~] [fork] Searching starts after a short pause in typing (150 ms). Imora: 180 ms, for people and places only
- [ ] [fork] A command or page becomes the top result when you almost type its full name (3 characters or more). Otherwise the top row is "Search for "query"". Imora: the top row is always the search row
- [x] [fork] The top result is highlighted so Enter runs it, until you move away with the arrows

### Opening results
- [ ] [fork] A photo opens in the viewer. Imora: no photo results
- [~] [fork] A person adds a person filter to the current page. A space person filters in place only on their own space's timeline, and otherwise opens /photos. Imora: opens /search filtered by that person
- [~] [fork] A place adds a city filter, or centers the map on it on /map. Imora: opens /search filtered by that city
- [~] [fork] A tag adds a tag filter to the current page. Imora: opens /search filtered by that tag
- [~] [fork] An album opens. If it is gone, a toast says "Album no longer available" and the recent entry is removed. Imora: the album opens, albums are not kept as recents
- [ ] [fork] A navigation entry opens its page

### Previews (lg screens and up)
- [ ] [fork] Photo: a large image, date, city, camera, aperture and exposure, and an Open button
- [ ] [fork] Person: their face, photo count, 4 recent photos and "Open person page"
- [ ] [fork] Place: up to 4 photos, or "No photos here yet"
- [ ] [fork] Album: cover, item count, "Shared" label and Open
- [ ] [fork] With nothing highlighted, the preview reads "Select a result to preview"

### Recents and quick links
- [~] [fork] When the field is empty, up to 20 recent entries show: searches, photos, people, places, tags, albums, spaces and pages. They are saved on your device for each user. Imora: up to 6 recent searches (people, places and tags are kept as searches), per browser, not per user
- [ ] [fork] Each recent entry has a "Remove from recents" button. Imora: only a Clear button for all of them
- [ ] [fork] Recent pages you can no longer open and recent photos that were deleted are removed automatically
- [~] [fork] A recent search runs again when chosen, and any other recent entry opens its target. Imora: every recent is a search and runs again
- [~] [fork] With no recents, a "Quick links" list appears with the hint "Start typing: photos, people, places, tags.". Imora: a hint line only, no quick links

### Commands
- [ ] [fork] Toggle theme
- [ ] [fork] Upload photos or videos. Imora: needs upload
- [ ] [fork] New album
- [ ] [fork] Sign out
- [ ] [fork] Keyboard shortcuts
- [~] [fork] Clear recent palette entries. Imora: a Clear button above the recents, not a command
- [ ] [fork] Admins only: run thumbnail generation, metadata extraction, smart search, face detection or face recognition. Each shows a "Started" toast. Imora: runs no jobs
- [ ] [fork] Admins only: pause all queues, resume all queues and clear failed jobs. Imora: runs no jobs
- [ ] [fork] On an album page, the owner and editors get "Rename this album"
- [ ] [fork] On an album page, the owner gets "Share this album"
- [ ] [fork] On an album page, "Download this album" is available
- [ ] [fork] On an album page, members who are not the owner get "Leave this shared album", which needs confirmation
- [ ] [fork] On an album page, the owner gets "Delete this album", which needs confirmation
- [ ] [fork] With photos selected: add to an album, add to a space, add to this space, add to favorites and archive
- [ ] [fork] With photos selected: "Delete selected" moves them to trash, or deletes them for good after confirmation, and offers Undo. It only applies to photos you own
- [ ] [fork] Commands that delete or remove things need a second Enter. The row turns red and reads "Press Enter again to confirm · Esc to cancel"
- [ ] [fork] Which selection commands appear depends on who owns the photos and your role in the album or space
- [ ] [fork] Album, space, photos, archive, tags and search pages tell the palette what is open and selected

### Navigation targets
- [ ] [fork] User pages: Photos, Albums, People, Tags, Map (when on), Sharing, Spaces, Trash (when on), Favorites, Archive and Memories
- [ ] [fork] Admin pages: Users, External libraries, Queues, Server stats and Maintenance
- [ ] [fork] Direct links to each admin settings section: authentication, backup, image, integrity checks, job, external library, logging, machine learning, classification, location, memories, metadata, nightly tasks, notifications, server, storage template, storage usage, theme, trash, user settings, version check and video transcoding
- [ ] [fork] Pages and commands match loosely on their translated name and description, and update when the language changes

### Typed filters (`key:value` in the palette)
- [ ] [fork] `person:` (or `people:`) filters by person. It can be used more than once and matches part of the name, ignoring case
- [ ] [fork] `tag:` (or `tags:`) filters by tag. It can be used more than once and matches part of the tag
- [ ] [fork] `from:` sets the start date. It takes YYYY, YYYY-MM or YYYY-MM-DD and starts at the beginning of that period
- [ ] [fork] `to:` sets the end date. It takes YYYY, YYYY-MM or YYYY-MM-DD and ends at the end of that period
- [ ] [fork] `city:` filters by city, ignoring case, and is narrowed by `country:` when both are used
- [ ] [fork] `country:` filters by country, ignoring case
- [ ] [fork] `camera:` matches part of a camera make or model
- [ ] [fork] `type:` takes photo, photos, image, images, video or videos
- [ ] [fork] `favorite:` takes true, yes or 1, or false, no or 0
- [ ] [fork] `rating:` takes a whole number from 1 to 5
- [ ] [fork] Filter names ignore case, and double quotes allow spaces, as in `person:"Jane Doe"`
- [ ] [fork] Any other text is the search text. Web addresses containing `://` are treated as plain text
- [ ] [fork] Error messages cover an unknown filter, an empty value, a bad date, a start after the end, a bad rating, type or favorite value, a filter used twice that allows only one, a missing closing quote, escaped quotes, no match and several matches
- [ ] [fork] Each filter shows as a colored token under the field: recognized, pending, resolved or error
- [ ] [fork] A "Search filters" panel lists the problems that stop the search from running
- [ ] [fork] When a person, tag or camera matches several entries, a "Choose filter value" panel lets you pick one
- [ ] [fork] Typing `person:`, `tag:`, `country:` or `city:` suggests up to 5 matches with "Use as filter". Picking one fills in the filter and adds quotes when needed
- [ ] [fork] A typed search opens the current page or /photos with the filters applied. Names are remembered for the session, so chips show names and the palette shows what you typed when reopened
- [ ] [fork] While typed filters are present, commands and pages are never promoted to the top result

### Imora only
- [x] Tab and Shift+Tab cycle through the search modes without leaving the field

## 13. Utilities

### Utilities menu
- [~] "Organize your library" group: Review duplicates, Review large files, Manage geolocation, Workflows. Imora: no Workflows entry
- [ ] Download group: Obtainium configurator and App download links
- [ ] The utility pages are also available as command palette entries

### Duplicates
- [x] Title shows the duplicate group count; groups are paged via `?index=`
- [x] First, Previous, Next and Last buttons with an "N / total" indicator
- [x] Left and Right arrows move between groups
- [x] "Deduplicate all" keeps the suggested assets and trashes the rest in every group after confirmation; it deletes permanently when trash is off
- [x] "Keep all" dismisses every duplicate group after confirmation
- [ ] Keyboard button opens the duplicate-specific shortcuts modal
- [~] Description text links to the docs; empty state reads "No duplicates found". Imora: the description has no docs link, and the empty state reads "No duplicates were found."
- [x] Suggested keep assets are preselected, or the first asset when there is no suggestion
- [x] "Select keep all" and "Select trash all" buttons
- [x] Resolve button reads "Keep all", "Trash all" or "Trash N" depending on the selection; permanent delete asks for confirmation when trash is off
- [x] Stack button, enabled when exactly one asset is kept; it stacks the group and clears the duplicate flag
- [x] Click a card to toggle Keep or To trash, shown as a green or red chip
- [~] Card badges: favorite heart, External library, and stack count. Imora: no External library badge
- [~] Magnifier button opens the asset viewer with navigation and random within the group. Imora: no random
- [x] Only metadata that differs across the group is shown: file name, path, size, resolution, dates, time zone, location, GPS, camera, lens, exposure, description, rating, orientation, projection
- [x] "Show N more fields" or "Show less" after the first 5 differing rows
- [~] An albums row is always shown: album name or "in N albums" with the list as a tooltip. Imora: no tooltip listing the albums
- [x] Shortcut a: select all to keep
- [x] Shortcut s: view the first asset
- [x] Shortcut d: unselect all
- [x] Shortcut Shift+c: resolve
- [x] Shortcut Shift+s: stack

### Large files
- [x] Grid of the largest assets with thumbnail, file name and size
- [ ] External library badge; hover tooltip shows the asset JSON
- [~] Click opens the asset viewer with next, previous and random, all addressable by URL. Imora: no random
- [x] Trashing in the viewer moves to the adjacent asset and removes the item from the grid
- [ ] Empty state: "No assets to show"

### Geolocation
- [x] Timeline in selection mode, including partner assets, with a GPS chip showing the city or a red "GPS missing" chip. Imora: the red chip reads "No GPS"
- [x] Other users' assets are dimmed and not selectable or updatable
- [x] Clicking an asset that has GPS copies its coordinates as the selected point, with a flash animation
- [x] Shift+click selects assets
- [x] Clicking an own asset without GPS toggles its selection
- [x] Header shows the selected coordinates, or "None"
- [x] "Choose on map" opens the point picker modal
- [~] Point picker: place search with 5 suggestions and arrow key navigation. Imora: no arrow key navigation
- [x] Point picker: typing "lat, lng" in the search jumps straight to those coordinates
- [x] Point picker: click the map to drop a pin
- [x] Point picker: manual latitude and longitude inputs
- [x] Point picker remembers the last picked point as the next center
- [x] "Unselect all" button, and Escape clears the selection
- [x] "Apply (N)" confirms, warning when some assets already have a location, then updates own assets and refreshes the thumbnails
- [ ] `/utilities/geolocation/photos/:id` redirects to the asset view

Notes from the Gallery inventory, not scored:
- There is no date filter on the geolocation page in this source, even though the brief listed one.
- The shortcuts modal lists Ctrl+Shift+K for search filters, but nothing in the code handles that key.
- The $25 and $100 purchase cards are never rendered.
- The Obtainium link still uses upstream's `app.alextran.immich` app id and the "Immich" name.
- I could not always tell from the code alone whether something is fork-only. The API key "Rotate" action, the "Manage OAuth account" button, the "Crop faces from photo" setting and screencast mode are left unmarked for that reason.

## 17. Fork concepts: pets, classification, face identity

### Other fork concepts found by tree search

#### Pets and species
- [~] [fork] People page type filter dropdown "Filter people by": All, People, Pets (paw icon). It filters on the server and is remembered in the people view settings. Imora: All, People and Pets tabs filter on the server, the choice is not remembered
- [ ] [fork] The saved People/Pets choice is applied on the first load, so there is no flash of the unfiltered list. Imora: the choice is not saved
- [x] [fork] "No pets" empty state when the Pets filter matches nothing. The filter controls stay visible so you can switch back to All
- [~] [fork] Paw badge on pet person tiles, labelled with the species or "Pet". Imora: a paw icon next to the name, no species label
- [ ] [fork] Paw badge on pets in the asset viewer detail panel's people list
- [x] [fork] Paw badge on pets in the show and hide people modal
- [ ] [fork] Translated species labels: dog, cat, bird, horse, sheep, cow, elephant, bear, zebra, giraffe. Any other species shows the raw value
- [x] [fork] Admin ML settings "Pet detection" section: enable switch, model select (includes "rfdetr-small (slower, better with small pets)") and a minimum score. Imora: on the Machine learning settings page
- [x] [fork] Admin ML settings "Pet recognition" section: enable switch, model select (pet-recognition-small, base (recommended) or large), max distance and min faces. Imora: on the Machine learning settings page
- [x] [fork] Warning "requires detection" when pet recognition is on but pet detection is off. Imora: a Needs pet detection hint under the switch
- [ ] [fork] Changing the pet recognition model asks for confirmation first, because it resets recognition results
- [x] [fork] Admin queues "Pet detection" and "Pet recognition" with descriptions. The Pet recognition queue offers "Reset" and "Missing". Imora: both queues, with descriptions, and Pet recognition offers Reset and Missing

#### Auto-classification
- [x] [fork] "Classification settings" section in admin system settings: "Manage classification categories for automatic photo tagging". Imora: the Auto-classification settings page
- [~] [fork] Category list shows the name, the prompt count and the similarity label (loose, normal or strict), with an enable switch per category. Imora: each category is an editable card with its name and an Enabled switch, no prompt count or similarity label
- [~] [fork] "Add category" and edit (pencil) open an inline form: name, prompts (one per line), similarity slider with a live value and label, action, face exclusion, enabled switch, Cancel and Save. Imora: Add category appends a card that is always open, with name, prompts, a similarity number without the label, action, face exclusion and enabled; the section's Discard and Save stand in for Cancel and Save
- [x] [fork] Action options: "Tag only" or "Tag and archive"
- [x] [fork] Face exclusion options: Off, Any assigned face, Named people, Named visible people
- [ ] [fork] Making the similarity stricter on save asks whether to rescan now
- [~] [fork] Delete a category, with a toast. Imora: Delete removes the card, and the change is saved with the section's Save
- [~] [fork] "Scan All Libraries" button, with a confirm, runs the classification scan. Imora: Scan all libraries runs the scan without a confirm
- [ ] [fork] The whole form is disabled when the config comes from a config file
- [x] [fork] "Auto-Classification" queue with its own concurrency in Job settings, and "All" or "Missing" buttons in the queues panel. Imora: the Jobs settings page and the queues page
- [ ] [fork] Classification settings are reachable from the command palette navigation

#### Face identity, suggestions and space face jobs
- [ ] [fork] Admin "Create job" modal adds manual jobs: Face identity backfill, Face suggestion maintenance, Space person metadata backfill. Imora: needs background jobs, intentionally left out
- [ ] [fork] Queue job labels for shared space face matching, people dedup, identity reconciliation, metadata propagation, personal and space face suggestion scans. Imora: needs background jobs, intentionally left out
- [~] [fork] Face suggestion review modal: reference and candidate face crops, a progress counter, "Same person", "Different person", "Ignore face", previous and next. Imora: the person page dialog shows the portrait and the face crop, how many are left, and Yes, No and Skip, with no previous or next
- [ ] [fork] Face suggestion review keys: ArrowRight confirms (same), ArrowLeft dismisses (different), ArrowDown ignores, "]" goes to the next face, "[" to the previous. Imora: no keyboard shortcuts in the review dialog
- [x] [fork] Suggestion banner and review modal on the personal person page, alongside the space one
- [~] [fork] Face statistics popover on the People page: detected faces, assigned to visible people, named visible people, assigned to hidden people, unassigned. Imora: the API answers /people/face-statistics, no popover

#### Map clusters
- [~] [fork] Clicking a map cluster opens a side timeline panel with its photo count, a menu and selection actions. Imora: the panel has no photo count, menu or selection actions
- [ ] [fork] The cluster panel recomputes from the current markers when filters change, so it can grow as well as shrink

#### Views, recently added and sidebar
- [x] [fork] "Recently added" page, with a sidebar toggle in the Features settings
- [ ] [fork] "Recently added" has its own filter options. Imora: no filter panel on recently added

#### Cast, heatmap, Obtainium (checked, mostly upstream)
- [ ] Google Cast button in the navigation bar, asset viewer and album pages, a "Cast" feature setting and a Cast setting in onboarding. This is upstream Immich
- [ ] [fork?] Calendar heatmaps of uploads per day and photos taken per day in account usage statistics (large screens only), and an uploads heatmap on the admin user page. Imora: no calendar heatmap routes

## 18. Administration

### General administration

Legend: **[fork]** means the feature is Noodle Gallery specific. I marked it only when the code says so, or when it depends on something only the fork has (spaces, pets, S3 backend, classification). **[fork?]** means it is probably fork specific but I can't confirm that from this source alone. It may also exist in recent upstream Immich.

#### Admin shell, navigation and redirects
- [~] Admin area requires an authenticated admin, and the system config is loaded for every admin page. Imora: the API refuses non admins, the web app has no route guard and loads the config only on the pages that need it
- [x] `/admin` redirects to System Settings
- [x] Legacy `/admin/jobs-status` redirects to Job Queues
- [x] Legacy `/admin/user-management` redirects to Users
- [x] Admin sidebar link: Users
- [x] Admin sidebar link: Job Queues
- [x] Admin sidebar link: Face cleanup [fork]
- [x] Admin sidebar link: Settings
- [x] Admin sidebar link: Maintenance
- [x] Admin sidebar link: Storage Migration, with a hardcoded English label [fork]
- [x] Admin sidebar link: Server Stats
- [x] Sidebar footer shows the bottom info block
- [ ] Page header with breadcrumbs, separated by a slash icon. Imora: no breadcrumbs
- [~] Header action buttons shown inline on desktop and hidden when their condition fails. Imora: only a New user button
- [ ] Header actions collapse into a "..." context menu on mobile
- [~] Optional footer action bar pinned below the scroll area [fork?]. Imora: the settings pages have a sticky Save bar at the bottom
- [~] AdminCard: titled card with an icon and an optional header action button. Imora: sections are titled cards without icons or header actions
- [ ] Command palette entries for every admin page: users, libraries, queues, server stats, maintenance
- [ ] Command palette entries for every system settings accordion; each one deep links through `?isOpen=<key>`

#### Users: list
- [~] Users table with columns Name (links to the detail page), Email and Has quota. Imora: a list with avatar, name, email and usage, each row opens the detail page
- [x] Quota column shows the quota size in bytes, or an infinity icon when unlimited
- [~] Deleted (pending removal) users are listed and highlighted as red rows. Imora: deleted users are dimmed with a red Removed on chip
- [~] Email and quota columns hide on narrow screens. Imora: rows truncate on narrow screens instead of hiding columns
- [~] Per-user context menu: Details, Edit, Reset password, Reset PIN code, Delete. Imora: inline Edit, Reset password, Reset PIN code and Delete buttons, the row itself opens the details
- [~] Header action "Create user", shortcut Shift+N. Imora: a New user button, no shortcut
- [ ] "Users" command palette provider with the Create action
- [~] List updates live on user create, update, delete, restore and permanent removal events. Imora: reloads after its own changes and on gallery's on_user_delete event only

#### Users: create (modal at /admin/users/new)
- [x] Email field, required
- [x] "Send welcome email" switch, on by default, shown only when email notifications are enabled
- [~] Password field; required unless OAuth is enabled. Imora: always optional, with a hint about single sign-on
- [ ] Confirm password field with a "Password does not match" check
- [x] "Require user to change password on first login" switch, on by default
- [x] Name field, required
- [x] Quota Size (GiB) number field; empty means unlimited
- [ ] Warning when the quota is larger than the server disk size. Imora: no /server/storage route
- [x] "Admin User" switch
- [~] Create button, disabled while the passwords mismatch or while submitting; on success it goes to the new user's detail page. Imora: disabled only while submitting, it closes the dialog and reloads the list

#### Users: detail page
- [~] Breadcrumbs User Management > user name. Imora: a back link to Users
- [x] Invalid or unknown user id redirects back to the users list
- [x] "This user has been deleted" danger alert for deleted users
- [x] Avatar, name heading and "Admin User" badge
- [x] Stat cards: Photos, Videos, Storage space used
- [x] Profile card: name, email, created at, updated at, ID
- [~] Features card, read-only check or cross for each user preference: Email notifications, Folders, Memories, People, Star rating, Shared links, Supporter badge, Tags, Google Cast. Imora: Memories, People and Shared links, the preferences of features it has
- [x] Storage Quota card: meter showing "{used} of {available} used", turning warning at 80% and danger at 95%, or "Unlimited"
- [x] Authorized Devices card listing the user's sessions, read-only with no logout button
- [x] Uploads calendar heatmap with per-day upload counts [fork?]
- [x] Header actions: Reset password, Reset PIN code, Edit, Restore, Delete
- [ ] "User" command palette provider with the same actions
- [x] Leaves the page automatically when the viewed user is permanently deleted

#### Users: edit (modal at /admin/users/[id]/edit)
- [x] Email field, required
- [x] Name field, required
- [~] Quota Size (GiB) number field; empty means unlimited; warns when larger than the disk. Imora: no disk size warning
- [x] Storage label text field
- [ ] Note linking to the Storage Template Migration job, to apply a label to old assets
- [x] "Admin User" switch, hidden when editing yourself

#### Users: actions and modals
- [x] Reset password: a confirm dialog, then a random 16-character temporary password is generated and "must change password" is set
- [x] Reset password is hidden for your own account
- [x] Password reset success modal shows the temporary password, a copy-to-clipboard button and instructions
- [x] Reset PIN code: a confirm dialog clears the user's PIN, then a success toast
- [~] Delete user: hidden for yourself and for already deleted users; Backspace shortcut. Imora: hidden for yourself and for deleted users, no Backspace shortcut
- [x] Delete modal: soft delete scheduled after the configured delay, shown in days
- [~] Delete modal: "Queue user and assets for immediate deletion" force checkbox. Imora: the API takes force, the dialog does not offer it, gallery erases the account later
- [ ] Force delete shows a danger warning and requires typing the user's email; the button becomes "Permanently delete"
- [~] Restore user: shown only for deleted users; its tooltip gives the scheduled removal date. Imora: Restore is shown only for deleted users, the removal date is a chip on the row and in the detail page's alert
- [x] Restore confirmation modal
- [x] Toasts on success and error for create, update, delete and restore
- [~] User-side "Reset PIN code" modal: needs the current password when password login is enabled, otherwise tells the user to contact an admin. This is used from user settings, not the admin area. Imora: user settings remove the PIN with the current PIN, no reset with the password

#### Job queues: overview page (/admin/queues)
- [x] Polls queue status every 3 seconds and keeps the last 30 snapshots
- [x] Header action "Resume N paused jobs", shown only when queues are paused; its tooltip lists them
- [~] Header action "Create job", Shift+N. Imora: no shortcut
- [x] Header action "Manage Concurrency", which opens System Settings on the Job accordion
- [x] Queue card: title (links to the queue detail page), chart icon button, description
- [~] Queue card: "Paused" (orange) or "Active" (green) top badge. Imora: badges next to the title
- [x] Queue card: "N failed" badge whose close button clears the failed jobs
- [x] Queue card: "N delayed" badge
- [x] Queue card: Active and Waiting counters, where waiting includes paused and delayed
- [x] Queue card: per job type breakdown table (Job type, In progress, Queued), capped at "1000+", with a "Sampled from first N jobs" note [fork]
- [~] Friendly job type labels such as Shared space face matching, Shared space people dedup, identity reconciliation, metadata propagation, face identity backfill, face suggestion maintenance, personal and shared-space face suggestion scan, and pet recognition [fork]. Imora: the labels of the jobs it runs, shared space jobs are split at their capitals
- [x] Button when a queue has waiting jobs: Clear
- [x] Button when a queue is running: Pause, or Resume when paused
- [x] Buttons when a queue is idle: All (force), Refresh (where available) and Missing, or a single start button
- [x] A greyed "Disabled" button when the feature behind the queue is turned off
- [x] Toast "Cleared jobs for: X" after Clear; an error toast when a command fails

#### Job queues: each visible queue and its buttons
- [x] Generate Thumbnails: All, Missing
- [x] Extract metadata: All, Missing
- [x] Sidecar metadata: Sync, Discover; disabled without the sidecar feature
- [x] Smart Search: All, Missing; disabled without smart search
- [x] Duplicate Detection: All, Missing; disabled without duplicate detection
- [x] Face detection: Reset, Refresh, Missing; Reset asks for confirmation because it clears named people
- [x] Facial Recognition: Reset, Missing; Reset asks for confirmation
- [x] People identity maintenance: Start [fork]
- [x] OCR: All, Missing; disabled without OCR
- [x] Pet Detection: Reset, Missing; Reset asks for confirmation because it deletes detected pets [fork]
- [x] Pet Recognition: Reset, Missing; Reset asks for confirmation because it deletes named pets [fork]
- [x] Auto-Classification: All, Missing [fork]
- [x] Transcode videos: All, Missing
- [~] Storage template migration: Start, with a link to the Storage Template settings. Imora: no storage template settings section to link to
- [x] Migration (thumbnail folder structure): Start
- [x] Queues known but not shown as cards: Background Tasks, Search, Notifications, Create Database Dump, Workflows, Editor, Integrity Checks, Storage Backend Migration [fork]

#### Job queues: detail page (/admin/queues/[name])
- [~] Breadcrumbs Job Queues > queue title; an unknown slug redirects to the queues page. Imora: a back link to Job queues, unknown names redirect
- [x] Title with a Paused badge, and the subtitle
- [x] Badges: Active count, Waiting count, Failed count when above zero
- [x] "Jobs over time" live chart with lines for failed, active and waiting over a scrolling time axis
- [x] Header actions: Pause or Resume, Clear, Remove failed jobs (danger)

#### Create job modal
- [~] Searchable combobox "Jobs" with the placeholder "Search jobs..." and a Create button. Imora: a plain select
- [~] Options: Person cleanup, Tag cleanup, User cleanup, Memory cleanup, Memory generation, Create Database Dump. Imora: Person cleanup, User cleanup, Memory cleanup and Memory generation, the others are jobs it does not run
- [x] Options: Check for missing files, Check for untracked files, Check for checksum mismatches [fork?], and their refresh jobs
- [ ] Options: Refresh missing file reports, Refresh untracked file reports, Refresh checksum mismatch reports [fork?]
- [x] Options: Face identity backfill, Face suggestion maintenance, Space person metadata backfill [fork]
- [x] "Job created" toast on success

#### Server stats (/admin/server-status)
- [x] Total usage cards: Photos, Videos, Storage space (TiB with 2 decimals when large)
- [~] Compact stacked version of the totals on mobile. Imora: the cards stack
- [x] User usage detail table: user, photos with size, videos with size, usage / quota with percentage or "(Unlimited)"
- [x] Statistics refresh automatically every 5 seconds
- [~] Stat card with zero-padded odometer-style digits, a unit, a shimmer while loading, an optional tooltip and a footer. Imora: plain digits, a unit and a loading placeholder

#### Storage migration (/admin/storage-migration) [fork]
- [x] Migration direction radio: Disk → S3, or S3 → Disk [fork]
- [x] File type checkboxes, all on by default: Originals, Thumbnails, Previews, Full-size, Encoded Videos, Sidecars, Person Thumbnails, Profile Images [fork]
- [x] Estimate panel: per-type file counts, total files and estimated size; refetched when the direction changes [fork]
- [x] Option "Delete source files after migration" checkbox [fork]
- [x] Option Concurrency slider, 1 to 20, default 5 [fork]
- [~] Start Migration button, disabled while active or when there are no files, with "Migration is currently active" and "No files to migrate" hints [fork]. Imora: starting is refused like gallery without s3, imora has no s3 storage backend
- [x] Status panel polled every 5 seconds: active yes or no, active jobs, waiting, completed, failed, delayed [fork]
- [x] Rollback by batch ID: text input and a Rollback button that reverts the database path changes [fork]

#### Maintenance page (/admin/maintenance)
- [x] Header action "Switch to maintenance mode"
- [x] Integrity Report section with "Check All" (starts all 3 check jobs) and "Refresh" (starts all 3 refresh jobs) [fork?]
- [x] Integrity card: Untracked Files count, with a tooltip description [fork?]. Imora: the description is also shown on the card
- [x] Integrity card: Missing Files count [fork?]
- [x] Integrity card: Checksum Mismatch count [fork?]
- [x] Each integrity card has Check, Refresh and View buttons; the buttons are disabled while their job runs [fork?]
- [x] Integrity queue polled every 2 seconds; the summary reloads when jobs finish [fork?]

#### Integrity report detail (/admin/maintenance/integrity-report/[type]) [fork?]
- [x] Breadcrumbs Maintenance > Integrity Report > report type
- [x] Filename table of the reported file paths
- [x] "Load more" cursor pagination
- [x] Auto reload when an integrity job finishes, polled every 2 seconds
- [x] Header action "Download CSV" of the report
- [x] Header action "Delete All": confirm, then a delete-all job runs for that type
- [x] Row menu: Download the file (untracked and checksum mismatch types only). Imora: a download button on the row
- [x] Row menu: Delete, with a confirmation; the row is disabled while deleting. Imora: a delete button on the row

#### Maintenance mode screen (/maintenance)
- [~] "Temporarily Unavailable" screen with a docs link, shown to everyone while in maintenance mode. Imora: no docs link
- [x] "Currently logged in as {user}" plus an "End maintenance mode" button for an authenticated maintenance user
- [x] The token query parameter is removed from the URL after load
- [x] Restore error output in a scrollable code block, with an "End maintenance mode" button
- [x] "Server is restarting" modal and automatic reload when the server restarts into or out of maintenance mode

#### System settings page: global features
- [ ] "Search settings" bar filters the accordions by title or subtitle
- [~] Each section is a collapsible accordion; open state is kept in the `?isOpen=` URL parameter, so a section can be deep linked. Imora: each section is its own page at /admin/settings/<section>, deep linkable, and gallery's `?isOpen=` links redirect there; no accordions
- [~] Warning "Config is currently set by a config file", and all inputs disabled in that case. Imora: the server refuses saves while IMORA_CONFIG_FILE, Gallery's IMMICH_CONFIG_FILE, is set, the page shows no warning and keeps inputs enabled
- [ ] Action "Copy to Clipboard" of the full config JSON, Shift+C
- [ ] Action "Export as JSON" downloads immich-config.json, Shift+S or Shift+D
- [ ] Action "Import from JSON" uploads a file and saves; hidden when the config file is used; Shift+U
- [~] Per-section Save button, which saves only that section's keys and shows a "Settings saved" toast. Imora: Save sends the whole draft, not only the section's keys, then a Settings saved toast
- [x] Per-section Reset button, back to the last saved values
- [~] Per-section "Reset to default", shown only when that section differs from the defaults. Imora: Reset to defaults is always shown
- [ ] "Unsaved change" indicator on edited fields. Imora: Save is only enabled once the section changed

#### Settings: Authentication
- [~] OAuth sub-accordion with a docs link. Imora: a Single sign-on group, no docs link
- [x] Toggle "Login with OAuth"
- [~] Passkey Login sub-accordion: toggle, passkey domain with an `https://` placeholder, additional domains with add and
  remove, both disabled while passkeys are off. Imora: a Passkeys group whose fields stay enabled
- [x] Button "Unlink all OAuth accounts", with a danger confirmation
- [~] Text: Issuer URL, required. Imora: the field exists, not marked required
- [~] Text: Client ID, required. Imora: the field exists, not marked required
- [x] Text: Client secret
- [~] Select: Token endpoint auth method, client_secret_post or client_secret_basic; only shown with a secret. Imora: always shown
- [~] Text: Scope, required. Imora: the field exists, not marked required
- [~] Text: ID token signed response alg, required. Imora: the field exists, not marked required
- [~] Text: Userinfo signed response alg, required. Imora: the field exists, not marked required
- [x] Text: Prompt, e.g. select_account
- [x] Text: End session endpoint (logout redirect)
- [x] Number: Request Timeout in ms
- [x] Toggle: Allow insecure requests, which disables TLS validation
- [x] Text: Storage label claim
- [x] Text: Role Claim
- [x] Text: Storage quota claim
- [x] Number: Default storage quota in GiB
- [x] Text: Button text
- [x] Text: Account Management URL [fork?]
- [x] Toggle: Auto register
- [x] Toggle: Auto launch
- [~] Toggle: Mobile redirect URI override; turning it on pre-fills `<origin>/api/oauth/mobile-redirect`. Imora: no pre-fill
- [x] Text: Mobile redirect URI, shown when the override is on
- [x] Password Login sub-accordion: toggle "Login with email and password"
- [ ] Saving with both login methods off opens the "Disable login" confirmation, which links to the server commands. Imora: saves without a confirmation

#### Settings: Image
- [~] Thumbnail: Format select, JPEG or WebP; WebP forces progressive off. Imora: picking WebP disables the progressive toggle but does not turn it off
- [x] Thumbnail: Resolution select, 1080p, 720p, 480p, 250p or 200p
- [x] Thumbnail: Quality number, 1 to 100
- [x] Thumbnail: Progressive toggle, JPEG only
- [x] Preview: Format select, JPEG or WebP
- [x] Preview: Resolution select, 4K, 1440p, 1080p or 720p
- [x] Preview: Quality number
- [x] Preview: Progressive toggle
- [x] Full-size: Enable full-size image generation toggle
- [x] Full-size: Format select, JPEG or WebP
- [x] Full-size: Quality number
- [x] Full-size: Progressive toggle
- [x] Toggle: Prefer wide gamut (Display P3 instead of sRGB)
- [x] Toggle: Prefer embedded preview, for RAW files

#### Settings: Integrity checks [fork?]
- [x] Missing files: enable toggle and cron expression
- [x] Untracked files: enable toggle and cron expression
- [x] Checksum files: enable toggle and cron expression
- [x] Checksum files: Time limit number, in ms per run
- [x] Checksum files: Percentage limit number, 0.01 to 1 per run
- [ ] Bug: the Crontab Guru links in this section point at the backup cron expression, not the integrity check's own. Imora: the cron fields have no Crontab Guru links

#### Settings: Job (concurrency)
- [x] Concurrency numbers for Generate Thumbnails, Extract metadata, External Libraries, Sidecar, Smart Search, Face detection, Facial Recognition, Transcode videos, Storage template migration, Migration and OCR. Imora: External Libraries is left out, it is not planned
- [x] Concurrency numbers for People identity maintenance, Pet Detection, Pet Recognition and Auto-Classification [fork]
- [x] Queues that are not concurrency-safe show a locked value of 1 with a tooltip

#### Settings: Logging
- [x] Toggle: Enable logging
- [x] Select: Level, one of Fatal, Error, Warn, Log, Debug, Verbose

#### Settings: Machine Learning
- [x] Toggle: Enable machine learning, the master switch
- [x] URL list: several ML server URLs tried in order, with "Add URL" and a remove button per extra URL
- [x] Availability checks: enable toggle, check interval in ms, request timeout in ms
- [x] Smart Search: enable toggle
- [~] Smart Search: CLIP model name text, with a Hugging Face link. Imora: the hint names Immich's Hugging Face collection, without a link
- [x] Smart Search: Max search distance number, 0 to 2 [fork?]
- [x] Duplicate Detection: enable toggle and Maximum detection distance, 0.001 to 0.1
- [x] Facial Recognition: enable toggle
- [x] Facial Recognition: model select, one of antelopev2, buffalo_l, buffalo_m, buffalo_s
- [x] Facial Recognition: Minimum detection score, 0.1 to 1
- [x] Facial Recognition: Maximum recognition distance, 0.1 to 2
- [x] Facial Recognition: Enable face suggestions toggle; turning it on scans the library; it works even with the ML master switch off [fork]
- [~] Facial Recognition: Suggestion max distance, automatically kept above the recognition distance [fork]. Imora: the field is there and the server derives the band like gallery when it is unset, but the page does not raise it when it is at or below the recognition distance
- [x] Facial Recognition: Minimum recognized faces
- [x] OCR: enable toggle
- [x] OCR: model select, one of PP-OCRv5_server; PP-OCRv5_mobile; or the mobile variants English, Greek, Korean, Latin, East Slavic, Thai
- [x] OCR: Minimum detection score, Minimum recognition score, Maximum resolution
- [x] Pet Detection: enable toggle [fork]
- [x] Pet Detection: model select, rfdetr-nano or rfdetr-small [fork]
- [x] Pet Detection: Minimum detection score [fork]
- [x] Pet Recognition: enable toggle, with a warning when pet detection is off [fork]. Imora: a Needs pet detection hint under the switch
- [x] Pet Recognition: model select, pet-recognition-small, base or large [fork]
- [x] Pet Recognition: Maximum recognition distance and Minimum recognized faces (1 to 1000) [fork]
- [ ] Saving a changed pet recognition model asks to confirm, because it deletes pet people and reprocesses everything [fork]

#### Settings: Auto-Classification [fork]
- [~] Category list showing name, action badge, face exclusion badge, prompt count and similarity label [fork]. Imora: each category is an editable card with its name, without badges, prompt count or similarity label
- [x] Empty state "No classification categories yet" [fork]. Imora: worded No categories yet
- [~] Add Category button opens the New Category form [fork]. Imora: Add category appends an empty category card, saved with the section
- [x] Form: Name text, e.g. Screenshots, Receipts, Memes [fork]
- [x] Form: Prompts textarea, one per line [fork]
- [~] Form: Similarity slider, 0.01 to 1, labelled Loose, Normal or Strict [fork]. Imora: a number field from 0.01 to 1, without the Loose, Normal or Strict label
- [x] Form: Action select, "Tag only" or "Tag and archive" [fork]
- [x] Form: Face exclusion select, one of Off, Any assigned face, Named people, Named visible people [fork]
- [~] Form: Enabled switch, in edit mode only; Cancel and Save buttons [fork]. Imora: every card has an Enabled switch, and the section's Discard and Save stand in for Cancel and Save
- [~] Per-category enable switch, which saves immediately [fork]. Imora: the switch is saved with the section's Save
- [~] Per-category Edit and Delete buttons; delete takes effect at once with a toast [fork]. Imora: cards are always editable, and Delete removes the card until the section's Save
- [ ] Making a category stricter offers to remove stale auto tags, unarchive the affected photos and rescan [fork]
- [~] "Scan All Libraries" button reclassifies all assets for all users, after a confirmation [fork]. Imora: Scan all libraries runs the scan without a confirmation
- [ ] This section saves directly, without the shared Save, Reset or Reset to default row [fork]

#### Settings: Map & GPS
- [x] Toggle: Enable map features
- [x] Text: Light style URL (style.json)
- [x] Text: Dark style URL
- [x] Toggle: Enable reverse geocoding

#### Settings: Metadata
- [x] Toggle: Enable face import from EXIF and sidecars

#### Settings: Nightly Tasks
- [x] Text: Start time
- [x] Toggle: Database cleanup tasks
- [x] Toggle: Generate missing thumbnails
- [x] Toggle: Cluster new faces
- [x] Toggle: Generate memories
- [x] Toggle: Sync quota usage

#### Settings: Memories [fork?]
- [~] Number: Memory retention in days, 0 means forever [fork?]. Imora: API only, no UI
- [x] Toggle: On this day memories [fork]
- [x] Toggle: Birthday memories [fork]
- [x] Toggle: Recent trip memories [fork]
- [x] Toggle: This month memories (month recap) [fork]
- [x] Toggle: Favorite moments memories [fork]
- [x] Toggle: On this day, in a place memories [fork]
- [x] Toggle: Season recap memories [fork]
- [x] Toggle: People together memories [fork]
- [x] Toggle: Video moments [fork]
- [x] Toggle: Trip anniversaries [fork]
- [x] Toggle: Themes, which needs smart search [fork]
- [~] Number: Theme match threshold, 0 to 2 in steps of 0.05; only editable while Themes is on [fork]. Imora: API only, no UI
- [x] Toggle: Person throwback [fork]
- [~] Number: Person throwback dormancy, 1 to 120 months [fork]. Imora: API only, no UI

#### Settings: Notifications and email templates
- [x] Toggle: Enable email notifications
- [x] Text: Host, required
- [x] Number: Port, required
- [x] Text: Username
- [x] Password: Password
- [x] Toggle: SMTPS
- [x] Toggle: Ignore certificate errors
- [x] Text: From address, required
- [~] Button: "Send test email and save" ("Send test email" with a config file); the test goes to the admin's own email. Imora: no config file variant
- [x] Email Templates sub-accordion; an empty template means the default is used
- [x] Textarea: Welcome email template (tags: username, password, displayName, baseUrl)
- [x] Textarea: Invite Album Template (tags: senderName, recipientName, albumId, albumName, baseUrl)
- [x] Textarea: Update Album Template (tags: recipientName, albumId, albumName, baseUrl)
- [x] Template fields are disabled while SMTP is off
- [x] Preview button per template, which renders the HTML in a large iframe modal

#### Settings: Server
- [x] Text: External domain
- [x] Text: Welcome message on the login page
- [x] Toggle: Public Users
- [~] Toggle: Allow cross-owner people merges [fork]. Imora: API only, no UI

#### Settings: Storage Template
- [~] Docs links for the storage template and its implications. Imora: a link in onboarding only
- [x] Toggle: Enable storage template engine
- [x] Toggle: Hash verification enabled
- [x] Date and time variables panel with sample output per year, month, week, day, hour, minute and second token
- [x] Other variables panel: filename, ext, filetype, filetypefull, make, model, lensModel, album, album-startDate-x, album-endDate-x, assetId, assetIdShort
- [x] Live preview of the rendered path, with the approximate path length against a limit of 260 and the user's storage label
- [x] Preset select, where each option shows its rendered example
- [x] Template text field, required
- [x] Extension field, read-only ".jpg"
- [x] Notes about lowercase extensions and a link to the migration job in Job Queues
- [x] Minified variant that auto-saves on close, used outside the admin page (e.g. onboarding)

#### Settings: Storage usage [fork]
- [x] Toggle: Include cached files (thumbnails, transcodes) in storage usage and quota [fork]
- [~] Hint that usage is recalculated once on change, then by the nightly sync task [fork]. Imora: the hint says it takes effect on the next quota sync; a change does not recalculate usage at once

#### Settings: Theme, Trash, User, Version check
- [x] Theme: Custom CSS textarea
- [x] Trash: Enable Trash features toggle
- [x] Trash: Number of days before permanent removal
- [x] User: Delete delay in days, minimum 1
- [x] Version Check: Enable version check toggle
- [x] Version Check: Release channel select (Stable or Release candidate) is hidden, because the fork overrides the version URL [fork]. Imora: not shown either

#### Settings: Video Transcoding
- [ ] Docs links for the H.264, HEVC and VP9 codecs
- [x] Transcode policy select: All videos, Optimal, Bitrate, Required, Disabled
- [x] Accepted video codecs checkboxes: H.264, HEVC, VP9, AV1; the target codec is locked on
- [x] Accepted audio codecs checkboxes: AAC, MP3, Opus, PCM (16 bit); the target is locked on. Imora: labelled with the codec ids, like pcm_s16le
- [x] Accepted containers checkboxes: MOV, Ogg, WebM
- [x] Video codec select: h264, hevc, vp9, av1; changing it resets the accepted video codecs
- [~] Audio codec select: aac, mp3, opus. Imora: picking one does not add it to the accepted audio codecs
- [x] Target resolution select: 4k, 1440p, 1080p, 720p, 480p, original
- [x] Number: Constant rate factor (-crf)
- [x] Preset select, from ultrafast through veryslow, 9 options
- [x] Text: Maximum bitrate
- [x] Number: Threads
- [x] Tone-mapping select: Hable, Mobius, Reinhard, Disabled
- [x] Toggle: Two-pass encoding
- [x] Hardware acceleration API select: NVENC, Quick Sync, VAAPI, RKMPP, Disabled
- [x] Toggle: Hardware decoding
- [x] Constant quality mode select: Auto, ICQ, CQP
- [x] Toggle: Temporal AQ, NVENC only
- [x] Text: Preferred hardware device, the dri node
- [x] Advanced: Maximum B-frames, Reference frames, Maximum keyframe interval
- [x] Real-time Transcoding [EXPERIMENTAL]: enable toggle [fork?]
- [x] Real-time video codecs checkboxes: H.264, HEVC, AV1 [fork?]
- [x] Real-time resolutions checkboxes: 480p, 720p, 1080p, 1440p, 2160p [fork?]

### Admin face cleanup [fork]

#### Overview (entry page)
- [x] [fork] "Face cleanup" item in the admin sidebar nav (face recognition icon) links to /admin/face-cleanup
- [~] [fork] Admin-only page: load calls authenticate with admin: true, lists all users (including deleted) and fetches the latest scan. Imora: the API refuses non admins, and the page loads only the latest scan
- [~] [fork] Header shows a "Last scan · date" chip once a scan has finished. Imora: a "Last scan" line in the scan card, not a chip
- [~] [fork] Intro text that is always shown, with three explainer points: "A scan finds the doubtful calls", "Every face is yours to route", "Or audit anyone, any time". Imora: one intro paragraph, no explainer points
- [~] [fork] "Guided cleanup" card with a live status panel covering five states: never scanned ("Needs a scan first"), queued or running (progress count out of total faces, plus a progress bar), failed (error message), flagged (flagged count "across N people"), clean ("Nothing flagged"). Imora: one scan card on the same page shows the five states in its own words
- [~] [fork] The guided card button changes with state: "Run first scan", "View progress", "View details", "Continue" or "Re-scan". Every one opens /scan. Imora: "Run first scan" or "Re-scan" starts a scan, and the results show on the same page
- [ ] [fork] "Manual review" card shows "No scan needed: start right away" before any scan, and "N users with recognised people" after one
- [~] [fork] "Browse people" button on the manual card opens /people. Imora: the button sits in the page header
- [ ] [fork] While a scan is pending or running, the manual card is truly disabled (no link, no keyboard focus) and says "Available once the current scan finishes"

#### Scan (guided cleanup)
- [~] [fork] Guided cleanup page at /admin/face-cleanup/scan, admin only. Imora: the scan lives on /admin/face-cleanup itself, there is no /scan page
- [x] [fork] Header shows the summary "{flagged} flagged faces across {people} people" once a scan has completed
- [~] [fork] Header shows a "Last scan · date" chip. Imora: a "Last scan" line in the scan card, not a chip
- [x] [fork] "View resolutions" button links to /resolutions. Imora: labelled "Resolutions"
- [~] [fork] "Advanced" button (tune icon) opens the advanced scan modal. It is dimmed to a ghost style before the first scan and disabled while a scan runs. Imora: no ghost style before the first scan
- [x] [fork] "Re-scan" button, labelled "Run first scan" with a radar icon when no scan exists yet. Disabled while a scan runs. Imora: no radar icon
- [~] [fork] Starting a scan shows a toast on conflict ("A scan or recognition job is already running") and a separate toast for a generic failure. Imora: one toast with the server's message
- [~] [fork] Empty state when no scan has ever run: "Run your first scan" explainer with a large "Run first scan" button. Imora: "No scan yet" in the scan card, no explainer
- [~] [fork] Progress view shows "Scan queued..." or "Scan running...", the count of scanned faces out of the total, and a progress bar. Imora: "Scanning faces..." for both states
- [x] [fork] Progress refreshes automatically, starting every 2s and backing off to 15s, and stops once the scan finishes
- [~] [fork] Failed scan state shows the error and a "Retry scan" button. Imora: the button reads "Re-scan"
- [ ] [fork] Error banner with a Retry button when the initial status load fails, kept separate from the "no scan yet" state. Imora: a toast only
- [x] [fork] Clean result: "Nothing to clean up" empty state
- [x] [fork] A completed scan is split into two lanes, confident and review first
- [ ] [fork] Footnotes show how many faces the scan re-homed automatically and how many had no clear owner and were left untouched
- [~] [fork] Dismissible error banner after a bulk approve that failed or partly failed, keeping both lanes on screen. Imora: a toast instead of a banner

#### Confident lane ("Ready to auto-fix")
- [~] [fork] Lane header shows the cluster count and "Single clean owner, unnamed: safe to re-home their flagged faces in one pass". Imora: the heading "Safe to re-home" with the summary line, no explanation
- [ ] [fork] "Review them" / "Hide" toggle expands the spot-check grid. Imora: the chips are always shown
- [~] [fork] Each spot-check chip shows the thumbnail, name or "Unnamed cluster", face count, flagged percent and the target owner. Clicking a chip opens that cluster's review page. Imora: thumbnail, name, flagged count and target owner, no face count or percent
- [x] [fork] "Exclude from this batch" (X) button on each chip. Excluded chips are dimmed but can still be clicked
- [ ] [fork] Exclusions are kept in sessionStorage per scan id, so they survive opening a cluster and coming back. Imora: kept in memory, lost when leaving the page
- [~] [fork] Exclusions carry over across refetches and dismissals, and only for clusters that are still confident. Imora: kept across refetches while the page stays open, stale ones are not pruned
- [x] [fork] Summary line: "{approved} of {total} will be approved · {excluded} excluded"
- [x] [fork] "Approve all N" button, which becomes "Approve N" when some clusters are excluded. Disabled while applying or when nothing is approved
- [x] [fork] Approve asks for confirmation first: "Approve N clusters?". Imora: "Approve N people?"
- [x] [fork] Approve re-attributes each cluster's flagged faces to their own suspected owners, grouped per owner, and skips clusters that no longer have flagged faces
- [~] [fork] Approve result: a success toast, a partial-failure banner naming the clusters that failed, or a conflict banner when a job is running. Imora: one toast with the moved count and how many failed, no names or banners

#### Review first lane ("Needs your review")
- [~] [fork] Lane header shows the cluster count and "Named, large, or an uncertain owner". Imora: no count
- [x] [fork] Search box that filters clusters by person name or suspected owner name
- [ ] [fork] Column headers: Cluster, Flagged, Move to, Why flagged
- [~] [fork] Each row shows the thumbnail, name or italic "Unnamed cluster", the owning user's avatar and name, a short id and the face count. Imora: thumbnail, name and face count, no owning user or short id
- [~] [fork] Flagged column shows the percent, flagged/total, and a bar that turns red when the target is also flagged. Imora: the flagged count and percent as text, no bar
- [~] [fork] Destination column shows the target name with its face count, a "also flagged" warning, or "No clean owner". Imora: up to two suggested owners with the faces going to each, no "also flagged" warning
- [~] [fork] Reason pill with "+N" and a tooltip listing all reasons: over capacity, named, large cluster, multiple owners, also flagged. Imora: every reason is its own chip
- [~] [fork] Clicking anywhere on a row opens the per cluster review page. Imora: only the name part of the row is a link
- [~] [fork] "Dismiss" (X) button appears on row hover. After a native confirm ("Stop flagging {name} until a new owner is suspected?") it declines the suggestion and refetches. Imora: an always visible "Dismiss" button with its own confirm wording
- [x] [fork] "No results match this filter." empty state for the search

#### Advanced scan modal
- [~] [fork] "Advanced scan" form modal: "Fine-tune this scan. Applies to this run only.". Imora: a "Scan settings" dialog without the description
- [~] [fork] "Match sensitivity" slider for maxDistance, range 0.1 to 1 in steps of 0.01, with a live value. Imora: a number input in steps of 0.05
- [x] [fork] "Matching faces required" number input for minFaces, minimum 1
- [~] [fork] "Contamination cap" slider for maxFlaggedFraction, range 0 to 1 in steps of 0.01, with a live value. Imora: a number input in steps of 0.05
- [x] [fork] Help text under each setting
- [x] [fork] Values start from the server defaults, falling back to 0.5, 3 and 0.5
- [x] [fork] "Reset to defaults" link reloads the server defaults
- [x] [fork] "Run scan" submit starts a scan with these settings

#### Person review (guided, per cluster)
- [~] [fork] Review page at /admin/face-cleanup/{personId}. It has a back link to Guided cleanup and a header "Reviewing: {name}" with the flagged count, face count and short id. Imora: no short id
- [~] [fork] Loading, load error with Retry, and "No flagged faces" states. The last one has a button back to Guided cleanup. Imora: a load error is a toast without Retry, and the empty state has no button
- [ ] [fork] Warning banner "N faces need review. Every one leaves the queue once you apply", with the destination cards and an explanation
- [ ] [fork] Info button "What do these actions do?" in the banner opens the actions help modal
- [~] [fork] Flagged face grid titled "Faces flagged on {name}" with the hint "Tap to select · Shift-tap for a range". Imora: the hint sits in the header, no grid title
- [x] [fork] Clicking a tile toggles its selection. Selected tiles get a highlight border and tint
- [~] [fork] Each tile shows a state badge (its own icon and color) and a ribbon: "→ owner", "→ chosen person", "Keeps here", "Locked", "Detached" or "→ Unknown person". Imora: a colored ribbon with the destination or the action, no icon badge
- [ ] [fork] Faces staged as detached are shown greyed out
- [x] [fork] Every flagged face starts in the "move to owner" state
- [x] [fork] "Select all N" button selects every flagged face, including ones not loaded yet
- [ ] [fork] "Reset" button returns every face to the default state and clears the selection
- [ ] [fork] "Load more (N remaining)" loads the flagged grid in chunks of 48. Imora: every flagged face loads at once
- [ ] [fork] "Rest of this cluster (N)" section lists faces the scan did not flag, 48 per page, so they can be added to the move
- [ ] [fork] Rest tiles can be ticked to add them to the same Apply. They show a "→ {destination}" or "Staged" ribbon plus an "Added to Apply: N" counter
- [ ] [fork] Rest tiles can only be added once a valid destination is chosen. Unticking always works
- [ ] [fork] "Select all loaded" button in the rest section
- [ ] [fork] "Load more (N remaining)" for the rest section
- [ ] [fork] Rest load error with Retry. "Move entire cluster" stays disabled until the rest loads
- [ ] [fork] "The scan flagged every face in this cluster" empty state for the rest section
- [~] [fork] "Move entire cluster" button. After confirmation ("Move the entire cluster?", "Move all N") it moves every face to the chosen destination and removes the empty cluster. Imora: no confirmation after picking the person
- [ ] [fork] Warnings for a self-destination ("That's the cluster you're reviewing") and for no destination ("Pick a destination before adding faces")
- [~] [fork] Apply button "Apply · N faces" (or "+ M added") sends one resolve request covering every staged state plus the added rest faces. Imora: the button reads "Apply", without a face count
- [ ] [fork] Apply is blocked when added faces have no valid destination, with an explanation next to the button
- [x] [fork] An Apply that includes detached faces asks for a red confirmation first: "Discard N faces as 'not a face'?". Imora: titled "Remove faces for good?"
- [x] [fork] After a successful apply, a toast reports moved, kept, locked, new cluster, detached and skipped counts, then the page returns to /scan
- [~] [fork] Dismissible apply error banner with translated reasons: job conflict, cluster gone, destination gone, stale page, too many faces (with the limit), or the server message. Imora: a toast with the server's message

#### Guided actions (bulk bar on the selection)
- [x] [fork] "Move to owner": send the selected faces to the scan's suspected owner. This is the default
- [x] [fork] "Keep here": the face stays, and the scan's suggestion is declined
- [x] [fork] "Confirm & lock": pin the face to this person permanently so no future scan flags it
- [x] [fork] "Move to person...": opens the person picker and moves the faces to any person, with an optional lock
- [x] [fork] "Unknown person": move the faces into a new unnamed cluster and lock them there
- [x] [fork] "Not a face": detach the faces permanently. This is the one irreversible action and its button is tinted red

#### Destinations
- [ ] [fork] Destination cards are sorted by how many faces route to each
- [ ] [fork] Each card shows a thumbnail (or placeholder), name or "Unnamed cluster", short id, "N faces" and "N flagged faces route here"
- [ ] [fork] A destination that was deleted or merged is marked in red: "This person was deleted or merged since the scan"
- [ ] [fork] "Open this cluster in a new tab" link opens that cluster's manual review page in a new tab
- [ ] [fork] Three cards are shown at first, with a "+N more" button to expand
- [ ] [fork] "The scan couldn't attribute these faces to anyone." when there are no destinations
- [ ] [fork] "Send to" dropdown lists the surviving suggestions as "{name} · N faces". It defaults to the largest one and also shows a destination picked from outside the list
- [ ] [fork] "Choose someone else..." button opens the person picker (without the lock option) to pick any destination

#### Person picker
- [~] [fork] Picker modal "Move N faces to...": "Any person or cluster in the library, including ones this scan did not suggest". Imora: no subtitle
- [x] [fork] Search box queries that owner's people on the server
- [~] [fork] Each row shows a thumbnail, the name or "Unnamed cluster", and the face count (with a short id for unnamed people). Imora: no short id for unnamed people
- [ ] [fork] The scan's suggested person is labelled "this scan's suggestion"
- [x] [fork] "Lock so it won't re-flag" checkbox, on by default. It is hidden when the picker only chooses a destination. Imora: a "Confirm & lock the moved faces" toggle
- [x] [fork] "Create new person '{query}'" row creates a named person for that owner and picks it
- [x] [fork] Load error, create error and "No matches" states

#### People list (manual review browser)
- [x] [fork] "Browse people" page at /admin/face-cleanup/people
- [x] [fork] Owner dropdown listing all users. It only appears when there is more than one user
- [x] [fork] Starting owner: the last owner browsed (saved across reloads), else the admin's own account, else the first user
- [x] [fork] Search of this owner's people, with a 300ms delay after typing
- [x] [fork] Count of loaded people out of the total
- [x] [fork] Grid of people tiles showing a thumbnail or placeholder, the name or "Unnamed cluster", and the face count. Each tile opens manual review
- [~] [fork] More people load automatically as you scroll. Imora: a "Load more" button
- [ ] [fork] Error states: first page failed (full-page Retry) and a later page failed (inline Retry, already loaded rows stay). Imora: a toast only
- [~] [fork] Empty states: "No users found.", "This owner has no recognized people yet.", "No people match your search." Imora: "No people yet." and "Nobody matches that name.", no empty state for users

#### Manual review (per person)
- [~] [fork] Manual review page at /admin/face-cleanup/people/{personId}. It has a back link to Manual review and a header with the name, the loaded count out of the total, the face count and the owner id. Imora: the header shows the name and face count only
- [~] [fork] Face grid of all the person's faces, 48 per page, loading more as you scroll. Imora: a "Load more" button
- [x] [fork] Every face starts as "Keep", shown by having no badge
- [x] [fork] Click a tile to select it. Shift-click selects a range
- [x] [fork] "Select all loaded (N)" button
- [x] [fork] "Clear" selection button
- [~] [fork] "Move entire cluster": pick a person, confirm, then every face in the cluster moves there. Imora: no confirmation after picking the person
- [ ] [fork] Info button opens the help modal in manual mode, with "Keep" marked as the default
- [x] [fork] Bulk actions: "Move to person..." (picker with lock option), "Confirm & lock", "Unknown person", "Not a face", "Unmark" (returns the selection to Keep)
- [~] [fork] Tally chips for moved, locked, unknown and detached faces. Imora: a line of text instead of chips
- [~] [fork] "Apply · N faces" is enabled only when something is staged. Kept faces are never sent. Imora: "Apply" is enabled whenever faces are listed and does nothing when nothing is staged
- [x] [fork] Detached faces need a red confirmation before applying
- [~] [fork] After apply, a summary toast appears and the page reloads. If the person is now gone or empty, it returns to the people list. Imora: always goes back to the people list
- [~] [fork] Dismissible apply error banner, with a separate message for a job conflict. Imora: a toast with the server's message
- [~] [fork] Load error with Retry, and a "No faces to review" empty state. Imora: a toast without Retry

#### Resolutions
- [~] [fork] Resolutions page at /admin/face-cleanup/resolutions lists "not this person" decisions. The subtitle explains that moves and confirmations are not listed here. Imora: the subtitle does not mention moves and confirmations
- [x] [fork] Source filter chips: All sources, Admin cleanup, User reviews
- [~] [fork] Each row shows a colored source marker (violet for cleanup, green for user review), the face thumbnail, "not {name}", "in {space}", the source label, "by {actor}", the date and the target's thumbnail. Imora: no colored source marker
- [x] [fork] Target labels tell an unnamed person ("Unnamed cluster") apart from a deleted one ("Deleted target")
- [x] [fork] "Undo" button on each row removes that decision, shows the toast "Undone" and reloads
- [~] [fork] "Load more (N remaining)" loads 50 rows at a time. Imora: no remaining count
- [~] [fork] Empty state "No decisions recorded yet" with a button back to Face cleanup. Imora: "No resolutions yet." without a button
- [~] [fork] Empty state when the filter hides every row: it says which source is empty and how many rows are hidden, with "Show all sources" and Load more buttons. Imora: no hidden row count
- [ ] [fork] Load error with Retry

#### Declined
- [ ] [fork] The old /admin/face-cleanup/declined URL redirects (307) to /resolutions

#### Breadcrumbs
- [ ] [fork] Breadcrumb trail: Face cleanup > Guided cleanup or Manual review > person name, or Face cleanup > Resolutions
- [ ] [fork] The crumb for the current page is never a link. Earlier crumbs are

#### Face photo modal
- [~] [fork] Each face tile shows a month and year pill and a magnifier button, "View the original photo". Imora: the date pill only, no magnifier
- [ ] [fork] "Original photo" modal shows the full preview with a box around the clicked face and "Taken {date}"
- [ ] [fork] Previous and next buttons with an "i / N" counter move through the faces loaded in that grid
- [ ] [fork] "Select this face" toggle in the modal. It follows the same add rule as the grid it was opened from

#### Review dock and help modal
- [~] [fork] Bottom dock pinned as the page footer. With nothing selected it shows the tally chips (faded when zero), "every face accounted for" and the Apply button. Imora: a sticky bar with a text tally and Apply
- [~] [fork] With a selection, the dock becomes a bulk bar: "N selected", the action buttons, a help button and "Clear". Imora: no help button
- [~] [fork] Hovering or focusing an action shows a tip popover, and a hint row describes "{action} · On apply: {effect}". Imora: a native tooltip with a short hint, on hover only
- [~] [fork] Guided tally chips: → owner (or "→ suggested owner" when there are several), Keep, Locked, → other, Unknown, Detach, plus "+N added → name". Imora: a line of text, nothing for added faces
- [ ] [fork] Help modal "What do these actions do?" explains each action: its colored rail, what it means, what happens on apply, a "(default)" badge in manual mode, and a footer saying where undo lives

#### Keyboard shortcuts
- [x] [fork] Shift+click a face tile to select the range from the last clicked tile, in the guided flagged grid and the manual grid
- [ ] [fork] ArrowLeft / ArrowRight in the face photo modal go to the previous / next face
- [ ] [fork] Space in the face photo modal toggles selection of the current face
- [~] [fork] Escape or a backdrop click cancels the confirm dialogs (approve, move entire cluster, not a face confirmation). Imora: moving an entire cluster has no confirmation
- [~] [fork] Bulk bar actions can be reached with the keyboard, and focusing one shows the same hint as hovering. Imora: reachable, but the hint is a hover tooltip only

### Imora only
- [x] Creating a user also sets their storage label.
- [x] Editing a user can set a new password directly and turn Must change password on or off.
- [x] The user list shows Admin and You chips, each user's usage against their quota, and a Removed on {date} chip for deleted users.
- [x] Each user's devices open in a dialog straight from the list.
- [x] System settings sections are sub-links in the sidebar and a scrolling tab bar on narrow screens, and /admin/settings opens the first one.

# Not planned

Imora will not implement these features, in its web app or its server. Their items were moved here from the
lists above and are left out of the summary counts. Each group names where its items came from.

## External libraries

### Server API > Libraries (0 of 8)

- [ ] `GET /libraries` getAllLibraries
- [ ] `POST /libraries` createLibrary
- [ ] `DELETE /libraries/{id}` deleteLibrary
- [ ] `GET /libraries/{id}` getLibrary
- [ ] `PUT /libraries/{id}` updateLibrary, deprecated
- [ ] `POST /libraries/{id}/scan` scanLibrary
- [ ] `GET /libraries/{id}/statistics` getLibraryStatistics
- [ ] `POST /libraries/{id}/validate` validate

### Web app > Administration > General administration > External libraries: list
- [ ] Libraries table: Name (link), Owner (link to the user), Photos, Videos, Size. Imora: no /libraries routes, intentionally left out
- [ ] Statistics load asynchronously with skeleton placeholders
- [ ] Empty state "Create an external library..." that opens the create modal
- [ ] Per-library context menu: Details, Scan, Edit, Delete
- [ ] Header action "Scan All Libraries" (queues a library scan), Shift+R
- [ ] Header action "Create Library", Shift+N
- [ ] Refreshes on library create, update and delete events; after create it goes to the new library

### Web app > Administration > General administration > External libraries: create, detail, edit
- [ ] Create Library modal: Owner select (all users, defaults to you) with the warning "NOTE: This cannot be changed later!"
- [ ] Library detail: breadcrumbs, name heading, Photos, Videos and Usage stat cards
- [ ] Folders card listing import paths, with an Add header button and per-row Edit and Delete
- [ ] Folders empty state with an illustration that opens Add folder
- [ ] Exclusion pattern card listing patterns, with Add and per-row Edit and Delete
- [ ] Detail header actions: Scan, Edit, Delete; the command palette also has Add folder and Add exclusion pattern
- [ ] Edit library modal: rename only, via a Name field
- [ ] Add folder modal: Path input and a description
- [ ] Edit folder modal: change the Path
- [ ] Delete folder: "remove this import folder?" confirm
- [ ] Duplicate import path rejected with "This import path already exists."
- [ ] Add exclusion pattern modal: Pattern input and an explanation
- [ ] Edit exclusion pattern modal
- [ ] Delete exclusion pattern confirm; duplicate pattern rejected
- [ ] Scan a single library with a "Scanning library" toast
- [ ] Delete library: first confirm, then a second confirm when the library has assets (they are removed from the gallery)

### Web app > Administration > General administration > Settings: External Library
- [~] Library watching [EXPERIMENTAL]: toggle "Watch external libraries for file changes". Imora: API only, no UI
- [~] Periodic Scanning: enable toggle. Imora: API only, no UI
- [~] Periodic Scanning: cron presets select and cron expression text, with a Crontab Guru link. Imora: API only, no UI

### Web app > Route map > Admin area
- [ ] `/admin/library-management`, `/new`, `/<id>`, `/<id>/edit`

### Web app > Administration > General administration > Admin shell, navigation and redirects
- [ ] Admin sidebar link: External Libraries. Imora: no /libraries routes, library scans are jobs

### Web app > Administration > General administration > Job queues: each visible queue and its buttons
- [ ] External Libraries: Rescan. Imora: external libraries are left out

## Database backups

### Server API > Database Backups (admin) (0 of 5)

- [ ] `DELETE /admin/database-backups` deleteDatabaseBackup
- [ ] `GET /admin/database-backups` listDatabaseBackups
- [ ] `POST /admin/database-backups/start-restore` startDatabaseRestoreFlow
- [ ] `POST /admin/database-backups/upload` uploadDatabaseBackup
- [ ] `GET /admin/database-backups/{filename}` downloadDatabaseBackup

### Web app > Administration > General administration > Settings: Database Dump (Backup)
- [~] Toggle: Enable database dumps. Imora: API only, no UI
- [~] Select: Cron expression presets (midnight, 2am, 1pm, every 6 hours). Imora: API only, no UI
- [~] Text: Cron expression, with a Crontab Guru link. Imora: API only, no UI
- [~] Number: Amount of previous dumps to keep. Imora: API only, no UI

### Web app > App shell > Welcome, error and link routes
- [ ] The welcome page has a "Restore From Backup" button that switches the server into maintenance restore mode

### Web app > Administration > General administration > Maintenance page (/admin/maintenance)
- [ ] Backup management: "Restore database backup" accordion. Imora: no /admin/database-backups routes, backups are jobs
- [ ] Upload a database backup file (.sql or .sql.gz) through "Select from computer", with an upload progress bar
- [ ] Backups grouped by date, newest first, with "Unknown date" at the top
- [ ] Backup entry: time, relative time, filename, version, size
- [ ] Backup version status icon: OK, different version (warning), or unknown version (danger), each with an explanation
- [ ] Backup Restore button: confirm "will be wiped and restored... backup created first", then maintenance mode starts with the restore
- [ ] Backup menu: Download
- [ ] Backup menu: Delete, with an "irrevocably deleted" confirmation

### Web app > Administration > General administration > Maintenance mode screen (/maintenance)
- [ ] Two-stage restore wizard controller
- [ ] Restoring Database progress bar with task text: creating a backup, restoring, running migrations, rolling back
- [ ] Restore flow step 1, "Restore Your Library": each storage folder checked as readable and writable
- [ ] Restore flow step 1: file presence per folder, with hints (missing important files, regenerate thumbs later, storage template)
- [ ] Restore flow step 1: Refresh, Cancel and Next buttons
- [ ] Restore flow step 2, "Restore From Backup": the backup list (upload, restore, download, delete) with Cancel and Back

## Shared spaces [fork]

### Server API > Shared Spaces (0 of 54)

- [ ] `GET /shared-spaces` getAllSpaces
- [ ] `POST /shared-spaces` createSpace
- [ ] `DELETE /shared-spaces/{id}` removeSpace
- [ ] `GET /shared-spaces/{id}` getSpace
- [ ] `PATCH /shared-spaces/{id}` updateSpace
- [ ] `GET /shared-spaces/{id}/activities` getSpaceActivities
- [ ] `GET /shared-spaces/{id}/album-folders` getSharedSpaceAlbumFolders
- [ ] `POST /shared-spaces/{id}/album-folders` createSharedSpaceAlbumFolder
- [ ] `DELETE /shared-spaces/{id}/album-folders/{folderId}` deleteSharedSpaceAlbumFolder
- [ ] `PATCH /shared-spaces/{id}/album-folders/{folderId}` updateSharedSpaceAlbumFolder
- [ ] `GET /shared-spaces/{id}/albums` getSharedSpaceAlbums
- [ ] `DELETE /shared-spaces/{id}/albums/{albumId}` unlinkAlbum
- [ ] `PATCH /shared-spaces/{id}/albums/{albumId}` updateSharedSpaceAlbum
- [ ] `PUT /shared-spaces/{id}/albums/{albumId}` linkAlbum
- [ ] `PUT /shared-spaces/{id}/albums/{albumId}/folder` setSharedSpaceAlbumFolder
- [ ] `PATCH /shared-spaces/{id}/albums/{albumId}/me/timeline` updateAlbumTimelineForMember
- [ ] `GET /shared-spaces/{id}/albums/{albumId}/timeline-hide-preview` getAlbumTimelineHidePreview
- [ ] `DELETE /shared-spaces/{id}/assets` removeAssets
- [ ] `POST /shared-spaces/{id}/assets` addAssets
- [ ] `POST /shared-spaces/{id}/assets/bulk-add` bulkAddAssets
- [ ] `POST /shared-spaces/{id}/assets/linked-albums` getSharedSpaceAssetLinkedAlbums
- [ ] `PUT /shared-spaces/{id}/libraries` linkLibrary
- [ ] `DELETE /shared-spaces/{id}/libraries/{libraryId}` unlinkLibrary
- [ ] `GET /shared-spaces/{id}/map-markers` getSpaceMapMarkers
- [ ] `GET /shared-spaces/{id}/members` getMembers
- [ ] `POST /shared-spaces/{id}/members` addMember
- [ ] `PATCH /shared-spaces/{id}/members/me/preferences` updateMemberPreferences
- [ ] `PATCH /shared-spaces/{id}/members/me/timeline` updateMemberTimeline
- [ ] `DELETE /shared-spaces/{id}/members/{userId}` removeMember
- [ ] `PATCH /shared-spaces/{id}/members/{userId}` updateMember
- [ ] `PATCH /shared-spaces/{id}/members/{userId}/metadata-contribution` updateMemberMetadataContribution
- [ ] `GET /shared-spaces/{id}/people` getSpacePeople
- [ ] `POST /shared-spaces/{id}/people/deduplicate` deduplicateSpacePeople
- [ ] `GET /shared-spaces/{id}/people/face-statistics` getSpacePeopleFaceStatistics
- [ ] `GET /shared-spaces/{id}/people/statistics` getSpacePeopleStatistics
- [ ] `DELETE /shared-spaces/{id}/people/{personId}` deleteSpacePerson
- [ ] `GET /shared-spaces/{id}/people/{personId}` getSpacePerson
- [ ] `PUT /shared-spaces/{id}/people/{personId}` updateSpacePerson
- [ ] `DELETE /shared-spaces/{id}/people/{personId}/alias` deleteSpacePersonAlias
- [ ] `PUT /shared-spaces/{id}/people/{personId}/alias` setSpacePersonAlias
- [ ] `GET /shared-spaces/{id}/people/{personId}/assets` getSpacePersonAssets
- [ ] `GET /shared-spaces/{id}/people/{personId}/face-suggestions` getSpacePersonFaceSuggestions
- [ ] `POST /shared-spaces/{id}/people/{personId}/face-suggestions/{assetFaceId}/confirm` confirmSpacePersonFaceSuggestion
- [ ] `POST /shared-spaces/{id}/people/{personId}/face-suggestions/{assetFaceId}/dismiss` dismissSpacePersonFaceSuggestion
- [ ] `POST /shared-spaces/{id}/people/{personId}/face-suggestions/{assetFaceId}/ignore` ignoreSpacePersonFaceSuggestion
- [ ] `POST /shared-spaces/{id}/people/{personId}/face-suggestions/{assetFaceId}/reject` rejectSpacePersonFaceSuggestion
- [ ] `GET /shared-spaces/{id}/people/{personId}/faces` getSpacePersonFaces
- [ ] `GET /shared-spaces/{id}/people/{personId}/faces/{faceId}/thumbnail` getSpacePersonFaceThumbnail
- [ ] `POST /shared-spaces/{id}/people/{personId}/merge` mergeSpacePeople
- [ ] `PUT /shared-spaces/{id}/people/{personId}/representative-face` updateSpacePersonRepresentativeFace
- [ ] `GET /shared-spaces/{id}/people/{personId}/statistics` getSpacePersonStatistics
- [ ] `GET /shared-spaces/{id}/people/{personId}/thumbnail` getSpacePersonThumbnail
- [ ] `GET /shared-spaces/{id}/timeline-hide-preview` getTimelineHidePreview
- [ ] `PATCH /shared-spaces/{id}/view` markSpaceViewed

### Web app > Albums > Space related album confirmations [fork]
- [ ] [fork] The "Hide "{name}" from your timeline?" confirmation shows the photo count and explains photos that stay visible through another path.
- [ ] [fork] The "hide album from the space's photos" confirmation has an "Also hide it from my own timeline" checkbox, checked by default.

### Web app > Shared spaces [fork]

Every item below is fork-only. Upstream Immich has no shared spaces.

#### Spaces list page
- [ ] [fork] "Spaces" page at /spaces lists every space the user belongs to. Imora: no /shared-spaces routes, and timeline, search and people requests that reach a space fail with a 500
- [ ] [fork] "Create Space" button in the page header opens the create modal and goes to the new space afterwards
- [ ] [fork] Empty state "No shared spaces yet. Create one to start sharing with family and friends.", which is clickable and opens the create modal
- [ ] [fork] Toggle between card view and list view, remembered across sessions
- [ ] [fork] Sort dropdown: Name, Last activity (default, descending), Date created, Asset count
- [ ] [fork] Clicking the active sort option again flips ascending/descending, with an arrow showing the current direction
- [ ] [fork] Sort and view settings are saved in localStorage "space-view-settings"
- [ ] [fork] Pin a space to the top or unpin it, saved per browser in "pinned-space-ids"
- [ ] [fork] Pinned spaces show first, with a divider before the rest
- [ ] [fork] Card view: a collage of recent photos, or a color gradient when there are none
- [ ] [fork] Card view: pin badge on pinned spaces
- [ ] [fork] Card view: kebab menu on hover with "Pin to top" or "Unpin"
- [ ] [fork] Card view: pulsing activity dot when the space has new photos
- [ ] [fork] Card view: up to 4 member avatars plus a "+N" overflow chip
- [ ] [fork] Card view: activity line "{name} added {count} new" or "{count} new photos", capped at 99+
- [ ] [fork] Card view: photo count and member count
- [ ] [fork] List view columns: color bar, name with collage thumbnail, your role, photos, members, new count badge, last activity as relative time
- [ ] [fork] List view: hovering a row swaps last activity for a kebab menu with Pin/Unpin

#### Create and edit a space
- [ ] [fork] Create space modal: name (required), description, color
- [ ] [fork] Color picker with 10 swatches: primary, pink, red, yellow, blue, green, purple, orange, gray, amber
- [ ] [fork] Edit space modal: name (max 100 characters, pre-selected on first focus), description (max 500), color
- [ ] [fork] Edit only sends the description when it changed, and clearing it removes it
- [ ] [fork] Save stays disabled while the name is blank or a save is running
- [ ] [fork] Space color drives the gradients, role badges, activity accents and new-photos pill

#### Roles and permissions
- [ ] [fork] Three roles: Owner, Editor, Viewer, translated through i18n keys; unknown roles show as Viewer
- [ ] [fork] Role badge: filled for Owner, outlined in the space color for Editor, gray for Viewer
- [ ] [fork] Owner only: add members, change roles, remove members, delete the space, show/hide pets, onboarding banner
- [ ] [fork] Owner or Editor: add photos, edit the space, change or reposition the cover, "Add all my photos", create/link/unlink albums, manage folders, hide an album from the space's photos, remove from space, set space cover, manage people
- [ ] [fork] Viewer: can browse, search, filter and download, toggle personal timeline and person-name sharing, and leave
- [ ] [fork] Space Owner or Editor can share or add to albums photos they do not own through the space; the album picker then only offers albums linked to that space
- [ ] [fork] Favorite, edit metadata, tag and delete are only offered when every selected photo is your own

#### Space shell: header, cover and tabs
- [ ] [fork] Back arrow in the header returns to /spaces
- [ ] [fork] If the space was deleted or your access was revoked (403/404), you are redirected to the spaces list
- [ ] [fork] "Add photos" button, Editor or above; the label hides on narrow screens
- [ ] [fork] Overflow menu, all members: "Hide all space photos from my timeline" / "Show all space photos in my timeline"
- [ ] [fork] Overflow menu, all members: "Share person names" / "Stop sharing person names"
- [ ] [fork] Overflow menu, Editor or above: "Edit space"
- [ ] [fork] Overflow menu, Editor or above: "Add all my photos", after a confirm, starts a background job that adds your whole library. Imora: needs background jobs, intentionally left out
- [ ] [fork] Overflow menu, non-owner members: "Leave space", in red, with a confirm
- [ ] [fork] The leave confirm warns that albums you linked will be unlinked, when you have any
- [ ] [fork] Overflow menu, Owner only, when face recognition is on and the space has pets: "Hide pets" / "Show pets"
- [ ] [fork] Overflow menu, Owner only: "Delete space", in red, with a "cannot be undone" confirm
- [ ] [fork] Hide from timeline asks for confirmation with the number of photos that will be hidden
- [ ] [fork] The confirm also explains how many photos stay because another visible space holds them
- [ ] [fork] Showing the space in your timeline again needs no confirm
- [ ] [fork] Cover hero shows the cover photo or a color gradient, plus name, description and a photo count pill
- [ ] [fork] Hero shows your role badge
- [ ] [fork] Hero pencil menu, Editor or above: "Edit space", "Change cover photo", and "Reposition" (only when there is a cover)
- [ ] [fork] "Set cover photo" button on the hero when there is no cover, Editor or above
- [ ] [fork] Reposition mode: drag the cover up or down, with a "Drag to reposition" hint and Cancel/Save; the vertical crop is saved
- [ ] [fork] Hero is tall on the Photos tab, collapses on scroll, and is compact on other tabs or while search results show
- [ ] [fork] Header, hero and tabs hide during full-screen selection modes
- [ ] [fork] Tabs: Photos (count badge), People (only when face recognition is on), Albums (count), Libraries (admins only, count), Map, Members (count), Activity
- [ ] [fork] The Map tab opens /map scoped to the space and carries the current search and filters
- [ ] [fork] Map page opened with a spaceId shows a back arrow to the space
- [ ] [fork] Standalone space map link that keeps the live filters and search

#### Space Photos tab (timeline)
- [ ] [fork] Timeline of the space's photos, with stacks, opened in the asset viewer
- [ ] [fork] Opening the space marks it as viewed, which resets the "new" counts
- [ ] [fork] A sticky "{N} new · since {date}" divider in the space color shows when there are new photos since your last visit
- [ ] [fork] Left filter panel with every section: people (space-scoped), places (country, state, city), camera (make, model, lens), owner, album, tags, rating, media type, favorites, in album / not in album, date range and year/month, text filters
- [ ] [fork] Filter suggestions are computed from the space's photos only
- [ ] [fork] Filters and search are kept in the URL, so back/forward and shared links restore them
- [ ] [fork] Active filters bar with result count, remove per chip, "clear all", clear search, and "add all to collection"
- [ ] [fork] "Add all to collection" sends every photo matching the current filters or search to an album or space
- [ ] [fork] Toolbar: grouping control (day/month/year), filter toggle when the panel is collapsed, and a search button that opens the search palette
- [ ] [fork] Clicking a month or year bucket zooms into it
- [ ] [fork] Smart search within the space (?q=): results grid with its own facets, a total and a timeline strip
- [ ] [fork] Empty state when filters match nothing: "No photos match your filters" with a "clear all filters" link
- [ ] [fork] Empty space state: "No photos in this space yet"
- [ ] [fork] "Add to space" mode, Editor or above: pick from your own timeline, then press + to add
- [ ] [fork] Adding is capped at 50,000 photos per request; above that, a warning links to the docs
- [ ] [fork] "Set cover photo" mode: select exactly one photo to make it the cover
- [ ] [fork] The header's "Add photos" and "Change cover" jump to the Photos tab and open the matching mode
- [ ] [fork] Selection toolbar: share link, which is scoped to the space for Owner/Editor
- [ ] [fork] Selection toolbar: select all, add to album or space, favorite, download
- [ ] [fork] Selection toolbar, only when every selected photo is yours: rotate, change date, description and location, archive, locked folder, tag, delete
- [ ] [fork] Selection toolbar: "Remove from space", Editor or above, with a confirm
- [ ] [fork] If some photos could not be removed because they come from a linked album, a warning names that album
- [ ] [fork] Selection menu: "Set as space cover", Editor or above, one photo selected
- [ ] [fork] Keyboard: Esc clears the search first, then leaves add or cover mode, then clears the selection, then goes back to /spaces
- [ ] [fork] Opening a photo from a space passes the space context, so people in the detail panel link to that space's person page

#### Onboarding banner
- [ ] [fork] Owner-only setup checklist shown until all 3 steps are done: add photos, invite members, set a cover
- [ ] [fork] Progress bar and "{completed} of {total} setup steps done"
- [ ] [fork] Each open step is clickable and starts that action (add mode, Members tab, cover mode); finished steps are struck through
- [ ] [fork] Collapse/expand toggle
- [ ] [fork] Dismissing it hides it for good for that space, saved in "dismissed-onboarding-space-ids"

#### Members tab
- [ ] [fork] Member list with avatar, name, email and role badge, plus a total count
- [ ] [fork] Per member: number of photos contributed, latest contributed thumbnail, last active as relative time
- [ ] [fork] "Add member" button, Owner only
- [ ] [fork] Owner can use a role dropdown on each non-owner: Editor, Viewer, Remove
- [ ] [fork] Removing a member needs a confirm
- [ ] [fork] Add member modal lists every user not already in the space and allows multi-select
- [ ] [fork] Add member modal: user group chips (group color plus eligible count) select or deselect all of a group's members at once
- [ ] [fork] Deselecting a group keeps members who are also in another selected group
- [ ] [fork] Empty state "No users available to add."; each failed add shows its own error toast
- [ ] [fork] Members modal, from the command palette: same role dropdown and remove, with optimistic role changes rolled back on error

#### Albums tab
- [ ] [fork] Linked albums shown as cover cards or a list table
- [ ] [fork] Search box that searches albums across the whole space and shows each hit's folder path
- [ ] [fork] Sort: Title, Item count, Last modified, Date created, Most recent photo, Oldest photo, Recently linked (default); click again to flip direction
- [ ] [fork] Group: none, by year, by who linked, by owner; "by year" is disabled when sorting by created or modified date
- [ ] [fork] Collapsible groups, plus expand all and collapse all buttons
- [ ] [fork] Covers/list toggle; view, sort, group and collapsed groups are saved in "space-album-view-settings"
- [ ] [fork] Editor or above: "New folder", "Create album" (made and linked in the current folder, then opened), "Link album"
- [ ] [fork] Link album modal: multi-select from albums you own or edit that are not linked yet, with search, linked into the current folder
- [ ] [fork] Empty state "No albums linked yet", with Create album, "Link an album" and New folder for editors
- [ ] [fork] Album card and row menu, all members: "Hide this album from my timeline" / "Show this album in my timeline"
- [ ] [fork] Hiding an album from your timeline asks for confirmation with the number of photos hidden and kept
- [ ] [fork] Album menu, Editor or above: "Hide this album from the space's photos" / "Show this album in the space's photos"
- [ ] [fork] Hiding an album from the space's photos needs a confirm with "Also hide it from my own timeline", checked by default
- [ ] [fork] Album menu, Editor or above: "Move to folder" (cover view only) and "Unlink", with a confirm
- [ ] [fork] Hidden albums show a dimmed cover and "Hidden from the space's photos" / "Hidden from your timeline" labels

#### Album folders
- [ ] [fork] Nested folders within a space's albums tab; the URL keeps ?folder= and a deleted folder falls back to the root
- [ ] [fork] Folder card with a collage of up to 4 album covers from inside it, a folder badge, and the total album count including subfolders
- [ ] [fork] Folders sort by name only and follow the sort direction
- [ ] [fork] Breadcrumb from the root "Albums"; past 4 levels it keeps the first and last two and elides the middle
- [ ] [fork] Folder menu, Editor or above: Rename, Move, Delete
- [ ] [fork] New folder / rename modal with a single name field; the name is trimmed
- [ ] [fork] Move picker shows an indented tree with the root; a folder's own subtree is disabled; confirm with "Move here"
- [ ] [fork] Deleting a folder moves its albums up one level and unlinks nothing
- [ ] [fork] Drag and drop albums and folders onto folder cards or breadcrumb crumbs, Editor or above
- [ ] [fork] Invalid drops show "no drop" and send no request; valid targets get a highlight ring; the drag preview is a small name chip
- [ ] [fork] Moves apply immediately and roll back on error
- [ ] [fork] Empty folder state: "No albums in this folder yet"
- [ ] [fork] Creating a folder or linking an album during a search clears the search so the result is visible
- [ ] [fork] List view shows folder rows (icon, link, album count) above the album rows

#### Album detail inside a space
- [ ] [fork] Header shows the space name; back returns to the folder the album is in
- [ ] [fork] Opening an album that is not linked to the space redirects to the space's albums tab
- [ ] [fork] Album owner can edit the title and description inline; the album summary is shown
- [ ] [fork] Add photos button for space editors or album editors
- [ ] [fork] Add photos picker: full-screen with its own filter panel, an Upload action and Add
- [ ] [fork] Add photos picker: "My photos" / "Space photos" source switch for space editors
- [ ] [fork] "Create link to share" button for space Owner/Editor; the link covers what the space shows in that album
- [ ] [fork] Filter panel, grouping control, search button, active filters bar and smart search inside the album
- [ ] [fork] Empty states: "No photos match..." with a clear button; an empty album offers "Add photos" to managers
- [ ] [fork] Full selection toolbar; "Set as album cover" and "Remove from album" require space editor or album editor

#### Libraries tab (admin only)
- [ ] [fork] Lists linked external libraries with an "External library" subtitle
- [ ] [fork] "Link library" modal: multi-select unlinked libraries, with search; each shows asset count and first import path
- [ ] [fork] Unlink a library, with a confirm
- [ ] [fork] Empty state "No libraries connected yet" with a "Link your first library" button

#### People tab (space-scoped)
- [ ] [fork] Only available when the space has face recognition on; a direct link otherwise goes to Photos
- [ ] [fork] Grid of the space's people, 100 per page with infinite load
- [ ] [fork] Header shows the people count and face count, with a face statistics info popover when enabled
- [ ] [fork] Search people by name; the query is kept in the URL
- [ ] [fork] Type filter All / People / Pets, applied on the server and remembered
- [ ] [fork] Sort by most photos or by name
- [ ] [fork] Editor or above: rename a person inline in the grid
- [ ] [fork] Editor or above, person card menu: Set date of birth, Hide person, Merge people
- [ ] [fork] Merge selector, with a confirm when the merge crosses owners
- [ ] [fork] "Show & hide people" full-screen editor, Editor or above; still reachable when a Pets filter matches nothing
- [ ] [fork] Empty state "No people found" or "No people named {name}"

#### Person detail inside a space
- [ ] [fork] Timeline of that person's photos in the space, with a sticky grouping switcher
- [ ] [fork] Header shows thumbnail, name, photo count, face count (when enabled) and birthdate
- [ ] [fork] Editor or above: click the name or thumbnail to rename, with suggestions of up to 5 named people in the space
- [ ] [fork] Rename keyboard: Enter saves, Esc cancels, clicking outside saves, arrow keys move through suggestions
- [ ] [fork] Picking a suggested name asks to merge into that person
- [ ] [fork] Editor or above, options menu: Select representative face, Set date of birth, Hide person (when visible), Merge people, Separate from grouped person
- [ ] [fork] Face suggestion banner with a review modal, Editor or above
- [ ] [fork] Selection toolbar with remove from space, favorite, archive, locked folder and delete; downloads are named after the person
- [ ] [fork] Esc or back clears the selection first, then goes back
- [ ] [fork] Empty state when the person has no photos in the space

#### Activity tab
- [ ] [fork] Activity feed, 20 per page, with "Load more"
- [ ] [fork] Grouped by day: Today, Yesterday, then a date, with sticky day headers
- [ ] [fork] Photos added/removed: a card with avatar and, for adds, up to 4 thumbnails plus "+N"
- [ ] [fork] Member joined, left, removed or changed role: a row with avatar and a border in the space color
- [ ] [fork] Smaller events as compact lines: cover changed, space renamed, color changed, album linked or unlinked, person updated, deleted or merged
- [ ] [fork] Empty state "No activity yet"

#### Spaces elsewhere in the app
- [ ] [fork] Sidebar "Spaces" item expands into the 3 most recent spaces, pinned first, each with its cover thumbnail
- [ ] [fork] Sidebar: a chevron per space shows its 3 most recently linked albums; the expanded state is remembered
- [ ] [fork] Sidebar rail mode shows thumbnails only
- [ ] [fork] Photo picker "Add to album or space": writable spaces are listed as targets when adding 50,000 photos or fewer
- [ ] [fork] Photo picker: expand a space to see its linked albums plus an "Add to space" row; multi-select with a long press
- [ ] [fork] Photo picker: "New Space" row creates a space inline and needs a name
- [ ] [fork] Photo viewer "Add to album or space"; on a space, non-owned photos can only go to albums linked to that space
- [ ] [fork] Album page menu, album owner: "Link to space" opens the space picker and shows a toast "Linked to {space}"
- [ ] [fork] Space picker modal: search box, only spaces where you are Owner or Editor, role label per row
- [ ] [fork] Space picker keyboard: Up/Down move the highlight (with wrap), Enter picks
- [ ] [fork] Command palette: "Create shared space"
- [ ] [fork] Command palette, inside a space: "Add photos to this space" (Editor or above), "Manage space members" (Owner), "Add a member to this space" (Owner)
- [ ] [fork] Command palette, inside a space: "Add all my photos to this space" (Editor or above), "Leave this space" (non-owner member), "Delete this space" (Owner)
- [ ] [fork] Command palette with a selection: "Add selected to space..." and "Add selected to this space" (while adding photos to a space, max 50,000)
- [ ] [fork] Command palette search has a Spaces section (top 5); opening a space records it as recent; a preview shows photo and member counts
- [ ] [fork] Opening a space you lost access to shows the toast "You no longer have access to this space"
- [ ] [fork] Command palette "collections" scope covers albums and spaces
- [ ] [fork] A person's filter applies in place on their own space's timeline and otherwise goes to /photos
- [ ] [fork] Workflow step setting: space picker that can hold one or several spaces, with removable chips and "Space unavailable" for deleted ones
- [ ] [fork] Workflow step setting: album name inside the chosen space, typed or picked, and creatable; disabled until a space is chosen
- [ ] [fork] Admin job "Space person metadata backfill" can be started manually. Imora: needs background jobs, intentionally left out

### Web app > Fork concepts > Other fork concepts found by tree search > Hide from timeline (outside the spaces pages)
- [ ] [fork] The album detail page has a "Linked spaces" section listing each space the album is linked to, with an unlink button and a confirm
- [ ] [fork] A linked space whose copy of the album is hidden shows "Hidden from the space's photos"
- [ ] [fork] "Link to space" menu item on the album page
- [ ] [fork] Hide album from my timeline confirm: "This removes N photos. Only your timeline changes."
- [ ] [fork] The main timeline reloads when photos are added to a space you have hidden from your timeline
- [ ] [fork] The collection picker knows which spaces you have hidden from your timeline

### Server API > Differences inside implemented routes
- [~] Requests that would reach a shared space return an error instead of Gallery's answer.

### Web app > Route map > User area
- [ ] `/spaces`, `/spaces/<id>` with `?at=`, plus `activity`, `albums` with `?folder=`, `albums/<albumId>`, `libraries`, `members`, `people`, `people/<personId>` [fork]

### Web app > App shell > Sidebar (user)
- [ ] Spaces entry, highlighted on an exact match, with a collapsible recent-spaces subtree [fork]
- [ ] Recent spaces: the 3 spaces with pinned spaces first, then sorted by last activity [fork]
- [ ] Each recent space has its own chevron that expands up to 3 of its albums, persisted per space [fork]
- [ ] "See all (N)" link to the space albums page when a space has more than 3 albums [fork]
- [ ] An opened space album highlights its own row instead of the parent space [fork]

### Web app > Timeline and timeline-style pages > Timeline core (grid, layout, loading)
- [ ] Remounting the Photos timeline after adding to a space you hid from your timeline makes those assets disappear [fork]. Imora: no shared spaces

### Web app > Timeline and timeline-style pages > Selection bar actions (per-action behavior)
- [ ] Share on a space for an Owner or Editor shares the whole selection through the space, with a consent warning for contributed photos [fork]. Imora: no shared spaces
- [ ] Remove from space: removes direct members only, and names the linked albums that block removal [fork]
- [ ] Space editors may add non-owned assets, but only into albums linked to that space [fork]

### Web app > Timeline and timeline-style pages > Add to album or space picker [fork]
- [ ] Expand a space row to list its linked albums, with an "Add to space" pool child row
- [ ] Spaces are hidden with a notice when the selection exceeds the per-request maximum
- [ ] Restricted mode shows only the space's albums, with a notice, when the selection includes non-owned photos

### Web app > Timeline and timeline-style pages > Map page
- [ ] Space-scoped map (`?spaceId=`) with a back button to the space [fork]

### Web app > Asset viewer > Viewer shell and layout
- [ ] Space-aware asset loading: `spaceId` / `resolvedSpaceId` is passed to asset info calls. [fork]

### Web app > Albums > Album detail page header
- [ ] [fork] The owner sees a "Linked spaces" section listing the spaces the album is linked to. Each entry shows "Hidden from the space's photos" when that applies and has an "Unlink album from {space}" button that asks for confirmation.

### Web app > Albums > Album detail top bar
- [ ] [fork] Menu item "Link to space" appears for the owner. It opens a space picker, links the album and shows an "album linked" toast.

### Web app > Sharing > Create shared link modal and form fields
- [ ] [fork] A notice appears when some of the selected photos belong to other members and will be left out. Imora: needs shared spaces
- [ ] [fork] A warning appears when a link made inside a space will make photos from other members public. Imora: needs shared spaces

### Web app > Sharing > Creating links from other pages
- [ ] [fork] In a space where you are Owner or Editor, the whole selection is shared, including photos other members added. Imora: needs shared spaces
- [ ] [fork] The space album page has a "Create link to share" button that is limited to the space. Imora: needs shared spaces

### Web app > People and faces > People list page
- [ ] [fork] The grid includes people from shared spaces. Imora: the list fails with a 500 for users with a space on their timeline, needs shared spaces
- [ ] [fork] Renaming a person whose main identity is a space profile requires the editor role in that space. Imora: needs shared spaces

### Web app > People and faces > Person detail menu
- [ ] [fork] For space people, hiding, birth date and rename go through the space and need the editor role. Imora: needs shared spaces

### Web app > People and faces > Merge people selector
- [ ] [fork] Merging space profiles uses the space merge. Imora: the server refuses space merges with a 500

### Web app > People and faces > Representative face picker [fork]
- [ ] [fork] Space people can switch back with "Use inherited thumbnail". Imora: needs shared spaces

### Web app > Search > Search results page (/search)
- [~] [fork] Results include shared space photos unless the search is limited to one space. This lets "Show similar photos" work for space members. Imora: asks for them, but searches that reach a space fail with a 500
- [~] [fork] Chips for your own people and for space people show their names too. Imora: own people only

### Web app > Command palette (global search) [fork] > Result sections
- [ ] [fork] Spaces: the top 5, with member count. Imora: needs shared spaces

### Web app > Command palette (global search) [fork] > Opening results
- [ ] [fork] A space opens. If you lost access, a toast says so and the recent entry is removed. Imora: needs shared spaces

### Web app > Command palette (global search) [fork] > Previews (lg screens and up)
- [ ] [fork] Space: cover, member avatars, member and photo counts, and Open

### Web app > Command palette (global search) [fork] > Commands
- [ ] [fork] Create space. Imora: needs shared spaces
- [ ] [fork] On a space page, members who can add photos get "Add photos to this space". Imora: needs shared spaces
- [ ] [fork] On a space page, the owner gets "Manage space members" and "Add a member to this space". Imora: needs shared spaces
- [ ] [fork] On a space page, members who can add photos get "Add all my photos to this space", which needs confirmation. Imora: needs shared spaces
- [ ] [fork] On a space page, "Leave this space" (members) and "Delete this space" (owner) both need confirmation. Imora: needs shared spaces

### Web app > Command palette (global search) [fork] > Typed filters (`key:value` in the palette)
- [ ] [fork] On a space timeline, person, tag and camera filters match within that space. Elsewhere they match across everything, shared spaces included

### Web app > Fork concepts > Other fork concepts found by tree search > Face identity, suggestions and space face jobs
- [ ] [fork] A space member who has no person row of their own can still open a shared person through the space identity. Imora: shared space profiles fail with a 500
- [ ] [fork] The global People page also lists space people. Renaming a space person needs the Editor role in that space. Imora: shared space profiles are not implemented

## Workflows and plugins

### Server API > Plugins (0 of 4)

- [ ] `GET /plugins` searchPlugins
- [ ] `GET /plugins/methods` searchPluginMethods
- [ ] `GET /plugins/templates` searchPluginTemplates
- [ ] `GET /plugins/{id}` getPlugin

### Server API > Workflows (0 of 8)

- [ ] `GET /workflows` searchWorkflows
- [ ] `POST /workflows` createWorkflow
- [ ] `GET /workflows/triggers` getWorkflowTriggers
- [ ] `DELETE /workflows/{id}` deleteWorkflow
- [ ] `GET /workflows/{id}` getWorkflow
- [ ] `PUT /workflows/{id}` updateWorkflow, deprecated
- [ ] `GET /workflows/{id}/logs` getWorkflowLogs
- [ ] `GET /workflows/{id}/share` getWorkflowForShare

### Web app > Workflows and plugins

Upstream Immich has been adding its own workflows and plugins, so most generic workflow bullets below are marked [fork?]. Only the space-aware pickers are clearly fork code.

#### Entry points
- [ ] [fork?] "Workflows" link in the Utilities menu. Imora: no /workflows or /plugins routes
- [ ] [fork?] "Workflows" command in the command palette, shown only when authenticated
- [ ] [fork?] Routes `/workflows` (list) and `/workflows/{id}` (editor). An unknown workflow id redirects back to the list
- [ ] [fork?] Plugin methods, triggers and templates are loaded once after login and cleared on logout
- [~] [fork?] Admin Job settings list a "Workflows" queue with its own concurrency setting. Imora: API only, no UI
- [ ] [fork?] The Workflow queue has a title and icon in the queue service, but it is left out of the admin Jobs page list of visible queues

#### Workflow list page
- [ ] [fork?] Page actions: "Browse templates" and "Create workflow"
- [ ] [fork?] Empty state "Create first workflow" with help text "Workflows automate actions on your assets based on triggers and filters". Clicking it creates a workflow
- [ ] [fork?] "Create workflow" creates a disabled workflow with the "Asset Upload" trigger and no steps, then opens the editor
- [ ] [fork?] Each workflow is a card showing its name (falls back to "Workflow"), its description and a flash icon. The whole card links to the editor
- [ ] [fork?] Disabled workflows are dimmed and carry a "Disabled" badge
- [ ] [fork?] The context menu on each card has, in order: Enable/Disable, Edit, Duplicate, Check Logs, Show schema/Hide schema, a divider, then Delete
- [ ] [fork?] Enable/Disable toggles `enabled` in one click and shows the toast "Workflow updated successfully"
- [ ] [fork?] "Show schema" expands the card inline with the shareable JSON in a code block with line numbers, plus a Close button
- [ ] [fork?] Delete asks "Are you sure you want to delete this workflow?" (danger color), then shows the toast "Workflow deleted"
- [ ] [fork?] The list updates live when workflows are created, updated or deleted

#### Templates
- [ ] [fork?] The "Workflow templates" modal lists the server plugin templates with title, description and icon
- [ ] [fork?] Templates tagged with the SmartAlbum hint show a "Smart album" badge
- [ ] [fork?] Clicking a template selects it, clicking again deselects it, and "Use template" stays disabled until one is selected
- [ ] [fork?] "Use template" creates a disabled workflow with the template's trigger, steps, title and description

#### Duplicate
- [ ] [fork?] The "Duplicate workflow" modal has a Name field (required) and a Description field, both prefilled
- [ ] [fork?] "Create" copies the trigger and steps as a new disabled workflow and opens it in the editor

#### Logs
- [ ] [fork?] The "Logs" modal opens from "Check Logs" (list or editor)
- [ ] [fork?] When logging is off it shows "Logging is currently disabled for this workflow." and an "Enable logging" button
- [ ] [fork?] Striped table with Date and Result columns. Entries load 50 at a time with infinite scroll
- [ ] [fork?] Each entry can link to the asset that triggered the run, opening in a new tab
- [ ] [fork?] Result badges: Completed, "Halted" or "Halted on step #N", and "Error" or "Error on step #N"
- [ ] [fork?] A filter select limits entries to Completed, Halted or Error
- [ ] [fork?] "Disable logging" button

#### Editor page
- [ ] [fork?] Top action bar with a Back button (arrow), the workflow title and description, and actions Check Logs, Duplicate, Copy JSON, Download, Delete
- [ ] [fork?] Copy JSON copies name, description, enabled, trigger and steps to the clipboard
- [ ] [fork?] Download saves the same JSON as `workflow.json`
- [ ] [fork?] Deleting the workflow from the editor sends you back to the list
- [ ] [fork?] The Save button appears only when there are unsaved changes, and shows a spinner while saving
- [ ] [fork?] Leaving with unsaved changes asks "Are you sure you want to leave without saving your changes?"
- [ ] [fork?] A segmented toggle switches between "Visual" and "JSON" edit modes
- [ ] [fork?] Collapsible "Workflow info" card with an Enabled/Disabled switch (highlighted when enabled), a required Name and a Description textarea
- [ ] [fork?] Trigger card shows the trigger name and description. Its pencil button opens the trigger picker
- [ ] [fork?] Step cards are listed in order with a flip animation when reordered
- [ ] [fork?] Dashed "Add step" button at the bottom appends a step

#### Triggers
- [ ] [fork?] The "Trigger" picker modal lists the triggers the server offers and saves the one you select
- [ ] [fork?] Trigger "Asset Upload": runs when a new asset is uploaded
- [ ] [fork?] Trigger "Asset Metadata Extraction": runs when an asset's EXIF metadata is extracted
- [ ] [fork?] Trigger "Asset Tagged": runs when a tag is added to an asset
- [ ] [fork?] A "Person Recognized" trigger has strings but is commented out, so it does not appear

#### Steps
- [ ] [fork?] Each step card shows its number, the method title and description, and an icon: a funnel for Filter methods, a magic wand for Action methods
- [ ] [fork?] Config values show as badges. Album ids resolve to album names and tag ids to tag names, and long values are truncated
- [ ] [fork?] Edit (pencil) and Delete (trash) buttons on each step. Delete asks "Are you sure you want to delete this step?"
- [ ] [fork?] A hover "+" button between steps inserts a new step before that one
- [ ] [fork?] Drag to reorder with a grab handle ("Drag to reorder"), a custom drag preview, a placeholder at the drop spot and a highlighted drop target
- [ ] [fork?] The method picker (titled "Add step") lists the plugin methods for the current trigger and marks filter methods with a "Filter" badge, whose tooltip says it can stop later steps from running
- [ ] [fork?] The available step types are plugin methods defined by the server. The web source has no fixed list of them
- [ ] [fork?] The "Add step" modal opens the method picker straight away, prefills schema defaults, and lets you change the method with a pencil button
- [ ] [fork?] The "Step details" modal edits an existing step. A "Change" button swaps the method and resets its config

#### Step configuration form (built from each method's JSON schema)
- [ ] [fork?] Nested object fields are grouped under a label with an indented block, and fields follow the order the schema asks for
- [ ] [fork?] Field types: boolean switch, number input (with min, max and step), text input, single-choice select and multi-choice select
- [ ] [fork?] Unsupported array fields show read-only with "unsupported field type". An unknown schema is shown as a JSON code block
- [ ] [fork?] Album fields: a "Choose" button opens the album picker and chosen albums show as removable thumbnails. Fields that take a list can hold several albums
- [ ] [fork?] Tag fields: a searchable tag combobox ("Search tags"). Chosen tags show as removable pills
- [ ] [fork] Space fields: "Choose" opens the space picker and each chosen space shows as a chip with a Remove button. A deleted space shows as "Space unavailable"
- [ ] [fork] Space album name fields: a combobox of the chosen space's linked albums that also accepts a new name. Names differing only by case are listed once. The field stays disabled with "Choose a space first" until a space is chosen

#### JSON mode and summary
- [ ] [fork?] The "Workflow JSON" card holds a text-mode JSON editor (dark theme aware) for name, description, enabled, trigger and steps. Valid edits sync back to the visual builder, invalid ones are ignored
- [ ] [fork?] A floating "Workflow summary" button (hidden on phones) opens a side panel with a plain-text WHEN/THEN outline showing the trigger and each numbered FILTER or ACTION step with its settings
- [ ] [fork?] The summary panel has "Copy to clipboard" (shows a check mark after copying) and "Close summary" buttons
- [ ] [fork?] Keyboard shortcut: Escape closes the summary panel

### Web app > Route map > User area
- [ ] `/workflows` and `/workflows/<id>`

## Google Takeout and iCloud imports

### Web app > Import (Google Takeout) [fork]

#### Entry point and wizard
- [ ] [fork] "Import" item in the user sidebar, linking to `/import`. Imora: no upload yet, none of the wizard exists
- [ ] [fork] Five-step wizard with a step indicator: Source, Files, Scan, Review, Import. Finished steps show a check mark
- [ ] [fork] Wizard state lives only in the page: files, scan result, album selection, options and progress

#### Step 1: Source
- [ ] [fork] Google Photos source card, pre-selected, with the hint "Request it at takeout.google.com"
- [ ] [fork] Apple Photos source card, disabled and marked "Coming soon"
- [ ] [fork] Info note "You'll need your Google Takeout export. Don't have one?" with a link to takeout.google.com that opens in a new tab
- [ ] [fork] Next button

#### Step 2: Files
- [ ] [fork] Drag and drop zone for zip files or folders, highlighted while dragging over it
- [ ] [fork] "Select Zip Files" button (.zip, several at once)
- [ ] [fork] "Select Folder" button to pick an extracted folder
- [ ] [fork] Selected files list with the count, each file's size and the total size
- [ ] [fork] "Clear" button to empty the selection
- [ ] [fork] Back and Next buttons. Next is disabled with no files and starts the scan

#### Step 3: Scan
- [ ] [fork] "Scanning Your Library" screen with a progress bar across zips and the current zip name with its index
- [ ] [fork] Shows the file currently being scanned
- [ ] [fork] Live counters: media found so far, items with location, favorites and albums
- [ ] [fork] Cancel button stops the scan and goes back to the Files step
- [ ] [fork] Zips are read in the browser, and zip entries that fail to read are skipped
- [ ] [fork] Recognized media: common photo, RAW (arw, cr2, cr3, dng, nef, orf, raf, rw2) and video (mp4, mov, mkv, mts, and others)
- [ ] [fork] Matches Takeout JSON sidecars to media across naming variants: exact names, `(N)` duplicate numbering, `.supplemental-metadata` suffixes (including truncated ones), and files whose sidecar name is cut short
- [ ] [fork] Edited copies (-edited, -modifié, -bearbeitet, -modificato) share the original's sidecar
- [ ] [fork] Reads from each sidecar: date taken (or creation time), description, GPS (geoData with geoDataExif fallback), favorited and archived
- [ ] [fork] Skips Takeout's own JSON files that are not sidecars (metadata.json, print-subscriptions.json, shared_album_comments.json, user-generated-memory-titles.json)
- [ ] [fork] Albums come from the folders under the Google Photos root. Other Takeout services (YouTube, Drive...) are ignored, and nested folders use the innermost folder name
- [ ] [fork] "Photos from YYYY" folders are flagged as auto-generated

#### Step 4: Review
- [ ] [fork] Summary with counts of photos, videos, items with location, favorites and archived, plus the date range
- [ ] [fork] Warning "N items missing date metadata. File dates will be used instead"
- [ ] [fork] Album list with checkboxes and item counts, showing a "selected / total" header
- [ ] [fork] Auto-generated "Photos from YYYY" albums are dimmed and unchecked by default. All other albums start checked
- [ ] [fork] "Select All" and "Deselect All" album buttons
- [ ] [fork] Option "Import favorites", on by default
- [ ] [fork] Option "Import archived as archived", on by default: sets archive visibility
- [ ] [fork] Option "Import descriptions", on by default
- [ ] [fork] Option "Skip duplicates already in Noodle Gallery", on by default: SHA-1 check against the server before uploading
- [ ] [fork] Back button and an "Import N" start button

#### Step 5: Import
- [ ] [fork] Uploads one file at a time. The upload date comes from Takeout's date taken, or the file date if missing
- [ ] [fork] After each upload, sets GPS, description, archive and original date on the asset
- [ ] [fork] Files already on the server count as skipped but are still added to their albums
- [ ] [fork] After all uploads, creates one album per selected Takeout album with its assets
- [ ] [fork] "Importing Your Library" screen with a "Keep this tab open until complete" note, a progress bar and done/total count
- [ ] [fork] Live counters for imported, skipped, errors and remaining, plus the current file name
- [ ] [fork] Pause and Resume button
- [ ] [fork] "Import Complete" screen with final counts: imported, skipped, errors, albums created
- [ ] [fork] "View Photos" and "View Albums" buttons on the finish screen
- [ ] [fork] Not built yet: the error log is recorded but never shown, and there is no cancel during import or retry of failed files. Unused strings exist for "Retry Failed" and time remaining

### Web app > Route map > User area
- [ ] `/import` Google Takeout import [fork]

### Web app > App shell > Sidebar (user)
- [ ] Import entry [fork]

## Licensing and payments

### Web app > App shell > Purchase and support pages
- [ ] /buy page shows the support content
- [ ] Support content: a "Want to support Noodle Gallery?" card with a Join our Discord button, and a "Star us on GitHub" card [fork]
- [ ] Purchase modal wraps the same support content
- [ ] The purchase activation success screen has a "Show supporter badge" toggle
- [ ] The $25 individual and $100 server option cards remain in the code but nothing renders them

### Web app > User settings > Purchase settings
- [ ] When purchased: "Show supporter badge" toggle
- [ ] Server or individual product key card with activation date
- [ ] Remove product key after confirmation; removing a server key is admin only
- [ ] When not purchased: the support content with Discord and GitHub buttons [fork]

### Server API > Server
- [ ] `DELETE /server/license` deleteServerLicense
- [ ] `GET /server/license` getServerLicense
- [ ] `PUT /server/license` setServerLicense

### Server API > Users
- [ ] `DELETE /users/me/license` deleteUserLicense
- [ ] `GET /users/me/license` getUserLicense
- [ ] `PUT /users/me/license` setUserLicense

### Web app > App shell > Welcome, error and link routes
- [ ] `/link?target=activate_license&licenseKey=&activationKey=` forwards to /buy with the keys

### Web app > App shell > Sidebar bottom info
- [ ] A supporter badge shows when purchased and badge display is on; clicking it opens the purchase settings

## Folders

### Server API > Views (0 of 2)

- [ ] `GET /view/folder` getAssetsByOriginalPath
- [ ] `GET /view/folder/unique-paths` getUniqueOriginalPaths

### Web app > Timeline and timeline-style pages > Folders page
- [ ] Explorer tree sidebar with expand/collapse chevrons and an active folder highlight. Imora: `/view/folder` routes not implemented
- [ ] Breadcrumbs with a root icon, clickable parents and a "to parent" button
- [ ] Subfolder tile grid
- [ ] Folder assets appear in a grid with file names shown and Years/Months/All grouping
- [ ] Selection bar: share, select all, add, favorite
- [ ] Selection menu: download, rotate, date, description, location, archive, locked folder, tag, delete, jobs
- [ ] The asset cache is refreshed when returning to the root

### Web app > Route map > User area
- [ ] `/folders` with `?path=`

### Web app > App shell > Sidebar (user)
- [ ] Folders entry, when folders are enabled and set to show in the sidebar

### Web app > User settings > Feature settings
- [ ] Folders: enable, plus show in sidebar

### Web app > Timeline and timeline-style pages > Grouping and zoom levels [fork]
- [ ] GalleryViewer offers the same Years/Months/All grouping with bucket cards when enabled, used on Folders [fork]

## Tags

### Server API > Tags (0 of 9)

- [ ] `GET /tags` getAllTags
- [ ] `POST /tags` createTag
- [ ] `PUT /tags` upsertTags
- [ ] `PUT /tags/assets` bulkTagAssets
- [ ] `DELETE /tags/{id}` deleteTag
- [ ] `GET /tags/{id}` getTagById
- [ ] `PUT /tags/{id}` updateTag, deprecated
- [ ] `DELETE /tags/{id}/assets` untagAssets
- [ ] `PUT /tags/{id}/assets` tagAssets

### Web app > Timeline and timeline-style pages > Tag modal
- [ ] Combobox of existing tags that can create a new tag inline; chosen tags appear as removable pills; "Tag assets" submit. Imora: tags API not implemented

### Web app > Timeline and timeline-style pages > Tags page
- [ ] Tag tree sidebar and breadcrumbs, with child tag tiles. Imora: tags API not implemented
- [ ] Timeline of the tag's assets, including shared-space assets [fork]. Imora: the timeline API accepts `tagId`, no page
- [ ] Create tag under the current path, with a full-path preview
- [ ] Edit tag name and color; navigates to the new path after a rename
- [ ] Delete tag with confirmation; navigates to the parent
- [ ] Selection bar: share, select all, add, favorite, plus a menu with metadata edits, tag, delete with undo and locked folder

### Web app > Route map > User area
- [ ] `/tags` with `?path=`

### Web app > App shell > Keyboard shortcuts modal (every documented entry)
- [ ] Actions: t tags assets
- [ ] Scope prefix `#` searches tags [fork]. Imora: tags are matched without a prefix

### Web app > App shell > Sidebar (user)
- [ ] Tags entry, when tags are enabled and set to show in the sidebar

### Web app > User settings > Feature settings
- [ ] Tags: enable, plus show in sidebar

### Web app > Timeline and timeline-style pages > Keyboard shortcuts on timelines
- [ ] `T` opens the tag modal whenever the Tag action is mounted

### Web app > Timeline and timeline-style pages > Selection bar actions (per-action behavior)
- [ ] Tag: opens the tag modal for owned assets; needs the tags preference enabled. Imora: tags API not implemented

### Web app > Asset viewer > Actions reachable without a button
- [ ] Add tag (opens the tag modal). Shortcut t. Needs tags enabled in preferences. Also in the command palette.

### Web app > Asset viewer > Keyboard shortcuts in the viewer
- [ ] t: add tag.

### Web app > Asset viewer > Detail (info) panel
- [~] Tags shown as badges that link to the tag. The owner can remove a tag or add one. Imora: plain badges, no links, no editing.
- [ ] Tag modal: search tags, create a new tag inline, add several tags at once.

### Web app > Asset viewer > Contextual filters from the detail panel [fork]
- [ ] Filter by tag, with a separate "View tag" link. [fork]

### Web app > Albums > Selection bar inside an album
- [ ] Tag appears when tags are turned on in your preferences and every selected photo is yours.

### Web app > Command palette (global search) [fork] > Prefixes
- [ ] [fork] `#` shows only tags. On its own it lists the 5 most recently updated tags

### Web app > Command palette (global search) [fork] > Result sections
- [~] [fork] Tags: the top 5 matches, after 2 characters. Above 20,000 tags this section turns off with a pointer to the Tags page. Imora: the top 3 from the first character, filtered in the browser, no limit on tag count

### Web app > Command palette (global search) [fork] > Previews (lg screens and up)
- [ ] [fork] Tag: 6 tagged photos, or "No photos tagged yet"

## Partners

### Server API > Partners (0 of 5)

- [ ] `GET /partners` getPartners
- [ ] `POST /partners` createPartner
- [ ] `DELETE /partners/{id}` removePartner
- [ ] `POST /partners/{id}` createPartnerDeprecated, deprecated
- [ ] `PUT /partners/{id}` updatePartner

### Web app > User settings > Sharing (partners)
- [ ] Partner cards with avatar, name and email. Imora: partners API is missing
- [ ] "Shared with partner" block listing what the partner can access (assets, location)
- [ ] Stop sharing with a partner (X button) after confirmation
- [ ] "Shared from partner" block with a "Show in timeline" toggle
- [ ] Add partner modal: multi-select users not already partners, or "shared with all users" when none remain
- [ ] Upstream's cluster-group half of this page is removed [fork]. Imora: has no sharing settings at all

### Web app > Timeline and timeline-style pages > Partner timeline
- [ ] Partner's timeline with stacks, a "{user}'s photos" header and a back arrow to Sharing. Imora: partners API not implemented
- [ ] Selection bar: share, add to album or space, download

### Web app > Sharing > Partner timeline (/partners/[userId])
- [ ] The partner timeline shows the partner's timeline photos, stacks included, under the title "{user}'s photos". Imora: needs partners
- [ ] The back arrow returns to the sharing page. Imora: needs partners
- [ ] [fork] A grouping bar changes the timeline grouping and keeps your scroll position. It is hidden while selecting or when the timeline is empty. Imora: needs partners
- [ ] [fork] Clicking a time bucket zooms into a finer grouping at that date, except while selecting. Imora: needs partners
- [ ] The selection toolbar has create link, add to album and download, and adds its bulk actions to the command palette. Imora: needs partners
- [ ] Escape clears the selection. Imora: needs partners

### Web app > Sharing > Partner settings (user settings, Sharing)
- [ ] The partner list shows every partner in either direction, with avatar, name and email. Imora: no partners API or settings section
- [ ] For partners you share with, a "Shared with {partner}" block lists what they can see: your photos and videos except archived and deleted ones, and your location data. Imora: needs partners
- [ ] The "Stop sharing your photos with this user" button asks for confirmation, then removes the partner. It only appears for partners you share with. Imora: needs partners
- [ ] For partners who share with you, a "Show in timeline" switch adds their photos to your timeline. Imora: needs partners
- [ ] The "Add partner" button opens the partner selection modal. Imora: needs partners
- [ ] The partner selection modal lists every user except you and the people you already share with. Imora: needs partners
- [ ] You can select several users in the modal. Clicking a selected user deselects them. Imora: needs partners
- [ ] The "Add" button appears once at least one user is selected, and it creates a partner share for each one. Imora: needs partners
- [ ] When nobody is left to share with, the modal says "Looks like you shared your photos with all users...". Imora: needs partners
- [ ] [fork] The upstream cluster group settings were removed from this page, so only partner sharing remains. Imora: a Sharing settings section with upstream's cluster groups, members, invites sent and received, leave and recognise faces again, and an overview of person shares per user, no partners

### Web app > Route map > User area
- [ ] `/partners/<userId>`

### Web app > Sharing > Sharing page (/sharing)
- [ ] The Sharing page lists the partners who share their library with you, each with avatar, name and email. Imora: no /sharing page, needs partners
- [ ] Clicking a partner card opens that partner's photo timeline. Imora: needs partners
- [ ] The partners section and its divider only appear when at least one partner shares with you. Imora: needs partners

### Web app > Fork concepts > Other fork concepts found by tree search > Face identity, suggestions and space face jobs
- [ ] [fork] Partner sharing settings leave out upstream's cluster groups half; shared spaces and face identity take its place. Imora: no partner sharing settings or /partners routes

## User groups [fork]

### Server API > User Groups (0 of 6)

- [ ] `GET /user-groups` getAllGroups
- [ ] `POST /user-groups` createGroup
- [ ] `DELETE /user-groups/{id}` removeGroup
- [ ] `GET /user-groups/{id}` getGroup
- [ ] `PATCH /user-groups/{id}` updateGroup
- [ ] `PUT /user-groups/{id}/members` setMembers

### Web app > User settings > User groups [fork]
- [ ] List groups with color dot, name, member count and up to 5 member avatars plus an overflow count [fork]. Imora: user groups API is missing
- [ ] Empty state: "Create groups to quickly select multiple people when sharing" [fork]
- [ ] Create or edit a group: name, color picker, searchable member picker, removable member chips [fork]
- [ ] Delete a group after confirmation [fork]

### Web app > Fork concepts > User groups

#### Managing groups (Account settings)
- [ ] [fork] "User groups" section in user settings: "Create and manage groups of users for quick sharing". Imora: no /user-groups routes
- [ ] [fork] Group list shows each group's color dot, name and member count
- [ ] [fork] Up to 5 member avatars per group, then a "+N" overflow badge
- [ ] [fork] Empty state: "Create groups to quickly select multiple people when sharing."
- [ ] [fork] "Create group" button
- [ ] [fork] Edit (pencil) button on each group
- [ ] [fork] Delete button asks "Delete group ...? This won't affect any albums or spaces already shared with these users."

#### Group modal
- [ ] [fork] "Create group" or "Edit group" modal with a Name field (required, max 100 characters, focused on open)
- [ ] [fork] Color picker with 10 colors: primary, pink, red, yellow, blue, green, purple, orange, gray, amber
- [ ] [fork] Member picker listing every user except you, with avatar, name and email, and search by name or email
- [ ] [fork] Click a user to add or remove them. Selected members show as removable chips
- [ ] [fork] Saving updates the group's name, color and members

#### Using groups when sharing
- [ ] [fork] Sharing an album with users shows quick-select group chips with the number of members who can still be added
- [ ] [fork] Clicking a group chip selects its members who are not already on the album. Clicking again removes them, except members also covered by another selected group. Active chips take the group's color
- [ ] [fork] Groups whose members are all already on the album are hidden
- [ ] [fork] The same group chips appear when adding members to a space, skipping people who are already members

### Web app > Albums > Invite users modal
- [ ] [fork] User group chips (colored, with a count of eligible members) select or deselect every member of the group. A user stays selected while another active group still covers them.
- [ ] [fork] User groups used by the invite modal are created, edited (name, color, members) and deleted in user settings.

## Android APK links (Obtainium)

### Server API > Operations > Server (0 of 1)

- [ ] `GET /server/apk-links` getApkLinks

### Web app > App shell > Mobile app download modals

- [ ] Obtainium configurator: pick an APK variant (arm64-v8a, armeabi-v7a, universal, x86_64), server URL and API key
- [ ] The Obtainium "Create API key" button creates an "Obtainium" key with the `server.apkLinks` permission
- [ ] Once all fields are filled, the modal shows an Obtainium deep-link badge

### Web app > Fork concepts > Other fork concepts found by tree search > Cast, heatmap, Obtainium (checked, mostly upstream)

- [ ] Obtainium configurator in the Utilities menu and mobile app onboarding. It picks the architecture variant, the URL and an API key (with a "create API key" button) and builds the link. This is upstream Immich; only the strings are rebranded to Noodle Gallery
