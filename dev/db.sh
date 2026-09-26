#!/usr/bin/env bash
# manage a throwaway local postgres cluster seeded with the immich auth schema.
# usage: dev/db.sh start|stop|reset|psql
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
data="$root/.dev/pg"
port="${IMORA_DEV_DB_PORT:-5433}"
bin="$(dirname "$(command -v initdb || echo /opt/homebrew/opt/postgresql@17/bin/initdb)")"
psql=("$bin/psql" -h /tmp -p "$port" -U postgres)

case "${1:-start}" in
  start)
    if [ ! -d "$data" ]; then
      "$bin/initdb" -D "$data" -U postgres --auth=trust -E UTF8 >/dev/null
    fi
    "$bin/pg_ctl" -D "$data" -o "-p $port -k /tmp" -l "$root/.dev/pg.log" status >/dev/null ||
      "$bin/pg_ctl" -D "$data" -o "-p $port -k /tmp" -l "$root/.dev/pg.log" -w start
    if ! "${psql[@]}" -d immich -c 'select 1' >/dev/null 2>&1; then
      "${psql[@]}" -d postgres -qc 'create database immich'
      "${psql[@]}" -d immich -v ON_ERROR_STOP=1 -q -f "$root/dev/schema.sql" -f "$root/dev/seed.sql"
    fi
    echo "DB_URL=postgresql://postgres@localhost:$port/immich"
    ;;
  stop) "$bin/pg_ctl" -D "$data" -w stop ;;
  reset)
    "${psql[@]}" -d postgres -qc 'drop database if exists immich with (force)'
    exec "$0" start
    ;;
  psql) exec "${psql[@]}" -d immich "${@:2}" ;;
esac
