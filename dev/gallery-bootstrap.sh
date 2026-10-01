#!/usr/bin/env bash
# dumps the database gallery 5.7.0 creates on its first start, once per vector extension, into
# crates/imora-core/src/db/bootstrap/, where imora takes it from to set up an empty database.
# gallery's api worker migrates a fresh postgres, then the schema and the rows of the migration
# tables are dumped. the microservices worker stays off, its geodata import is imora's own.
# usage: dev/gallery-bootstrap.sh [pgvector|vectorchord]...
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/crates/imora-core/src/db/bootstrap"
gallery=ghcr.io/open-noodle/gallery-server:v5.7.0
name=imora-gallery-bootstrap
tmp="$(mktemp -d)"
mkdir -p "$out"

cleanup() {
  docker rm -f -v "$name-gallery" "$name-pg" "$name-redis" >/dev/null 2>&1 || true
  docker network rm "$name" >/dev/null 2>&1 || true
}
trap 'cleanup; rm -rf "$tmp"' EXIT

# waits until the container's logs match a pattern, fails when they show an error first.
wait_for() {
  for _ in $(seq 1 120); do
    if docker logs "$1" 2>&1 | grep -q "$2"; then return 0; fi
    if docker logs "$1" 2>&1 | grep -qE "ERROR|Error:"; then docker logs "$1" 2>&1 | tail -30 >&2; return 1; fi
    sleep 1
  done
  echo "timed out waiting for $1" >&2
  return 1
}

# the database's own settings as statements that apply them to whichever database runs them.
database_settings() {
  docker exec -i "$name-pg" psql -U postgres -d immich -At <<'SQL'
select 'DO $$ BEGIN EXECUTE format(' || quote_literal('ALTER DATABASE %I SET ' || name || ' TO ' || replace(
    case when name = 'search_path' or value ~ '^[A-Za-z0-9_.-]+$' then value else quote_literal(value) end, '%', '%%'))
  || ', current_database()); END $$;'
from (select split_part(setting, '=', 1) as name, substr(setting, length(split_part(setting, '=', 1)) + 2) as value
  from pg_db_role_setting, unnest(setconfig) setting
  where setdatabase = (select oid from pg_database where datname = current_database()) and setrole = 0) settings;
SQL
}

dump() {
  local variant=$1 image=$2
  cleanup
  docker network create "$name" >/dev/null
  docker run -d --name "$name-redis" --network "$name" --memory 256m valkey/valkey:9 >/dev/null
  docker run -d --name "$name-pg" --network "$name" --memory 1g --cpus 2 \
    -e POSTGRES_PASSWORD=postgres -e POSTGRES_DB=immich "$image" >/dev/null
  wait_for "$name-pg" "database system is ready to accept connections" || true
  until docker exec "$name-pg" pg_isready -U postgres -d immich -h 127.0.0.1 >/dev/null 2>&1; do sleep 1; done

  database_settings >"$tmp/settings"
  docker run -d --name "$name-gallery" --network "$name" --memory 2g --cpus 4 --tmpfs /data \
    -e DB_URL="postgresql://postgres:postgres@$name-pg:5432/immich" -e DB_VECTOR_EXTENSION="$variant" \
    -e REDIS_HOSTNAME="$name-redis" -e IMMICH_MEDIA_LOCATION=/data -e IMMICH_WORKERS_INCLUDE=api "$gallery" >/dev/null
  wait_for "$name-gallery" "Immich Server is listening"
  docker stop "$name-gallery" >/dev/null

  local file="$out/$variant.sql"
  {
    echo "-- the database gallery 5.7.0 creates on its first start with $variant, from dev/gallery-bootstrap.sh."
    # psql's meta commands go, and the settings that only exist on newer postgres. postgres prints
    # `"col" IN ('a', 'b')` on a varchar as a cast array that parses back into another expression,
    # so those go back to the IN lists gallery wrote.
    docker exec "$name-pg" pg_dump -U postgres -d immich --schema-only --no-owner --no-privileges |
      grep -v '^\\' | grep -v '^SET transaction_timeout' |
      perl -pe 's{\(([^()]+)\)::text = ANY \(\(ARRAY\[([^\]]+)\]\)::text\[\]\)}{my ($c, $v) = ($1, $2); $v =~ s/::character varying//g; "$c IN ($v)"}ge'
    docker exec "$name-pg" pg_dump -U postgres -d immich --data-only --inserts --no-owner --no-privileges \
      -t kysely_migrations -t kysely_migrations_lock -t migration_overrides |
      grep -v '^\\' | grep -v '^SET transaction_timeout'
    # settings gallery stores on the database itself, like vectorchord's probes.
    database_settings | grep -vxF -f "$tmp/settings" || true
  } >"$file"
  gzip -9nf "$file"
  echo "$variant: $(docker exec "$name-pg" psql -U postgres -d immich -Atc 'select count(*) from kysely_migrations') migrations, $(stat -c %s "$file.gz") bytes"
}

variants=("$@")
[ ${#variants[@]} -gt 0 ] || variants=(pgvector vectorchord)
for variant in "${variants[@]}"; do
  case "$variant" in
    pgvector) dump pgvector pgvector/pgvector:pg17 ;;
    vectorchord) dump vectorchord ghcr.io/immich-app/postgres:14-vectorchord0.4.3-pgvectors0.2.0 ;;
    *) echo "unknown variant $variant" >&2; exit 1 ;;
  esac
done
