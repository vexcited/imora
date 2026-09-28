#!/usr/bin/env bash
# prints the sql a gallery repository method builds, run from the mac against the gallery container.
# usage: dev/gallery-sql.sh <repository file> <class> <method> '<json args>' [db constructor position]
# e.g. dev/gallery-sql.sh person PersonRepository getRandomFace '["<uuid>"]'
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
ssh root@pve "pct exec 106 -- bash -c 'cat > /tmp/gallery-sql.mjs'" < "$root/dev/gallery-sql.mjs"
args=$(printf '%s' "${4:-[]}" | base64)
ssh root@pve "pct exec 106 -- bash -c 'cd /opt/immich/app && node /tmp/gallery-sql.mjs $1 $2 $3 \"\$(echo $args | base64 -d)\" ${5:-0}'"
