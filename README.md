# Imora

A clean room reimplementation of the [Immich](https://github.com/immich-app/immich) and
[Noodle Gallery](https://github.com/open-noodle/gallery) server in Rust, with a new web app.
Imora speaks the same HTTP API and runs on an existing Immich database, so it can take over from
a running instance.

## Layout

| path      | what                                                                       |
| --------- | -------------------------------------------------------------------------- |
| `server/` | the api server: Tokio, axum, and Toasty models mapped onto the Immich schema |
| `web/`    | the web app: Solid 2, `@solidjs/router`, Vite, built with Bun             |
| `dev/`    | local database scripts, a mock OpenID provider and the e2e checks         |
| `deploy/` | systemd unit and deploy script for the Proxmox container                  |

## Implemented so far

- password login, logout, token validation, change password
- OAuth / OpenID Connect: authorize with PKCE, callback, account link and unlink, mobile redirect,
  back-channel logout, RP initiated logout with `id_token_hint`
- sessions (cookies, bearer, `x-immich-*` headers), child sessions, PIN code and locked sessions
- API keys with permission checks
- `/server/{ping,version,config,features,about}` and `/users/me`

Shared links are not supported yet, so shared link keys are rejected.

## Development

Requirements: Rust nightly, Bun, Node 22.12+ (Vite), PostgreSQL 17 client and server binaries.

```sh
dev/db.sh start            # local postgres on :5433 with the immich auth schema and seed data
cp .env.example .env
cargo run                  # api on http://localhost:2284
bun dev/mock-oidc.ts       # mock openid provider on http://localhost:9999
cd web && bun run dev      # web app on http://localhost:5173, proxies /api
```

Seeded accounts are `admin@imora.local` and `user@imora.local`, both with the password `password`.
The mock provider logs in as the admin unless the authorize url carries `login_hint=user` or
`login_hint=new`.

Checks:

```sh
cargo test                                  # unit tests
dev/db.sh reset && bun dev/e2e.ts           # end to end auth checks, restart the server after a reset
cd web && bun run build                     # type check and build
```

`dev/schema.sql` is the subset of the Gallery schema Imora uses. Imora never migrates the
database: the schema belongs to Immich, and Toasty only reads and writes the columns it models.

## Deployment

`deploy/deploy.sh` cross compiles the server with `cargo zigbuild`, builds the web app and installs
both in the Immich container (`pct 106`) as the `imora` systemd service on port 2284. The service
reads the database settings from `/opt/immich/.env`. Caddy (`pct 101`) serves it at
`https://next.photos.vexcited.com`.
