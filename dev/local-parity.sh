#!/usr/bin/env bash
# runs dev/flows.ts on this machine against two imora builds sharing a throwaway `imora_parity`
# database: a reference build on :2285 in the role of gallery, and the build under test on :2286.
# rewrites are checked against the build before them this way, byte for byte, without the container.
#
#   dev/local-parity.sh up [reference binary] [candidate binary]   # defaults: .dev/parity/imora-reference, target/release/imora
#   dev/local-parity.sh run [flow filter]
#   dev/local-parity.sh down
#
# needs dev/db.sh start (postgres on :5433, redis on :6390) and bun.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
dir=$root/.dev/parity
port=${IMORA_DEV_DB_PORT:-5433}
bin=$(dirname "$(command -v postgres || ls -d /opt/homebrew/opt/postgresql@17/bin/postgres)")
psql=("$bin/psql" -h /tmp -p "$port" -U postgres)
mkdir -p "$dir"

server_env() { # role port redis-db
  cat <<ENV
DB_URL=postgresql://postgres@localhost:$port/imora_parity?sslmode=disable
IMORA_PORT=$2
IMORA_HOST=127.0.0.1
IMMICH_MEDIA_LOCATION=$dir/upload
IMMICH_MACHINE_LEARNING_URL=http://127.0.0.1:9999
REDIS_HOSTNAME=localhost
REDIS_PORT=6390
REDIS_DBINDEX=$3
RUST_LOG=warn
FFMPEG_PATH=${FFMPEG_PATH:-/opt/homebrew/opt/ffmpeg-full/bin/ffmpeg}
FFPROBE_PATH=${FFPROBE_PATH:-/opt/homebrew/opt/ffmpeg-full/bin/ffprobe}
ENV
}

start() { # name binary port redis-db
  server_env "$1" "$3" "$4" > "$dir/$1.env"
  (set -a; . "$dir/$1.env"; set +a; cd "$dir" && nohup "$2" > "$dir/$1.log" 2>&1 & echo $! > "$dir/$1.pid")
  for _ in $(seq 1 60); do curl -sf "127.0.0.1:$3/api/server/ping" >/dev/null && return; sleep 1; done
  echo "$1 did not start, see $dir/$1.log" >&2; exit 1
}

stop() { for name in reference candidate oidc; do [ -f "$dir/$name.pid" ] && { kill "$(cat "$dir/$name.pid")" 2>/dev/null || true; }; rm -f "$dir/$name.pid"; done; true; }

case "${1:-}" in
  up)
    reference=${2:-$dir/imora-reference}
    candidate=${3:-$root/target/release/imora}
    stop
    "${psql[@]}" -d postgres -qc 'drop database if exists imora_parity with (force)'
    "${psql[@]}" -d postgres -qc 'create database imora_parity'
    "${psql[@]}" -d imora_parity -v ON_ERROR_STOP=1 -q -f "$root/dev/schema.sql"
    rm -rf "$dir/upload" && mkdir -p "$dir/upload"
    for db in 2 3; do "$(command -v redis-cli)" -p 6390 -n $db flushdb >/dev/null; done
    printf 'DB_USERNAME=postgres\nDB_PASSWORD=\nDB_PORT=%s\n' "$port" > "$dir/flows.env"
    (cd "$root" && nohup bun dev/mock-oidc.ts 9999 127.0.0.1 > "$dir/oidc.log" 2>&1 & echo $! > "$dir/oidc.pid")
    start reference "$reference" 2285 2
    start candidate "$candidate" 2286 3
    echo "reference $reference on :2285, candidate $candidate on :2286"
    ;;
  run)
    cd "$root"
    PARITY_ENV_FILE="$dir/flows.env" PARITY_MEDIA="$dir/upload" \
      PARITY_REDIS="redis://127.0.0.1:6390/2 redis://127.0.0.1:6390/3" bun dev/flows.ts "${2:-}"
    ;;
  down) stop ;;
  *) sed -n 2,10p "$0"; exit 1 ;;
esac
