#!/usr/bin/env bash
# runs gallery's compiled zod dto on an input, from the mac against the gallery container.
# usage: dev/gallery-zod.sh <dto file> <class> '<json input>'
# e.g. dev/gallery-zod.sh search MetadataSearchDto '{"size":0}'
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
ssh root@pve "pct exec 106 -- bash -c 'cat > /tmp/gallery-zod.mjs'" < "$root/dev/gallery-zod.mjs"
input=$(printf '%s' "${3:-}" | base64)
ssh root@pve "pct exec 106 -- bash -c 'cd /opt/immich/app && node /tmp/gallery-zod.mjs $1 $2 \"\$(echo $input | base64 -d)\"'"
