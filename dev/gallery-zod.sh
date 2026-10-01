#!/usr/bin/env bash
# runs gallery's compiled zod dto on an input, in gallery's server image.
# usage: dev/gallery-zod.sh <dto file> <class> '<json input>'
# e.g. dev/gallery-zod.sh search MetadataSearchDto '{"size":0}'
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
exec "$root/dev/gallery-node.sh" gallery-zod.mjs "$1" "$2" "${3:-}"
