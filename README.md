# Imora

A clean room reimplementation of the [Immich](https://github.com/immich-app/immich) and
[Noodle Gallery](https://github.com/open-noodle/gallery) server in Rust, with a new web app.
Imora speaks the same HTTP API and runs on an existing Immich database, so it can take over from
a running instance.

## Layout

| path      | what                                                                       |
| --------- | -------------------------------------------------------------------------- |
| `server/` | the api server: Tokio, axum, and Toasty models mapped onto the Immich schema |
| `web/`    | the web app: Solid 2, `@solidjs/router`, `@solidjs/meta`, UnoCSS, unplugin-icons, Vite, Bun |
| `dev/`    | local database, mock OpenID provider, e2e and parity checks, Gallery API contract |
| `deploy/` | systemd unit and deploy script for the Proxmox container                  |

## Implemented so far

- password login, logout, token validation, change password
- OAuth / OpenID Connect: authorize with PKCE, callback, account link and unlink, mobile redirect,
  back-channel logout, RP initiated logout with `id_token_hint`
- sessions (cookies, bearer, `x-immich-*` headers), child sessions, PIN code and locked sessions
- API keys with permission checks
- `/server/{ping,version,config,features,about}`, `/users/me` and `/users/:id/profile-image`,
  OAuth logins import the provider `picture` claim as a thumbnail in the configured format when
  the user has no profile picture

- timeline: `/timeline/{buckets,bucket,bucket-covers}` with every filter of gallery's `TimeBucketDto`
  except shared spaces and ocr, which fail with a 500 instead of answering differently, and
  `/assets/:id/thumbnail`. The web app shows the whole library as a justified grid by month and
  day with a date scrubber on the right.

- albums: every `/albums` route (list with filters, statistics, names, create, update, delete, map
  markers, adding and removing assets, sharing with roles, leaving), `/activities` comments and
  likes, and `GET /users` for sharing. Invites and new photos write the same in app notifications as
  gallery's jobs (updates after gallery's five minute delay), emails are not sent yet. The web app
  has an albums page, album pages with sharing, activity, cover and sort order, and adding photos
  from the timeline selection.

- shared links: every `/shared-links` route (album and individual links, passwords with gallery's
  cookie, custom slugs, expiry, hidden metadata, adding and removing assets), and shared link
  credentials on the album, timeline and thumbnail routes. Links created from a shared space fail
  with a 500. `/share/:key` and `/s/:slug` carry gallery's open graph tags. The web app has a link
  dialog on albums and the photos selection, a shared links page and the public share page.

- downloads: `/download/info` and `/download/archive` (stored zips streamed as files are read, form
  posts included) and `/assets/:id/original`. Albums, selections and shared links can be downloaded
  from the web app.

- asset viewer: `GET/PUT/PATCH /assets/:id`, bulk `PUT/PATCH/DELETE /assets`, `/assets/:id/ocr`,
  `/assets/:id/video/playback`, `/trash/restore/assets` and `/stacks/:id`. The web app opens photos
  and videos from the photos, album, person and share pages at `<page>/photos/:id` with zoom, pinch,
  swipes, keyboard shortcuts, live photos, stacks, the ocr overlay and a details panel where owners
  edit the description and date. Owners can favorite, archive, trash, share and add to albums from the
  viewer, album members can set the cover or remove the photo.

- people: every `/people` route (the identity based list, search, statistics, one person, their faces
  and face crops, create, update, hide, delete, merge, same person merges, separating a profile,
  representative faces, reassigning), `/faces` (list, draw, reassign, remove), face suggestions and
  `GET /search/person`, plus person filters on the timeline. Shared space profiles and merges that
  would combine another user's people fail with a 500. The web app has a people page (people and pets,
  search, hiding), person pages with their timeline, renaming, birthdays, portraits, merging, moving
  photos to someone else and reviewing suggestions, and a face editor in the viewer.

