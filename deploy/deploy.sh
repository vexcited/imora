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
cp "target/$target/release/imora" "target/$target/release/imora-ml" deploy/imora.service deploy/imora-ml.service "$staging/"
cp -R web/dist "$staging/web"

tar czf - -C "$staging" . | ssh "$host" "pct exec $ct -- bash -c '
  set -euo pipefail
  rm -rf /opt/imora.next && mkdir -p /opt/imora.next && tar xzf - -C /opt/imora.next
  install -m 0644 /opt/imora.next/imora.service /etc/systemd/system/imora.service
  install -m 0644 /opt/imora.next/imora-ml.service /etc/systemd/system/imora-ml.service
  # onnx runtime and openvino for the machine learning service, taken once from the wheel gallery
  # installed, the libraries find each other next to themselves.
  wheel=/opt/immich/app/machine-learning/ml-venv/lib/python3.13/site-packages/onnxruntime/capi
  if [ ! -e /opt/imora-onnxruntime/libonnxruntime.so ] && [ -d \$wheel ]; then
    mkdir -p /opt/imora-onnxruntime
    cp -a \$wheel/lib*.so* /opt/imora-onnxruntime/
    ln -sf \$(cd /opt/imora-onnxruntime && ls libonnxruntime.so.* | head -1) /opt/imora-onnxruntime/libonnxruntime.so
    chown -R root:root /opt/imora-onnxruntime && chmod -R u=rwX,go=rX /opt/imora-onnxruntime
  fi
  rm -rf /opt/imora.previous
  if [ -d /opt/imora ]; then mv /opt/imora /opt/imora.previous; fi
  mv /opt/imora.next /opt/imora
  chown -R root:root /opt/imora && chmod -R u=rwX,go=rX /opt/imora && chmod 0755 /opt/imora/imora /opt/imora/imora-ml
  systemctl daemon-reload
  # imora replaces gallery on its ports, gallery stays installed but stopped.
  systemctl disable --now --quiet immich-web 2>/dev/null || true
  systemctl disable --now --quiet immich-ml 2>/dev/null || true
  systemctl enable --quiet imora imora-ml
  systemctl restart imora-ml imora
  sleep 2
  systemctl is-active imora imora-ml
'"
