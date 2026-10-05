#!/usr/bin/env bash
# the parity checks, on this machine: gallery 5.7.0 from its docker image on :2285 and imora inside the
# same image on :2286, so both use gallery's libvips, exiftool and ffmpeg.
# they share a throwaway `imora_parity` database in the dev/db.sh postgres, redis databases 2 and 3,
# and a mock oidc provider on :9999. the samples are immich's e2e test assets.
#
#   dev/docker-parity.sh up [imora binary]   # default target/x86_64-unknown-linux-gnu/release/imora
#   dev/docker-parity.sh run [flow filter]   # dev/flows.ts
#   dev/docker-parity.sh parity              # dev/parity.ts
#   dev/docker-parity.sh jobs [job filter]   # dev/job-flows.ts
#   dev/docker-parity.sh e2e                 # dev/e2e.ts against imora
#   dev/docker-parity.sh bench [filter]      # dev/http-bench.ts, latency and memory of both servers
#   dev/docker-parity.sh logs | down
#
# needs docker, bun, postgres on :5433 and redis on :6390. without postgres client tools, `psql` runs
# in the `imora-pg` container, or the one IMORA_DEV_PG_CONTAINER names.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
dir=$root/.dev/docker-parity
port=${IMORA_DEV_DB_PORT:-5433}
redis_port=${IMORA_DEV_REDIS_PORT:-6390}
image=${GALLERY_IMAGE:-ghcr.io/open-noodle/gallery-server:v5.7.0}
tests=${IMMICH_TEST_ASSETS:-$HOME/Downloads/immich/e2e/test-assets}
exiftool=/usr/src/app/server/node_modules/.pnpm/exiftool-vendored.pl@13.59.0/node_modules/exiftool-vendored.pl/bin/exiftool
mkdir -p "$dir"

psql() {
  if type -P psql >/dev/null; then
    command psql -h 127.0.0.1 -p "$port" -U postgres "$@"
  else
    docker exec -i "${IMORA_DEV_PG_CONTAINER:-imora-pg}" psql -U postgres "$@"
  fi
}

flows_env() {
  env PARITY_ENV_FILE="$dir/flows.env" PARITY_MEDIA="$dir/upload" PARITY_SAMPLES="$dir/samples" \
    PARITY_JOB_OUT="$dir/job-out" PARITY_REDIS="redis://127.0.0.1:$redis_port/2 redis://127.0.0.1:$redis_port/3" "$@"
}

