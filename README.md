## Install

Imora is two programs: `imora`, the server with the web app built in,
and `imora-ml`, the machine learning service.

### Docker

`docker/compose.yml` has the shape of Immich's compose file, with Imora's images:

```sh
mkdir imora && cd imora
curl -fsSLO https://code.vexcited.com/imora/imora/raw/branch/main/docker/compose.yml
curl -fsSL -o .env https://code.vexcited.com/imora/imora/raw/branch/main/docker/example.env

# Make sure you go through `.env` to put your real variables.
docker compose up -d
```

On `amd64` the machine learning image also comes as `-cuda` and `-openvino`, `docker/hwaccel.ml.yml` and `docker/hwaccel.transcoding.yml` pass the devices through.

### Proxmox VE

Run on the Proxmox host, it creates an Ubuntu 26.04 container with everything in it:

```sh
bash -c "$(curl -fsSL https://code.vexcited.com/imora/imora/raw/branch/main/proxmox/ct/imora.sh)"
```

Inside the container, `update` installs the latest release. `proxmox/install/imora-install.sh` also installs
Imora on any Ubuntu 26.04 machine.

### Binaries

Every release carries `imora-<version>-linux-<amd64|arm64>.tar.gz` with both binaries. The systemd units are
the ones `proxmox/install/imora-install.sh` writes.

## Migrating from Immich or Noodle Gallery

Imora works on the database and the files Noodle Gallery 5.7.0 leaves, and never migrates the schema. Once it
runs, going back is a matter of starting Gallery again on the same database and files.

- **Noodle Gallery up to 5.7.0** switches directly.
- **Immich up to 3.2** first starts Noodle Gallery 5.7.0 once, which migrates the database to its schema, then
  switches. Immich 3.3 and later add migrations Gallery 5.7.0 does not know, it cannot take them over yet.

Make a database dump before anything, Imora has no backup feature:

```sh
docker exec -t immich_postgres pg_dumpall --clean --if-exists --username=postgres | gzip > dump.sql.gz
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

### Docker

1. From Immich up to 3.2: replace the server image with `ghcr.io/open-noodle/gallery-server:v5.7.0`, run
   `docker compose up -d`, wait for `Immich Server is listening` in `docker compose logs immich-server`, then
   `docker compose down`.
2. In `docker-compose.yml`, replace the server image with `code.vexcited.com/imora/imora:<version>` and the
   machine learning one with `code.vexcited.com/imora/imora-ml:<version>`, adding `-cuda` or `-openvino` when the
   old one had it. Keep the volumes, the database and redis services as they are: the media stays mounted at
   `/data`, where the database's paths point. Rename the `immich-machine-learning` service to
   `imora-machine-learning`, the url Imora's settings default to, or set that url in the admin settings.
3. Rename the variables in `.env` as above. In the machine learning service, `IMMICH_PORT` becomes
   `IMORA_ML_PORT`.
4. `docker compose up -d`.

Installs from before Immich 1.137 mount the media at `/usr/src/app/upload`. Keep that mount, or mount it at
`/data`: Imora rewrites the stored paths on its first start, like Immich does when its media folder moves.

### Proxmox

For the community-scripts Immich LXC, a Gallery install, or any install with systemd units:

1. Stop and disable the old services, `systemctl disable --now immich-web immich-ml`.
2. Run `proxmox/install/imora-install.sh` with `IMORA_EXISTING=1`, it installs Imora next to the old install
   and leaves the database and media alone.
3. Write `/opt/imora/.env` from the old `.env`, renamed as above, with `DB_*` pointing at the existing database
   and `IMORA_MEDIA_LOCATION` at the existing media folder. Moving the media is fine: point
   `IMORA_MEDIA_LOCATION` at the new folder and Imora rewrites the stored paths on its first start.
4. `systemctl enable --now imora imora-ml`.
5. Once it works, remove the old install. Keep the database dump until you are sure.

## Inspiration

- [Immich](https://github.com/immich-app/immich)
- [Noodle Gallery](https://github.com/open-noodle/gallery)
