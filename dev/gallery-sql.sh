#!/usr/bin/env bash
# prints the sql a gallery repository method builds, in gallery's server image.
# usage: dev/gallery-sql.sh <repository file> <class> <method> '<json args>' [db constructor position]
# e.g. dev/gallery-sql.sh person PersonRepository getRandomFace '["<uuid>"]'
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
exec "$root/dev/gallery-node.sh" gallery-sql.mjs "$1" "$2" "$3" "${4:-[]}" "${5:-0}"
