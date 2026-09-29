#!/usr/bin/env bash
# isolated gallery and imora pair on the gallery container, used by dev/flows.ts.
# both servers share an empty `imora_parity` database, a private redis on :6380
# and a mock oidc provider, so flows can write freely without touching the
# real instance. nothing here reads or writes the `immich` database.
# usage: dev/parity-env.sh up|run [flow filter]|jobs [job filter]|parity|bench [endpoint filter]|logs|down [ssh host] [container id]
set -euo pipefail

cmd="${1:-up}"
host="${PARITY_HOST:-root@pve}"
ct="${PARITY_CT:-106}"
root="$(cd "$(dirname "$0")/.." && pwd)"
dir=/opt/imora-parity
target="x86_64-unknown-linux-gnu"
bun_version="${PARITY_BUN_VERSION:-1.4.2}"

remote() { ssh "$host" "pct exec $ct -- bash -c $(printf '%q' "$1")"; }

upload() {
  staging="$(mktemp -d)"
  trap 'rm -rf "$staging"' RETURN
  mkdir -p "$staging/dev"
  cp dev/*.ts dev/package.json dev/bun.lock dev/gallery-openapi.json "$staging/dev/"
  if [ "${1:-}" = binary ]; then cp "target/$target/release/imora" "$staging/"; fi
  tar czf - -C "$staging" . | ssh "$host" "pct exec $ct -- bash -c 'mkdir -p $dir && tar xzf - -C $dir && chmod 0755 $dir'"
}

case "$cmd" in
  up)
    cd "$root"
    cargo zigbuild --release --target "$target.2.36"
    upload binary
    remote "
      set -euo pipefail
      cd $dir
      if [ ! -x bin/bun ] || [ \"\$(bin/bun --version)\" != $bun_version ]; then
        mkdir -p bin
        curl -fsSL -o bun.zip https://github.com/oven-sh/bun/releases/download/bun-v$bun_version/bun-linux-x64.zip
        unzip -oqj bun.zip bun-linux-x64/bun -d bin && rm bun.zip
      fi
      (cd dev && ../bin/bun install --frozen-lockfile >/dev/null)
      mkdir -p upload && chown immich:immich upload

      cat > gallery.env <<EOF
DB_DATABASE_NAME=imora_parity
REDIS_PORT=6380
IMMICH_HOST=127.0.0.1
IMMICH_PORT=2285
IMMICH_MEDIA_LOCATION=$dir/upload
IMMICH_MACHINE_LEARNING_URL=http://127.0.0.1:9999
EOF
      sed -e 's/^IMMICH_PORT=.*/IMORA_PORT=2286/' -e 's/^IMMICH_HOST=/IMORA_HOST=/' gallery.env > imora.env
      # imora's workers run beside gallery's on their own redis database, with gallery's exiftool.
      printf 'REDIS_DBINDEX=1\nIMORA_EXIFTOOL=/opt/immich/app/node_modules/.pnpm/exiftool-vendored.pl@13.59.0/node_modules/exiftool-vendored.pl/bin/exiftool\n' >> imora.env

      unit() {
        cat > /etc/systemd/system/imora-parity-\$1.service <<EOF
[Unit]
Description=imora parity \$1
PartOf=imora-parity.target
[Service]
\$2
Restart=on-failure
EOF
      }
      unit redis \"ExecStart=/usr/bin/redis-server --port 6380 --bind 127.0.0.1 --save '' --appendonly no
User=redis\"
      unit oidc \"ExecStart=$dir/bin/bun $dir/dev/mock-oidc.ts 9999 127.0.0.1\"
      unit gallery \"User=immich
WorkingDirectory=/opt/immich/app
EnvironmentFile=/opt/immich/.env
EnvironmentFile=$dir/gallery.env
ExecStart=/usr/bin/node --no-warnings /opt/immich/app/dist/main.js\"
      unit imora \"User=immich
EnvironmentFile=/opt/immich/.env
EnvironmentFile=$dir/imora.env
Environment=RUST_LOG=imora=debug
ExecStart=$dir/imora\"
      printf '[Unit]\nDescription=imora parity environment\n' > /etc/systemd/system/imora-parity.target
      systemctl daemon-reload

      su postgres -c 'createdb -O immich imora_parity' 2>/dev/null || true
      systemctl restart imora-parity-redis imora-parity-oidc imora-parity-gallery
      for i in \$(seq 90); do curl -fs localhost:2285/api/server/ping >/dev/null && break; sleep 1; done
      systemctl restart imora-parity-imora
      for i in \$(seq 20); do curl -fs localhost:2286/api/server/ping >/dev/null && break; sleep 0.5; done
      curl -fs localhost:2285/api/server/version && echo && curl -fs localhost:2286/api/server/version && echo
    "
    ;;
  run)
    cd "$root"
    upload
    remote "systemctl restart imora-parity-oidc && sleep 0.5 && cd $dir/dev && VERBOSE=${VERBOSE:-} ../bin/bun flows.ts ${2:-}"
    ;;
  parity)
    cd "$root"
    upload
    remote "cd $dir/dev && PARITY_API_KEY=${PARITY_API_KEY:-} ../bin/bun parity.ts"
    ;;

  bench)
    cd "$root"
    upload
    remote "cd $dir/dev && BENCH_SECONDS=${BENCH_SECONDS:-} ROUNDS=${ROUNDS:-} CONCURRENCY=${CONCURRENCY:-} ../bin/bun http-bench.ts ${2:-}"
    ;;
  jobs)
    cd "$root"
    upload
    remote "cd $dir/dev && VERBOSE=${VERBOSE:-} ../bin/bun job-flows.ts ${2:-}"
    ;;
  logs)
    remote "journalctl -u imora-parity-gallery -u imora-parity-imora -n ${2:-80} --no-pager"
    ;;
  down)
    remote "
      systemctl stop imora-parity-imora imora-parity-gallery imora-parity-oidc imora-parity-redis 2>/dev/null || true
      rm -f /etc/systemd/system/imora-parity-*.service /etc/systemd/system/imora-parity.target
      systemctl daemon-reload
      su postgres -c 'dropdb --if-exists --force imora_parity'
      rm -rf $dir
    "
    ;;
esac
