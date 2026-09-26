#!/usr/bin/env bash
# manage a throwaway local postgres cluster seeded with the immich schema, and a redis for jobs.
# usage: dev/db.sh start|stop|reset|psql
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
data="$root/.dev/pg"
port="${IMORA_DEV_DB_PORT:-5433}"
bin="$(dirname "$(command -v initdb || echo /opt/homebrew/opt/postgresql@17/bin/initdb)")"
psql=("$bin/psql" -h /tmp -p "$port" -U postgres)
redis_port="${IMORA_DEV_REDIS_PORT:-6390}"

# jobs imora queues land here, nothing consumes them locally.
start_redis() {
  command -v redis-server >/dev/null || return 0
  redis-cli -p "$redis_port" ping >/dev/null 2>&1 ||
    redis-server --port "$redis_port" --dir "$root/.dev" --save "" --daemonize yes \
      --logfile "$root/.dev/redis.log" >/dev/null
}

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
    start_redis
    echo "DB_URL=postgresql://postgres@localhost:$port/immich"
    echo "REDIS_HOSTNAME=localhost REDIS_PORT=$redis_port"
    ;;
  stop)
    redis-cli -p "$redis_port" shutdown nosave >/dev/null 2>&1 || true
    "$bin/pg_ctl" -D "$data" -w stop
    ;;
  reset)
    "${psql[@]}" -d postgres -qc 'drop database if exists immich with (force)'
    exec "$0" start
    ;;
  psql) exec "${psql[@]}" -d immich "${@:2}" ;;
esac
