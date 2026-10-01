#!/usr/bin/env bash
# builds imora from this checkout and installs it in an lxc of the proxmox host laid out like the
# install script of proxmox/ does: binaries in /opt/imora/bin, the rest of /opt/imora left alone.
# usage: deploy/deploy.sh [ssh host] [container id]
set -euo pipefail

host="${1:-root@pve}"
ct="${2:-106}"
root="$(cd "$(dirname "$0")/.." && pwd)"
target="x86_64-unknown-linux-gnu"

cd "$root"
# the web app is built into the server binary, so it comes first.
(cd web && bun install --frozen-lockfile && bun run build)
cargo zigbuild --release --target "$target.2.36"

staging="$(mktemp -d)"
trap 'rm -rf "$staging"' EXIT
mkdir -p "$staging/bin"
cp "target/$target/release/imora" "target/$target/release/imora-ml" "$staging/bin/"
cp deploy/imora.service deploy/imora-ml.service "$staging/"

tar czf - -C "$staging" . | ssh "$host" "pct exec $ct -- bash -c '
  set -euo pipefail
  rm -rf /opt/imora/bin.next /opt/imora/units.next && mkdir -p /opt/imora/units.next
  tar xzf - -C /opt/imora/units.next
  mv /opt/imora/units.next/bin /opt/imora/bin.next
  install -m 0644 /opt/imora/units.next/imora.service /etc/systemd/system/imora.service
  install -m 0644 /opt/imora/units.next/imora-ml.service /etc/systemd/system/imora-ml.service
  rm -rf /opt/imora/units.next
  chown -R root:root /opt/imora/bin.next && chmod 0755 /opt/imora/bin.next /opt/imora/bin.next/*
  rm -rf /opt/imora/bin.previous
  if [ -d /opt/imora/bin ]; then mv /opt/imora/bin /opt/imora/bin.previous; fi
  mv /opt/imora/bin.next /opt/imora/bin
  systemctl daemon-reload
  systemctl enable --quiet imora imora-ml
  systemctl restart imora-ml imora
  sleep 2
  systemctl is-active imora imora-ml
  # the previous build is only kept until the new one runs.
  rm -rf /opt/imora/bin.previous
'"
