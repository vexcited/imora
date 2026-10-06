#!/usr/bin/env bash
set -euo pipefail

debs=(
  "https://github.com/intel/intel-graphics-compiler/releases/download/v2.38.2/intel-igc-core-2_2.38.2+22051_amd64.deb 3dbcbe4e716d62e9bd43a4a476d724cf772b4581dbcdd096d70df382e7ccad7e"
  "https://github.com/intel/intel-graphics-compiler/releases/download/v2.38.2/intel-igc-opencl-2_2.38.2+22051_amd64.deb e265d191590efd5491bfbbd148c144fdd40aea51e0b57f8651130d2da20b8186"
  "https://github.com/intel/compute-runtime/releases/download/26.27.39122.11/intel-opencl-icd_26.27.39122.11-0_amd64.deb 6e447a783c99fb5634df298c135a81165be07db98672df96cdf413d22f3e6ac4"
  "https://github.com/intel/compute-runtime/releases/download/26.27.39122.11/libigdgmm12_22.10.0_amd64.deb 6031a63d6e8a12ce61c14efc15f2c8e727061286e3820b8594e6d00615e04d54"
  "https://github.com/intel/intel-graphics-compiler/releases/download/igc-1.0.17537.24/intel-igc-core_1.0.17537.24_amd64.deb c1e1ecdfe2064c047c552651cfdcdafc504f2033afafba65654338b880048b67"
  "https://github.com/intel/intel-graphics-compiler/releases/download/igc-1.0.17537.24/intel-igc-opencl_1.0.17537.24_amd64.deb dd016400f87fa2b6a9fa9fbcca7eb4a2629174a29de679709f9bec5cede88b0e"
  "https://github.com/intel/compute-runtime/releases/download/24.35.30872.36/intel-opencl-icd-legacy1_24.35.30872.36_amd64.deb bbe71e4f414259e06a10cde72c29a2bd78d41b2bb2f6f8463b1806797fe66e85"
)

[ "$(dpkg --print-architecture)" = amd64 ] || exit 0

dir="$(mktemp -d)"
trap 'rm -rf "$dir"' EXIT
for entry in "${debs[@]}"; do
  url="${entry% *}"
  curl -fsSL --retry 3 -o "$dir/${url##*/}" "$url"
  echo "${entry#* }  $dir/${url##*/}" | sha256sum -c --quiet
done
apt-get install -y --no-install-recommends "$dir"/*.deb
if [ -e /usr/local/lib/libopencl-clang.so.14 ]; then
  ln -sf libopencl-clang.so.14 /usr/local/lib/libopencl-clang.so
fi