- search: every `/search` route. Metadata, smart (clip) and random search, statistics, large assets,
  the smart search facets, explore, places, cities and the suggestion lists, all running gallery's
  flat search. Like the fork, the structured `filter` tree is validated and then refused. Smart search
  asks gallery's machine learning server to encode the text, a request, not a job. Searches that would
  reach a shared space fail with a 500. The web app has a search palette in the header (`/` or ⌘K)
  with smart, file name, description and text modes and live people, place, album and tag matches, a
  search page with removable chips and a filter panel, "show similar photos" in the viewer, and
  explore and places pages.

- jobs: imora queues no background jobs, so nothing it does races the gallery it runs next to. What
  gallery's workers would do after a request (sidecar writes, thumbnails, person portraits, notification
  emails, emptying the trash, suggestion scans) does not happen until gallery itself gets there.

## API compatibility

Imora answers exactly like Noodle Gallery 5.7.0 on the routes it implements: status codes,
bodies, validation errors (zod issues), json syntax errors (v8 messages), cookies, ETags,
the helmet and correlation id headers, and the express 404 page. Tokens, API keys, PIN codes and
passwords are stored the same way, so a session or key made by one server works on the other.
Four tools keep it that way:

- `dev/flows.ts` replays full auth flows (sign up, login, sessions, PIN codes, API keys, OAuth
  with every provider failure mode, back-channel logout...) against a throwaway Gallery and Imora
  sharing an empty database, and diffs every response and the rows left behind. Each flow runs
  twice with the servers swapped, so tokens minted by Gallery are used on Imora and the reverse.
  `dev/parity-env.sh up` sets that pair up on the Gallery container (own database, redis and mock
  provider, nothing touches the real instance), `run [filter]` runs the flows, `down` removes it.
  Gallery's job queues stay paused there apart from notifications, so both servers are compared
  without the work gallery's workers would do afterwards.
- `bun dev/parity.ts` sends the same requests to Gallery and Imora and diffs the responses.
  Both share one database, so it only sends requests that read or get rejected before writing.
  Set `PARITY_API_KEY` to an API key to include authenticated requests.
- `bun dev/e2e.ts` checks every successful response against Gallery's OpenAPI document
  (`dev/gallery-openapi.json`) and compares validation errors with the ones zod 4.4.3 produces
  for Gallery's schemas (`dev/contract.ts`).
- `server/tests/v8_json_errors.json` holds `JSON.parse` messages recorded from node.
- `dev/gallery-sql.sh` prints the sql a gallery repository method builds and `dev/gallery-zod.sh`
  runs gallery's compiled zod dtos on an input, both against the deployed gallery source.

## Development

Requirements: Rust nightly, Bun, Node 22.12+ (Vite), PostgreSQL 17 client and server binaries with pgvector.

```sh
dev/db.sh start            # local postgres on :5433 with pgvector, the immich schema and seed data
cp .env.example .env
cargo run                  # api on http://localhost:2284
bun dev/mock-oidc.ts       # mock openid provider and clip text encoder on http://localhost:9999
cd web && bun run dev      # web app on http://localhost:5173, proxies /api
```

Seeded accounts are `admin@imora.local` and `user@imora.local`, both with the password `password`.
The mock provider logs in as the admin unless the authorize url carries `login_hint=user` or
`login_hint=new`.

Checks:

```sh
(cd dev && bun install)                     # tooling for the checks below
cargo test                                  # unit tests
dev/db.sh reset && bun dev/e2e.ts           # end to end checks, restart the server after a reset
bun dev/seed.ts                             # timeline fixtures with thumbnails in .dev/media
bun dev/parity.ts                           # compare with gallery, after deploying
dev/parity-env.sh up && dev/parity-env.sh run  # full flows against an isolated gallery, then `down`
cd web && bun run build                     # type check and build
```

`dev/schema.sql` is the subset of the Gallery schema Imora uses. Imora never migrates the
database: the schema belongs to Immich, and Toasty only reads and writes the columns it models.

## Deployment

`deploy/deploy.sh` cross compiles the server with `cargo zigbuild`, builds the web app and installs
both in the Immich container (`pct 106`) as the `imora` systemd service on port 2284. The service
reads the database settings from `/opt/immich/.env`. Caddy (`pct 101`) serves it at
`https://next.photos.vexcited.com`.
