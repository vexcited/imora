#!/usr/bin/env bash
# downloads the public media the image, video and machine learning benchmarks read into
# bench/fixtures/cache, checked by sha-256, and makes the 1440 px previews the machine learning
# service is sent. from wikimedia commons:
# - photo.jpg, CC0: a 1941 Lincoln Continental, taken with a sony dsc-rx100m3, 5472x3648.
# - group.jpg, public domain (us government work): the 2017 national science board, 3300x2125.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p cache
fetch() {
  local name="$1" url="$2" sha="$3"
  if [ ! -f "cache/$name" ] || ! echo "$sha  cache/$name" | shasum -a 256 -c --status; then
    curl -fsSL -A 'imora-bench/0.0' "$url" -o "cache/$name"
    echo "$sha  cache/$name" | shasum -a 256 -c --status || { echo "checksum mismatch for $name" >&2; exit 1; }
  fi
}
fetch photo.jpg \
  'https://upload.wikimedia.org/wikipedia/commons/1/1c/%21941_Lincoln_Continental_Coupe%2C_Series_57_-_Automobile_Driving_Museum_-_El_Segundo%2C_CA_-_DSC01970.jpg' \
  c1702c2805bfe1603adba873b278db53f6a7fad661614ac56b0ee8972fd168c0
fetch group.jpg \
  'https://upload.wikimedia.org/wikipedia/commons/c/cd/2017_National_Science_Board_members_group_photo.jpg' \
  149e38b23a91288ea0da8ad891b0d8af2b3a13a0030d58412b55712c45a29fc9
mkdir -p cache/previews
for name in photo group; do
  [ -f "cache/previews/$name.jpeg" ] || vips thumbnail "cache/$name.jpg" "cache/previews/$name.jpeg[Q=80]" 1440 --size down
done
echo "fixtures ready in bench/fixtures/cache"
