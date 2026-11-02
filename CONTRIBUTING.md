# Contributing

Requirements: Rust nightly, NASM (libjpeg-turbo is built without its simd code otherwise), Bun, Node 22.12+ (Vite),
PostgreSQL with pgvector or VectorChord, and Redis for the job queues and the socket cluster.

Both binaries read a `.env` at the root of the checkout, create it with your database and redis:

```sh
DB_URL=postgresql://postgres@localhost:5432/imora?sslmode=disable
IMORA_PORT=2284
IMORA_MEDIA_LOCATION=./upload
RUST_LOG=imora=debug,tower_http=info
IMORA_MACHINE_LEARNING_URL=http://localhost:3003
REDIS_HOSTNAME=localhost
REDIS_PORT=6379
```

```sh
cargo run --bin imora                # api on http://localhost:2284
cargo run --release --bin imora-ml   # optional, machine learning on http://localhost:3003
cd web && bun run dev                # web app on http://localhost:5173, proxies /api
cargo test                           # unit tests
cd web && bun run build              # type check and build
```

The server serves the web app it was built with: `web/dist` is compiled into the binary, so build the web app
before a release build. `IMORA_WEB_ROOT` serves another folder instead. The server listens on 2283 unless
`IMORA_PORT` says otherwise, the `.env` above moves it to 2284, where the web app's dev server proxies `/api`.

The schema is Noodle Gallery 5.10's with Immich 3.4.0-rc.1's migrations. On a database with no tables Imora first
creates the one Gallery 5.7.0 creates on its first start, migration rows included: Gallery's own database after its
migrations, dumped once with pgvector and once with VectorChord into `crates/imora-core/src/db/bootstrap/`. Imora
picks the dump like Gallery picks its extension (`DB_VECTOR_EXTENSION`, else VectorChord before pgvector). Then it
runs the migrations the database lacks like Gallery's runner, under Gallery's migration lock and in one transaction:
upstream rows in `kysely_migrations`, fork rows in `gallery_migrations`, both in one name order
(`crates/imora-core/src/db/migrations.rs`). The upstream migrations after Immich 3.2 and every fork migration are
ported in `crates/imora-core/src/db/migrations/`, as the sql Gallery runs, or as rust where Gallery's migration has
logic. Imora's own migrations come after both, in `imora_migrations` with its own lock table: they build Gallery's
design for adopting upstream's person groups ahead of Gallery, each named after the slice of the design it
implements, with the sql that undoes it for `imora hand-back` next to it. A database with tables but no `kysely_migrations` is left as it is. `cargo test -p imora-core --test
migrations -- --ignored` runs the bootstrap alone on the database in `IMORA_MIGRATE_URL`.

Queries go through tokio-postgres with a `deadpool-postgres` pool, each statement prepared once per connection. The
auth and settings rows are plain structs with their own sql (`crates/imora-core/src/db/models.rs`), everything else
is sql written after Gallery's queries.
