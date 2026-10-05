#!/usr/bin/env bash
# builds imora from this checkout and swaps its binaries into an lxc of the proxmox host installed by
# proxmox/, for a build that is not released yet. releases reach production through `update`, which
# the release workflow runs, and the next one replaces these binaries.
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
cp "target/$target/release/imora" "target/$target/release/imora-ml" "$staging/"

tar czf - -C "$staging" . | ssh "$host" "pct exec $ct -- bash -c '
  set -euo pipefail
  rm -rf /opt/imora/bin.next && mkdir -p /opt/imora/bin.next
  tar xzf - -C /opt/imora/bin.next
  chown -R root:root /opt/imora/bin.next && chmod 0755 /opt/imora/bin.next /opt/imora/bin.next/*
  rm -rf /opt/imora/bin.previous
  mv /opt/imora/bin /opt/imora/bin.previous
  mv /opt/imora/bin.next /opt/imora/bin
  systemctl restart imora-ml imora
  sleep 2
  systemctl is-active imora imora-ml
  # the previous build is only kept until the new one runs.
  rm -rf /opt/imora/bin.previous
'"
