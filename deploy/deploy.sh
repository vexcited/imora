#!/usr/bin/env bash
# builds imora and installs it in the immich container of the proxmox host, in place of gallery's server.
# usage: deploy/deploy.sh [ssh host] [container id]
set -euo pipefail

host="${1:-root@pve}"
ct="${2:-106}"
root="$(cd "$(dirname "$0")/.." && pwd)"
target="x86_64-unknown-linux-gnu"

cd "$root"
cargo zigbuild --release --target "$target.2.36"
(cd web && bun install --frozen-lockfile && bun run build)

staging="$(mktemp -d)"
trap 'rm -rf "$staging"' EXIT
cp "target/$target/release/imora" deploy/imora.service "$staging/"
cp -R web/dist "$staging/web"

tar czf - -C "$staging" . | ssh "$host" "pct exec $ct -- bash -c '
  set -euo pipefail
  rm -rf /opt/imora.next && mkdir -p /opt/imora.next && tar xzf - -C /opt/imora.next
  install -m 0644 /opt/imora.next/imora.service /etc/systemd/system/imora.service
  rm -rf /opt/imora.previous
  if [ -d /opt/imora ]; then mv /opt/imora /opt/imora.previous; fi
  mv /opt/imora.next /opt/imora
  chown -R root:root /opt/imora && chmod -R u=rwX,go=rX /opt/imora && chmod 0755 /opt/imora/imora
  systemctl daemon-reload
  # imora replaces gallery on its port, gallery stays installed but stopped. its ml service keeps running.
  systemctl disable --now --quiet immich-web 2>/dev/null || true
  systemctl enable --quiet imora
  systemctl restart imora
  sleep 2
  systemctl is-active imora
'"
