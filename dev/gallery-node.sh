#!/usr/bin/env bash
# runs one of the dev/ oracle scripts with node inside gallery's server image, where its compiled code
# lives in /usr/src/app/server. stdin goes through, so outputs can be piped.
# usage: dev/gallery-node.sh <script under dev/> [args...]
# e.g. dev/gallery-node.sh gallery-schema.mjs > crates/imora-core/src/system_config/gallery.json
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
image=${GALLERY_IMAGE:-ghcr.io/open-noodle/gallery-server:v5.7.0}
script=$1
shift
exec docker run --rm -i --network none -v "$root/dev:/imora-dev:ro" -w /usr/src/app/server --entrypoint node \
  "$image" "/imora-dev/$script" "$@"
