## Install

Imora is two programs: `imora`, the server with the web app built in,
and `imora-ml`, the machine learning service.

Every release carries `imora-<version>-linux-<amd64|arm64>.tar.gz` with both binaries, built on Debian 13 so
they run on glibc 2.41 and newer.

To build both from source, the requirements are in [CONTRIBUTING.md](CONTRIBUTING.md):

```sh
cd web && bun install --frozen-lockfile && bun run build && cd ..
cargo build --release --locked --bin imora --bin imora-ml
```

## Migrating from Immich or Noodle Gallery

Imora works on the database and the files Noodle Gallery 5.7.0 leaves, and never migrates the schema. Once it
runs, going back is a matter of starting Gallery again on the same database and files.

- **Noodle Gallery up to 5.7.0** switches directly.
- **Immich up to 3.2** first starts Noodle Gallery 5.7.0 once, which migrates the database to its schema, then
  switches. Immich 3.3 and later add migrations Gallery 5.7.0 does not know, it cannot take them over yet.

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

1. From Immich up to 3.2: start Noodle Gallery 5.7.0 once on the database, wait for `Immich Server is listening`,
   then stop it.
2. Stop the old server and machine learning service.
3. Rename the variables in `.env` as above, with `DB_*` pointing at the existing database and
   `IMORA_MEDIA_LOCATION` at the existing media folder. Moving the media is fine: Imora rewrites the stored paths on
   its first start, like Immich does when its media folder moves.
4. Start `imora` and `imora-ml`. Point the machine learning url in the admin settings at `imora-ml` if it moved.
5. Once it works, remove the old install. Keep the database dump until you are sure.

## Inspiration

- [Immich](https://github.com/immich-app/immich)
- [Noodle Gallery](https://github.com/open-noodle/gallery)
