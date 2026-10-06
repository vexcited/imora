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

Imora never migrates the database: the schema belongs to Immich. On a database with no tables it creates the one
Gallery 5.7.0 creates on its first start, migration rows included, so Gallery accepts it later: Gallery's own
database after its migrations, dumped once with pgvector and once with VectorChord into
`crates/imora-core/src/db/bootstrap/`. Imora picks the dump like Gallery picks its extension
(`DB_VECTOR_EXTENSION`, else VectorChord before pgvector), under Gallery's migration lock. A database with tables
is left as it is. Queries go through tokio-postgres with a `deadpool-postgres` pool, each statement prepared once
per connection. The auth and settings rows are plain structs with their own sql
(`crates/imora-core/src/db/models.rs`), everything else is sql written after Gallery's queries.
