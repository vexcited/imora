## Install

Imora is two programs: `imora`, the server with the web app built in,
and `imora-ml`, the machine learning service.

Every release carries both binaries for `amd64` and `arm64`, as `imora-linux-<arch>` and `imora-ml-linux-<arch>`, each with its `.sha256`.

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