# the four sample files the flows name, from immich's e2e assets.
samples() {
  rm -rf "$dir/samples" && mkdir -p "$dir/samples"
  cp "$tests/albums/nature/prairie_falcon.jpg" "$dir/samples/7cadbfa1-ab27-4705-b583-3125766f5422.JPG"
  cp "$tests/albums/nature/silver_fir.jpg" "$dir/samples/bcc3ebfa-5026-43be-9765-a040836eb4e6.JPG"
  cp "$tests/videos/train.mov" "$dir/samples/0bf49eaa-e53b-42c8-8fa1-a72e0b429c12.MOV"
  cp "$tests/formats/png/density_plot.png" "$dir/samples/e6114fdf-d970-48c1-b20d-29b9a92b21e7.PNG"
  # the job flows also take every other file here, the people cases need a photo with many faces.
  "$root/bench/fixtures/fetch.sh" >/dev/null
  cp "$root/bench/fixtures/cache/group.jpg" "$dir/samples/group.jpg"
  # `PARITY_EXTRA_SAMPLES`, a folder of more files, people seen in several photos and live photos.
  if [ -n "${PARITY_EXTRA_SAMPLES:-}" ]; then cp "$PARITY_EXTRA_SAMPLES"/* "$dir/samples/"; fi
}

# name port redis-db [entrypoint] [extra env...]
start() {
  local name=$1 server_port=$2 db=$3 entry=$4
  shift 4
  docker rm -f "imora-parity-$name" >/dev/null 2>&1 || true
  docker run -d --name "imora-parity-$name" --network host --memory 3g --cpus 4 --user "$(id -u):$(id -g)" \
    -v "$dir:$dir" -e HOME=/tmp \
    -e DB_URL="postgresql://postgres@127.0.0.1:$port/imora_parity" -e DB_VECTOR_EXTENSION=pgvector \
    -e REDIS_HOSTNAME=127.0.0.1 -e REDIS_PORT="$redis_port" -e REDIS_DBINDEX="$db" \
    -e IMMICH_HOST=127.0.0.1 -e IMMICH_PORT="$server_port" -e IMMICH_MEDIA_LOCATION="$dir/upload" \
    -e IMMICH_MACHINE_LEARNING_URL=http://127.0.0.1:9999 "$@" \
    ${entry:+--entrypoint "$entry"} "$image" >/dev/null
  for _ in $(seq 1 120); do curl -sf "127.0.0.1:$server_port/api/server/ping" >/dev/null && return; sleep 1; done
  echo "$name did not start, see dev/docker-parity.sh logs" >&2
  exit 1
}

case "${1:-}" in
  up)
    binary=${2:-$root/target/x86_64-unknown-linux-gnu/release/imora}
    "$0" down >/dev/null 2>&1 || true
    psql -d postgres -qc 'drop database if exists imora_parity with (force)'
    psql -d postgres -qc 'create database imora_parity'
    rm -rf "$dir/upload" && mkdir -p "$dir/upload"
    for db in 2 3; do docker run --rm --network host valkey/valkey:9 valkey-cli -p "$redis_port" -n "$db" flushdb >/dev/null; done
    printf 'DB_USERNAME=postgres\nDB_PASSWORD=\nDB_PORT=%s\n' "$port" > "$dir/flows.env"
    samples
    cp "$binary" "$dir/imora"
    (cd "$root" && nohup bun dev/mock-oidc.ts 9999 127.0.0.1 > "$dir/oidc.log" 2>&1 & echo $! > "$dir/oidc.pid")
    # gallery first, its migrations make the schema imora runs on.
    start gallery 2285 2 ""
    start imora 2286 3 "$dir/imora" -e IMORA_PORT=2286 -e IMORA_HOST=127.0.0.1 -e IMORA_EXIFTOOL="$exiftool" \
      -e IMORA_MEDIA_LOCATION="$dir/upload" -e IMORA_MACHINE_LEARNING_URL=http://127.0.0.1:9999 \
      -e FFMPEG_PATH=/usr/lib/jellyfin-ffmpeg/ffmpeg -e FFPROBE_PATH=/usr/lib/jellyfin-ffmpeg/ffprobe -e RUST_LOG=imora=info
    curl -fs 127.0.0.1:2285/api/server/version && echo && curl -fs 127.0.0.1:2286/api/server/version && echo
    ;;
  run) cd "$root/dev" && flows_env VERBOSE="${VERBOSE:-}" bun flows.ts "${2:-}" ;;
  parity) cd "$root/dev" && PARITY_API_KEY="${PARITY_API_KEY:-}" bun parity.ts ;;
  jobs) cd "$root/dev" && flows_env PARITY_DOCKER=1 VERBOSE="${VERBOSE:-}" bun job-flows.ts "${2:-}" ;;
  e2e) cd "$root/dev" && bun e2e.ts http://127.0.0.1:2286 http://127.0.0.1:9999 ;;
  bench)
    # the host pids of gallery's api worker and of imora, for their resident memory.
    gallery=$(docker top imora-parity-gallery -eo pid,args | awk '/immich-api/ {print $1; exit}')
    imora=$(docker inspect -f '{{.State.Pid}}' imora-parity-imora)
    cd "$root/dev" && BENCH_PID_GALLERY="$gallery" BENCH_PID_IMORA="$imora" BENCH_SECONDS="${BENCH_SECONDS:-}" \
      ROUNDS="${ROUNDS:-}" CONCURRENCY="${CONCURRENCY:-}" bun http-bench.ts "${2:-}"
    ;;
  logs) for name in gallery imora; do echo "== $name"; docker logs --tail "${2:-60}" "imora-parity-$name" 2>&1; done ;;
  down)
    docker rm -f imora-parity-gallery imora-parity-imora >/dev/null 2>&1 || true
    [ -f "$dir/oidc.pid" ] && { kill "$(cat "$dir/oidc.pid")" 2>/dev/null || true; rm -f "$dir/oidc.pid"; }
    psql -d postgres -qc 'drop database if exists imora_parity with (force)' || true
    ;;
  *) sed -n 2,15p "$0"; exit 1 ;;
esac
