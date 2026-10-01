#!/usr/bin/env bash
# Imora installer for Debian 13, run inside the LXC made by ct/imora.sh or on any Debian 13 machine.
# Usage: imora-install.sh [install|update]
# Source: https://code.vexcited.com/imora/imora
#
# Environment:
#   VERBOSE=yes          show every command's output.
#   IMORA_TARBALL=path   install this release tarball instead of downloading the latest release.
#   IMORA_VERSION=x.y.z  version of IMORA_TARBALL when its file name does not carry one.
#   IMORA_FORCE=1        reinstall the release even when it is already installed.
#   IMORA_ML_RUNTIME     openvino or cpu, detected from the GPU when unset.
#   IMORA_EXISTING=1     migrate an existing Immich or Gallery machine, see existing_notes.

set -Eeuo pipefail
shopt -s inherit_errexit

APP="Imora"
REPO_URL="https://code.vexcited.com/imora/imora"
API_URL="https://code.vexcited.com/api/v1/repos/imora/imora"
SCRIPTS_URL="${IMORA_SCRIPTS_URL:-${REPO_URL}/raw/branch/main/proxmox}"

INSTALL_DIR="/opt/imora"
BIN_DIR="${INSTALL_DIR}/bin"
LIB_DIR="${INSTALL_DIR}/lib"
ORT_DIR="${LIB_DIR}/onnxruntime"
EXIFTOOL_DIR="${LIB_DIR}/exiftool"
UPLOAD_DIR="${INSTALL_DIR}/upload"
CACHE_DIR="${INSTALL_DIR}/cache"
GEODATA_DIR="${INSTALL_DIR}/geodata"
ENV_FILE="${INSTALL_DIR}/.env"
VERSION_FILE="${INSTALL_DIR}/VERSION"
LOG_FILE="/var/log/imora-install.log"

PG_VERSION="17"
VCHORD_VERSION="1.1.1"
VCHORD_SHA256_AMD64="a48132c8d616c0d52a9811b32f12f88a8f6cc8542d7cc0180c8d0986bfbd03c5"
VCHORD_SHA256_ARM64="50ae776bb2376f2b21aea646984cef51e96cc8ae49626cceccb043432c3ba1aa"

EXIFTOOL_VERSION="13.59"
EXIFTOOL_URL="https://registry.npmjs.org/exiftool-vendored.pl/-/exiftool-vendored.pl-13.59.0.tgz"
EXIFTOOL_SHA256="1b7e30838d5d6feed926d102b69caf7af7beec062d1fececa3f91abd99180dcc"

# the wheels only carry the native libraries we need, any python tag works.
ORT_CPU_VERSION="1.24.4"
ORT_CPU_SHA256_X86_64="e30c972bc02e072911aabb6891453ec73795386c0af2b761b65444b8a4c4745f"
ORT_CPU_SHA256_AARCH64="dc4aaed1e5e1aaacf2343c838a30a7c3ade78f13eeb16817411f929d04040a13"
ORT_OPENVINO_VERSION="1.24.1"
ORT_OPENVINO_SHA256_X86_64="2c3bb73e68ac27f4891af8a595c1faf574ec68b772e6583c90a0b997a1822782"
ORT_WHEEL_TAG="cp313-cp313"

GEONAMES_URL="https://download.geonames.org/export/dump"
NATURAL_EARTH_URL="https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson/ne_10m_admin_0_countries.geojson"
NATURAL_EARTH_SHA256="239eec57ac17f100a11e2536cffc56752c318b50ae765b0918ff7aab4ce8f255"

# the intel opencl runtime immich's openvino image installs, the legacy1 packages cover gen 9 to 11 gpus.
INTEL_OPENCL_VERSION="26.22.38646.4-0"
INTEL_DEBS=(
  "https://github.com/intel/intel-graphics-compiler/releases/download/v2.36.3/intel-igc-core-2_2.36.3+21719_amd64.deb 9e0975ac75015b431ebb2da81a802b9fd1e28a3c270313a97569cd1e6a6c6048"
  "https://github.com/intel/intel-graphics-compiler/releases/download/v2.36.3/intel-igc-opencl-2_2.36.3+21719_amd64.deb 350a52331e784bb7fb9ed42e993b5c44b7e6562fc74d2cf3102b29b6a576fa85"
  "https://github.com/intel/compute-runtime/releases/download/26.22.38646.4/intel-opencl-icd_26.22.38646.4-0_amd64.deb 6fdac2e8a2aacf844ebfd90521bf7102b3ebb44f69c1bced1a9785a7ce96a3c2"
  "https://github.com/intel/intel-graphics-compiler/releases/download/igc-1.0.17537.24/intel-igc-core_1.0.17537.24_amd64.deb c1e1ecdfe2064c047c552651cfdcdafc504f2033afafba65654338b880048b67"
  "https://github.com/intel/intel-graphics-compiler/releases/download/igc-1.0.17537.24/intel-igc-opencl_1.0.17537.24_amd64.deb dd016400f87fa2b6a9fa9fbcca7eb4a2629174a29de679709f9bec5cede88b0e"
  "https://github.com/intel/compute-runtime/releases/download/24.35.30872.36/intel-opencl-icd-legacy1_24.35.30872.36_amd64.deb bbe71e4f414259e06a10cde72c29a2bd78d41b2bb2f6f8463b1806797fe66e85"
  "https://github.com/intel/compute-runtime/releases/download/26.22.38646.4/libigdgmm12_22.10.0_amd64.deb 6031a63d6e8a12ce61c14efc15f2c8e727061286e3820b8594e6d00615e04d54"
)

# ---------------------------------------------------------------------------
# Output helpers, the same look as community-scripts without the emoji icons.
# ---------------------------------------------------------------------------

YW=$'\033[33m'
YWB=$'\033[93m'
BL=$'\033[36m'
RD=$'\033[01;31m'
GN=$'\033[1;92m'
BGN=$'\033[4;92m'
CL=$'\033[m'
TAB="  "
CM="${TAB}[ok]${TAB}"
CROSS="${TAB}[!!]${TAB}"
INFO="${TAB}[i]${TAB}"
WAIT="${TAB}[..]${TAB}"

SPINNER_PID=""

spinner() {
  local chars=('|' '/' '-' $'\\') i=0
  while true; do
    printf '\r\033[2K%s%s%s %s%s%s' "${TAB}" "${YWB}" "${chars[i++ % 4]}" "${YW}" "$1" "${CL}"
    sleep 0.15
  done
}

stop_spinner() {
  if [[ -n "${SPINNER_PID}" ]]; then
    kill "${SPINNER_PID}" 2>/dev/null || true
    wait "${SPINNER_PID}" 2>/dev/null || true
    SPINNER_PID=""
    printf '\r\033[2K'
  fi
}

msg_info() {
  stop_spinner
  echo "[INFO] $1" >>"${LOG_FILE}"
  if [[ "${VERBOSE}" == "yes" || ! -t 1 ]]; then
    echo -e "${WAIT}${YW}$1${CL}"
  else
    spinner "$1" &
    SPINNER_PID=$!
    disown "${SPINNER_PID}" 2>/dev/null || true
  fi
}

msg_ok() {
  stop_spinner
  echo "[OK] $1" >>"${LOG_FILE}"
  echo -e "${CM}${GN}$1${CL}"
}

msg_warn() {
  stop_spinner
  echo "[WARN] $1" >>"${LOG_FILE}"
  echo -e "${INFO}${YWB}$1${CL}" >&2
}

msg_error() {
  stop_spinner
  echo "[ERROR] $1" >>"${LOG_FILE}"
  echo -e "${CROSS}${RD}$1${CL}" >&2
}

# runs a command with its output in the log, or on the terminal in verbose mode.
silent() {
  if [[ "${VERBOSE}" == "yes" ]]; then
    "$@" 2>&1 | tee -a "${LOG_FILE}"
  else
    "$@" >>"${LOG_FILE}" 2>&1
  fi
}

on_error() {
  local code=$? line=$1 command=$2
  stop_spinner
  # a failure inside silent is reported at the line that called it.
  if [[ "${FUNCNAME[1]:-}" == "silent" ]]; then
    line="${BASH_LINENO[1]}"
    command="$(sed -n "${line}p" "${BASH_SOURCE[0]:-/dev/null}" 2>/dev/null | sed 's/^[[:space:]]*//')"
  fi
  msg_error "Failed with exit code ${code} at line ${line}: ${command}"
  if [[ "${VERBOSE}" != "yes" && -s "${LOG_FILE}" ]]; then
    echo -e "${YW}Last lines of ${LOG_FILE}:${CL}" >&2
    tail -n 20 "${LOG_FILE}" >&2
  fi
  exit "${code}"
}

trap 'on_error "${LINENO}" "${BASH_COMMAND}"' ERR
SCRATCH=""

on_exit() {
  stop_spinner
  [[ -n "${SCRATCH}" ]] && rm -rf "${SCRATCH}"
  return 0
}

trap on_exit EXIT

# ---------------------------------------------------------------------------
# System helpers.
# ---------------------------------------------------------------------------

has_systemd() {
  [[ -d /run/systemd/system ]]
}

# starts, restarts or stops a service with systemd, or its init script when systemd is not running.
service_do() {
  local action=$1 name=$2
  if has_systemd; then
    systemctl "${action}" "${name}"
  elif [[ -x "/etc/init.d/${name}" ]]; then
    "/etc/init.d/${name}" "${action}"
  else
    msg_warn "systemd is not running, ${action} ${name} by hand"
  fi
}

process_running() {
  local comm
  for comm in /proc/[0-9]*/comm; do
    [[ "$(cat "${comm}" 2>/dev/null)" == "$1" ]] && return 0
  done
  return 1
}

download() {
  curl -fsSL --retry 3 --retry-delay 3 --connect-timeout 20 -o "$2" "$1"
}

verify_sha256() {
  local file=$1 expected=$2
  if ! echo "${expected}  ${file}" | sha256sum -c --status; then
    msg_error "Checksum mismatch for $(basename "${file}")"
    return 1
  fi
}

env_value() {
  [[ -f "$2" ]] || return 0
  sed -n "s/^$1=//p" "$2" | tail -n 1 | sed -e 's/^"\(.*\)"$/\1/' -e "s/^'\(.*\)'$/\1/"
}

random_password() {
  od -An -N24 -tx1 /dev/urandom | tr -d ' \n'
}

ip_address() {
  hostname -I 2>/dev/null | awk '{print $1}'
}

# ---------------------------------------------------------------------------
# Checks.
# ---------------------------------------------------------------------------

preflight() {
  if [[ "$(id -u)" -ne 0 ]]; then
    msg_error "Run this script as root"
    exit 1
  fi
  # shellcheck source=/dev/null
  . /etc/os-release
  if [[ "${ID:-}" != "debian" || "${VERSION_CODENAME:-}" != "trixie" ]]; then
    msg_error "Imora needs Debian 13 trixie, this is ${PRETTY_NAME:-an unknown system}"
    exit 1
  fi
  ARCH="$(dpkg --print-architecture)"
  case "${ARCH}" in
  amd64) WHEEL_ARCH="x86_64" ;;
  arm64) WHEEL_ARCH="aarch64" ;;
  *)
    msg_error "Unsupported architecture ${ARCH}, Imora ships amd64 and arm64 builds"
    exit 1
    ;;
  esac
  mkdir -p "$(dirname "${LOG_FILE}")"
  touch "${LOG_FILE}"
  SCRATCH="$(mktemp -d -t imora-install.XXXXXX)"
}

# an intel gpu passed through to this machine, render node present and intel vendor.
has_intel_gpu() {
  local node vendor
  for node in /dev/dri/renderD*; do
    [[ -e "${node}" ]] || continue
    vendor="$(cat "/sys/class/drm/$(basename "${node}")/device/vendor" 2>/dev/null || true)"
    [[ "${vendor}" == "0x8086" ]] && return 0
  done
  return 1
}

ml_runtime() {
  case "${IMORA_ML_RUNTIME:-}" in
  openvino | cpu)
    if [[ "${IMORA_ML_RUNTIME}" == "openvino" && "${ARCH}" != "amd64" ]]; then
      msg_warn "OpenVINO only ships amd64 builds, using the CPU runtime"
      echo cpu
    else
      echo "${IMORA_ML_RUNTIME}"
    fi
    ;;
  "")
    if [[ "${ARCH}" == "amd64" ]] && has_intel_gpu; then echo openvino; else echo cpu; fi
    ;;
  *)
    msg_error "IMORA_ML_RUNTIME must be openvino or cpu"
    exit 1
    ;;
  esac
}

# ---------------------------------------------------------------------------
# Packages.
# ---------------------------------------------------------------------------

install_base() {
  msg_info "Installing dependencies"
  export DEBIAN_FRONTEND=noninteractive
  silent apt-get update
  silent apt-get install -y --no-install-recommends \
    ca-certificates curl gnupg jq unzip xz-utils procps iproute2 \
    perl libio-compress-brotli-perl
  msg_ok "Installed dependencies"
}

install_media() {
  msg_info "Installing libvips, libheif and ImageMagick"
  silent apt-get install -y --no-install-recommends \
    libvips42t64 libvips-tools \
    libheif1 libheif-plugin-libde265 libheif-plugin-dav1d libheif-plugin-aomdec \
    libjxl0.11 libraw23t64 libmagickcore-7.q16-10
  msg_ok "Installed libvips $(vips --version 2>/dev/null | awk '{print $1}' | sed 's/^vips-//')"

  msg_info "Installing Jellyfin FFmpeg"
  install -d -m 0755 /etc/apt/keyrings
  download https://repo.jellyfin.org/jellyfin_team.gpg.key "${SCRATCH}/jellyfin.key"
  gpg --dearmor --yes -o /etc/apt/keyrings/jellyfin.gpg "${SCRATCH}/jellyfin.key"
  rm -f "${SCRATCH}/jellyfin.key"
  cat <<EOF >/etc/apt/sources.list.d/jellyfin.sources
Types: deb
URIs: https://repo.jellyfin.org/debian
Suites: trixie
Components: main
Architectures: ${ARCH}
Signed-By: /etc/apt/keyrings/jellyfin.gpg
EOF
  silent apt-get update
  silent apt-get install -y --no-install-recommends jellyfin-ffmpeg7
  msg_ok "Installed Jellyfin FFmpeg $(/usr/lib/jellyfin-ffmpeg/ffmpeg -version | awk 'NR==1 {print $3}')"
}

install_intel_opencl() {
  local installed
  installed="$(dpkg-query -W -f='${Version}' intel-opencl-icd 2>/dev/null || true)"
  if [[ "${installed}" == "${INTEL_OPENCL_VERSION}" ]]; then
    return 0
  fi
  msg_info "Installing the Intel OpenCL runtime for OpenVINO"
  local dir entry url sha
  dir="$(mktemp -d -p "${SCRATCH}")"
  for entry in "${INTEL_DEBS[@]}"; do
    url="${entry%% *}"
    sha="${entry##* }"
    download "${url}" "${dir}/$(basename "${url}")"
    verify_sha256 "${dir}/$(basename "${url}")" "${sha}"
  done
  silent apt-get install -y --no-install-recommends ocl-icd-libopencl1
  silent apt-mark unhold libigdgmm12 || true
  silent apt-get install -y --allow-downgrades "${dir}"/libigdgmm12_*.deb
  rm -f "${dir}"/libigdgmm12_*.deb
  silent apt-get install -y "${dir}"/*.deb
  silent apt-mark hold libigdgmm12
  rm -rf "${dir}"
  msg_ok "Installed the Intel OpenCL runtime ${INTEL_OPENCL_VERSION}"
}

install_redis() {
  if [[ "${IMORA_EXISTING:-0}" == "1" ]] && { process_running redis-server || process_running valkey-server; }; then
    msg_ok "Keeping the Redis already running here"
    return 0
  fi
  msg_info "Installing Valkey"
  silent apt-get install -y --no-install-recommends valkey-server
  if ! process_running valkey-server; then
    silent service_do start valkey-server
  fi
  has_systemd && silent systemctl enable valkey-server
  msg_ok "Installed Valkey $(valkey-server --version | awk '{print $3}' | sed 's/^v=//')"
}

install_postgresql() {
  if [[ "${IMORA_EXISTING:-0}" == "1" ]] && process_running postgres; then
    msg_ok "Keeping the PostgreSQL already running here"
    return 0
  fi
  msg_info "Installing PostgreSQL ${PG_VERSION} with pgvector and VectorChord ${VCHORD_VERSION}"
  install -d -m 0755 /etc/apt/keyrings
  download https://www.postgresql.org/media/keys/ACCC4CF8.asc "${SCRATCH}/pgdg.asc"
  gpg --dearmor --yes -o /etc/apt/keyrings/pgdg.gpg "${SCRATCH}/pgdg.asc"
  rm -f "${SCRATCH}/pgdg.asc"
  cat <<EOF >/etc/apt/sources.list.d/pgdg.sources
Types: deb
URIs: https://apt.postgresql.org/pub/repos/apt
Suites: trixie-pgdg
Components: main
Architectures: ${ARCH}
Signed-By: /etc/apt/keyrings/pgdg.gpg
EOF
  silent apt-get update
  silent apt-get install -y --no-install-recommends \
    "postgresql-${PG_VERSION}" "postgresql-client-${PG_VERSION}" "postgresql-${PG_VERSION}-pgvector"

  local deb sha
  deb="${SCRATCH}/postgresql-${PG_VERSION}-vchord_${VCHORD_VERSION}-1_${ARCH}.deb"
  if [[ "${ARCH}" == "amd64" ]]; then sha="${VCHORD_SHA256_AMD64}"; else sha="${VCHORD_SHA256_ARM64}"; fi
  download "https://github.com/tensorchord/VectorChord/releases/download/${VCHORD_VERSION}/$(basename "${deb}")" "${deb}"
  verify_sha256 "${deb}" "${sha}"
  silent apt-get install -y "${deb}"
  rm -f "${deb}"

  if [[ ! -d "/etc/postgresql/${PG_VERSION}/main" ]]; then
    silent pg_createcluster "${PG_VERSION}" main
  fi
  install -d -o postgres -g postgres "/etc/postgresql/${PG_VERSION}/main/conf.d"
  cat <<EOF >"/etc/postgresql/${PG_VERSION}/main/conf.d/imora.conf"
# VectorChord, the vector index Immich recommends.
shared_preload_libraries = 'vchord'
EOF
  if has_systemd; then
    silent systemctl enable postgresql
    silent systemctl restart postgresql
  else
    silent pg_ctlcluster "${PG_VERSION}" main restart || silent pg_ctlcluster "${PG_VERSION}" main start
  fi
  msg_ok "Installed PostgreSQL ${PG_VERSION} with pgvector and VectorChord ${VCHORD_VERSION}"
}

psql_admin() {
  runuser -u postgres -- psql -X -q -v ON_ERROR_STOP=1 "$@"
}

# the role is a superuser like in the community immich script: imora creates and comments the
# extensions of an empty database, which only their owner may do.
create_database() {
  local password=$1
  msg_info "Creating the imora database"
  local tries=0
  until runuser -u postgres -- pg_isready -q; do
    tries=$((tries + 1))
    if [[ ${tries} -gt 30 ]]; then
      msg_error "PostgreSQL did not come up"
      return 1
    fi
    sleep 1
  done
  if [[ "$(psql_admin -tAc "SELECT 1 FROM pg_roles WHERE rolname = 'imora'")" == "1" ]]; then
    psql_admin -c "ALTER ROLE imora WITH LOGIN SUPERUSER PASSWORD '${password}'"
  else
    psql_admin -c "CREATE ROLE imora WITH LOGIN SUPERUSER PASSWORD '${password}'"
  fi
  if [[ "$(psql_admin -tAc "SELECT 1 FROM pg_database WHERE datname = 'imora'")" != "1" ]]; then
    psql_admin -c "CREATE DATABASE imora OWNER imora"
  fi
  msg_ok "Created the imora database"
}

# ---------------------------------------------------------------------------
# Imora's own files.
# ---------------------------------------------------------------------------

create_user() {
  if ! id imora >/dev/null 2>&1; then
    useradd --system --user-group --home-dir "${INSTALL_DIR}" --no-create-home --shell /usr/sbin/nologin imora
  fi
  local group
  for group in video render; do
    if getent group "${group}" >/dev/null; then
      usermod -aG "${group}" imora
    fi
  done
  install -d -m 0755 "${INSTALL_DIR}" "${BIN_DIR}" "${LIB_DIR}" "${GEODATA_DIR}"
  install -d -m 0750 -o imora -g imora "${UPLOAD_DIR}" "${CACHE_DIR}"
}

install_exiftool() {
  if [[ -x "${EXIFTOOL_DIR}/exiftool" && "$(cat "${EXIFTOOL_DIR}/VERSION" 2>/dev/null)" == "${EXIFTOOL_VERSION}" ]]; then
    return 0
  fi
  msg_info "Installing ExifTool ${EXIFTOOL_VERSION}"
  local dir
  dir="$(mktemp -d -p "${SCRATCH}")"
  download "${EXIFTOOL_URL}" "${dir}/exiftool.tgz"
  verify_sha256 "${dir}/exiftool.tgz" "${EXIFTOOL_SHA256}"
  tar -xzf "${dir}/exiftool.tgz" -C "${dir}" package/bin/exiftool package/bin/lib
  install -d -m 0755 "${dir}/exiftool"
  mv "${dir}/package/bin/exiftool" "${dir}/package/bin/lib" "${dir}/exiftool/"
  chmod 0755 "${dir}/exiftool/exiftool"
  echo "${EXIFTOOL_VERSION}" >"${dir}/exiftool/VERSION"
  swap_dir "${dir}/exiftool" "${EXIFTOOL_DIR}"
  rm -rf "${dir}"
  local version
  version="$("${EXIFTOOL_DIR}/exiftool" -ver)"
  msg_ok "Installed ExifTool ${version}"
}

# swaps a staged folder into place in one rename when coreutils can, the old one goes away after.
swap_dir() {
  local staged=$1 target=$2
  chown -R root:root "${staged}"
  chmod -R go-w "${staged}"
  if [[ -d "${target}" ]] && mv --exchange -T "${staged}" "${target}" 2>/dev/null; then
    rm -rf "${staged}"
  else
    rm -rf "${target}.old"
    [[ -d "${target}" ]] && mv -T "${target}" "${target}.old"
    mv -T "${staged}" "${target}"
    rm -rf "${target}.old"
  fi
}

install_onnxruntime() {
  local runtime package version sha
  runtime="$(ml_runtime)"
  if [[ "${runtime}" == "openvino" ]]; then
    package="onnxruntime-openvino"
    version="${ORT_OPENVINO_VERSION}"
    sha="${ORT_OPENVINO_SHA256_X86_64}"
    install_intel_opencl
  else
    package="onnxruntime"
    version="${ORT_CPU_VERSION}"
    if [[ "${WHEEL_ARCH}" == "x86_64" ]]; then sha="${ORT_CPU_SHA256_X86_64}"; else sha="${ORT_CPU_SHA256_AARCH64}"; fi
  fi
  if [[ -e "${ORT_DIR}/libonnxruntime.so" && "$(cat "${ORT_DIR}/VERSION" 2>/dev/null)" == "${package} ${version}" ]]; then
    return 0
  fi

  msg_info "Installing ONNX Runtime from ${package} ${version}"
  local dir url
  dir="$(mktemp -d -p "${SCRATCH}")"
  url="$(curl -fsSL --retry 3 "https://pypi.org/pypi/${package}/${version}/json" |
    jq -r --arg tag "${ORT_WHEEL_TAG}" --arg arch "${WHEEL_ARCH}" \
      'first(.urls[] | select(.packagetype == "bdist_wheel") | select(.filename | contains($tag + "-manylinux")) | select(.filename | endswith($arch + ".whl")) | .url) // empty')"
  if [[ -z "${url}" ]]; then
    msg_error "No ${package} ${version} wheel for ${WHEEL_ARCH} on PyPI"
    return 1
  fi
  download "${url}" "${dir}/onnxruntime.whl"
  verify_sha256 "${dir}/onnxruntime.whl" "${sha}"
  unzip -q "${dir}/onnxruntime.whl" 'onnxruntime/capi/*.so*' -d "${dir}/wheel"
  install -d -m 0755 "${dir}/onnxruntime"
  find "${dir}/wheel/onnxruntime/capi" -maxdepth 1 -name '*.so*' ! -name 'onnxruntime_pybind11_state*' \
    -exec mv -t "${dir}/onnxruntime/" {} +
  ln -sf "libonnxruntime.so.${version}" "${dir}/onnxruntime/libonnxruntime.so"
  [[ -e "${dir}/onnxruntime/libonnxruntime.so" ]] || {
    msg_error "The ${package} wheel has no libonnxruntime.so.${version}"
    return 1
  }
  echo "${package} ${version}" >"${dir}/onnxruntime/VERSION"
  swap_dir "${dir}/onnxruntime" "${ORT_DIR}"
  rm -rf "${dir}"
  msg_ok "Installed ONNX Runtime from ${package} ${version}"
}

install_geodata() {
  if [[ -s "${GEODATA_DIR}/geodata-date.txt" && -s "${GEODATA_DIR}/cities500.txt" ]]; then
    return 0
  fi
  msg_info "Downloading the reverse geocoding data"
  local dir file
  dir="$(mktemp -d -p "${SCRATCH}")"
  install -d -m 0755 "${dir}/geodata"
  download "${GEONAMES_URL}/cities500.zip" "${dir}/cities500.zip"
  for file in admin1CodesASCII.txt admin2Codes.txt countryInfo.txt; do
    download "${GEONAMES_URL}/${file}" "${dir}/geodata/${file}"
  done
  download "${NATURAL_EARTH_URL}" "${dir}/geodata/ne_10m_admin_0_countries.geojson"
  verify_sha256 "${dir}/geodata/ne_10m_admin_0_countries.geojson" "${NATURAL_EARTH_SHA256}"
  unzip -q "${dir}/cities500.zip" -d "${dir}/geodata"
  date --iso-8601=seconds | tr -d "\n" >"${dir}/geodata/geodata-date.txt"
  chmod 0644 "${dir}/geodata/"*
  swap_dir "${dir}/geodata" "${GEODATA_DIR}"
  rm -rf "${dir}"
  msg_ok "Downloaded the reverse geocoding data"
}

latest_version() {
  local tag
  tag="$(curl -fsSL --retry 3 "${API_URL}/releases/latest" 2>/dev/null | jq -r '.tag_name // empty')" || true
  echo "${tag#v}"
}

# sets RELEASE_VERSION, and RELEASE_TARBALL with RELEASE_SHA256 when it comes from IMORA_TARBALL.
resolve_release() {
  RELEASE_TARBALL=""
  RELEASE_SHA256=""
  if [[ -n "${IMORA_TARBALL:-}" ]]; then
    if [[ ! -f "${IMORA_TARBALL}" ]]; then
      msg_error "IMORA_TARBALL ${IMORA_TARBALL} does not exist"
      exit 1
    fi
    RELEASE_TARBALL="${IMORA_TARBALL}"
    RELEASE_VERSION="${IMORA_VERSION:-}"
    if [[ -z "${RELEASE_VERSION}" && "$(basename "${IMORA_TARBALL}")" =~ ^imora-(.+)-linux-(amd64|arm64)\.tar\.gz$ ]]; then
      RELEASE_VERSION="${BASH_REMATCH[1]}"
    fi
    RELEASE_VERSION="${RELEASE_VERSION:-local}"
    if [[ -f "${IMORA_TARBALL}.sha256" ]]; then
      RELEASE_SHA256="$(awk '{print $1; exit}' "${IMORA_TARBALL}.sha256")"
    fi
    return 0
  fi
  RELEASE_VERSION="$(latest_version)"
  if [[ -z "${RELEASE_VERSION}" ]]; then
    msg_error "Could not find the latest Imora release at ${API_URL}/releases/latest"
    exit 1
  fi
}

# downloads, verifies and unpacks the release into STAGED_RELEASE, nothing running is touched.
stage_release() {
  local dir name url
  dir="$(mktemp -d -p "${SCRATCH}")"
  STAGED_RELEASE="${dir}"
  name="imora-${RELEASE_VERSION}-linux-${ARCH}.tar.gz"
  if [[ -n "${RELEASE_TARBALL}" ]]; then
    msg_info "Unpacking Imora ${RELEASE_VERSION} from ${RELEASE_TARBALL}"
    cp "${RELEASE_TARBALL}" "${dir}/${name}"
  else
    msg_info "Downloading Imora ${RELEASE_VERSION}"
    url="${REPO_URL}/releases/download/${RELEASE_VERSION}/${name}"
    download "${url}" "${dir}/${name}"
    download "${url}.sha256" "${dir}/${name}.sha256"
    RELEASE_SHA256="$(awk '{print $1; exit}' "${dir}/${name}.sha256")"
  fi
  if [[ -n "${RELEASE_SHA256}" ]]; then
    verify_sha256 "${dir}/${name}" "${RELEASE_SHA256}"
  else
    msg_warn "No checksum next to ${RELEASE_TARBALL}, skipping the verification"
  fi
  install -d -m 0755 "${dir}/extract" "${dir}/bin"
  tar -xzf "${dir}/${name}" -C "${dir}/extract"
  rm -f "${dir}/${name}"
  local binary found
  for binary in imora imora-ml; do
    found="$(find "${dir}/extract" -maxdepth 2 -type f -name "${binary}" -print -quit)"
    if [[ -z "${found}" ]]; then
      msg_error "The release tarball has no ${binary} binary"
      return 1
    fi
    install -m 0755 "${found}" "${dir}/bin/${binary}"
  done
  msg_ok "Verified Imora ${RELEASE_VERSION}"
}

# swaps the staged binaries into the bin folder.
activate_release() {
  local license
  license="$(find "${STAGED_RELEASE}/extract" -maxdepth 2 -type f -name LICENSE -print -quit)"
  [[ -n "${license}" ]] && install -m 0644 "${license}" "${INSTALL_DIR}/LICENSE"
  swap_dir "${STAGED_RELEASE}/bin" "${BIN_DIR}"
  rm -rf "${STAGED_RELEASE}"
  echo "${RELEASE_VERSION}" >"${VERSION_FILE}"
  msg_ok "Installed Imora ${RELEASE_VERSION}"
}

paths_env() {
  cat <<EOF
# Paths of what this script installed.
IMORA_EXIFTOOL=${EXIFTOOL_DIR}/exiftool
IMORA_GEODATA=${GEODATA_DIR}
FFMPEG_PATH=/usr/lib/jellyfin-ffmpeg/ffmpeg
FFPROBE_PATH=/usr/lib/jellyfin-ffmpeg/ffprobe
MACHINE_LEARNING_CACHE_FOLDER=${CACHE_DIR}
EOF
}

write_env() {
  local password=$1 timezone
  timezone="$(cat /etc/timezone 2>/dev/null || true)"
  [[ -z "${timezone}" ]] && timezone="$(readlink /etc/localtime 2>/dev/null | sed 's|.*/zoneinfo/||')"
  umask 0077
  cat <<EOF >"${ENV_FILE}"
# Imora settings, read by imora.service and imora-ml.service.
# Imora takes Immich's variables with IMORA_ in place of IMMICH_, it ignores IMMICH_* ones.
# Restart both services after a change.
TZ=${timezone:-UTC}

IMORA_PORT=2283
# IMORA_HOST=0.0.0.0
IMORA_MEDIA_LOCATION=${UPLOAD_DIR}
IMORA_MACHINE_LEARNING_URL=http://127.0.0.1:3003
# true for Immich's security headers, a json file for your own.
# IMORA_HELMET_FILE=false

DB_HOSTNAME=127.0.0.1
DB_PORT=5432
DB_USERNAME=imora
DB_PASSWORD=${password}
DB_DATABASE_NAME=imora
# Imora finds VectorChord or pgvector by itself.
# DB_VECTOR_EXTENSION=

REDIS_HOSTNAME=127.0.0.1
REDIS_PORT=6379

# Machine learning service.
IMORA_ML_HOST=127.0.0.1
IMORA_ML_PORT=3003
# For OpenVINO, faster and a bit less accurate than the default FP32.
# MACHINE_LEARNING_OPENVINO_PRECISION=FP16

$(paths_env)
EOF
  umask 0022
  chown imora:imora "${ENV_FILE}"
  chmod 0600 "${ENV_FILE}"
}

# the .env.example of a migration: the old install's settings renamed for imora, then imora's paths.
write_env_example() {
  local example="${INSTALL_DIR}/.env.example" old="${IMORA_EXISTING_ENV:-}"
  if [[ -z "${old}" ]]; then
    local candidate
    for candidate in /opt/immich/.env /opt/gallery/.env; do
      if [[ -f "${candidate}" ]]; then
        old="${candidate}"
        break
      fi
    done
  fi
  {
    echo "# Imora settings for an existing Immich or Gallery database and media folder."
    echo "# Fill in the DB_* of the existing database and IMORA_MEDIA_LOCATION, the existing media folder,"
    echo "# then copy this file to ${ENV_FILE}, owned by imora with mode 600."
    echo
    if [[ -n "${old}" && -f "${old}" ]]; then
      echo "# From ${old}, IMMICH_* renamed to IMORA_*."
      sed -E \
        -e 's/^(export[[:space:]]+)?IMMICH_/\1IMORA_/' \
        -e 's/^(DB_VECTOR_EXTENSION=)/# imora finds the extension by itself: \1/' \
        -e 's/^(MACHINE_LEARNING_CACHE_FOLDER=|IMORA_EXIFTOOL=|FFMPEG_PATH=|FFPROBE_PATH=|IMORA_GEODATA=)/# replaced below: \1/' \
        "${old}"
      grep -q '^IMMICH_MACHINE_LEARNING_URL=\|^IMORA_MACHINE_LEARNING_URL=' "${old}" ||
        echo "IMORA_MACHINE_LEARNING_URL=http://127.0.0.1:3003"
      if grep -Eq '^(export[[:space:]]+)?IMMICH_(HOST|PORT)=' "${old}"; then
        echo
        echo "# IMMICH_HOST and IMMICH_PORT became IMORA_HOST and IMORA_PORT, the server's address."
        echo "# Immich's machine learning read them too, Imora's reads IMORA_ML_HOST and IMORA_ML_PORT below."
      fi
    else
      cat <<EOF
IMORA_PORT=2283
IMORA_MEDIA_LOCATION=/path/to/the/existing/upload
IMORA_MACHINE_LEARNING_URL=http://127.0.0.1:3003

DB_HOSTNAME=127.0.0.1
DB_PORT=5432
DB_USERNAME=
DB_PASSWORD=
DB_DATABASE_NAME=

REDIS_HOSTNAME=127.0.0.1
REDIS_PORT=6379
EOF
    fi
    echo
    echo "IMORA_ML_HOST=127.0.0.1"
    echo "IMORA_ML_PORT=3003"
    echo
    paths_env
  } >"${example}"
  chmod 0600 "${example}"
  EXISTING_OLD_ENV="${old}"
}

write_if_changed() {
  local target=$1 content
  content="$(cat)"
  if [[ ! -f "${target}" || "$(cat "${target}")" != "${content}" ]]; then
    printf '%s\n' "${content}" >"${target}"
    UNITS_CHANGED=1
  fi
}

# the units, and a sandbox exception when the media lives outside /opt/imora/upload.
write_units() {
  UNITS_CHANGED=0
  write_if_changed /etc/systemd/system/imora.service <<EOF
[Unit]
Description=Imora, a photo and video server compatible with Immich
Documentation=${REPO_URL}
After=network-online.target postgresql.service valkey-server.service redis-server.service imora-ml.service
Wants=network-online.target imora-ml.service

[Service]
Type=simple
User=imora
Group=imora
EnvironmentFile=${ENV_FILE}
Environment=RUST_LOG=imora=info,tower_http=info
WorkingDirectory=${INSTALL_DIR}
ExecStart=${BIN_DIR}/imora
Restart=on-failure
RestartSec=5
SyslogIdentifier=imora
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
UMask=0077
# originals, thumbnails, encoded videos, sidecars and profile pictures.
ReadWritePaths=${UPLOAD_DIR}

[Install]
WantedBy=multi-user.target
EOF
  write_if_changed /etc/systemd/system/imora-ml.service <<EOF
[Unit]
Description=Imora machine learning
Documentation=${REPO_URL}
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=imora
Group=imora
EnvironmentFile=${ENV_FILE}
Environment=IMORA_ONNXRUNTIME_PATH=${ORT_DIR}/libonnxruntime.so
Environment=RUST_LOG=imora_ml=info
WorkingDirectory=${INSTALL_DIR}
ExecStart=${BIN_DIR}/imora-ml
Restart=on-failure
RestartSec=5
SyslogIdentifier=imora-ml
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
UMask=0077
# downloaded models and openvino's compiled model cache.
ReadWritePaths=${CACHE_DIR}

[Install]
WantedBy=multi-user.target
EOF
  local media cache dropin
  media="$(env_value IMORA_MEDIA_LOCATION "${ENV_FILE}")"
  dropin=/etc/systemd/system/imora.service.d/media.conf
  if [[ -n "${media}" && "${media%/}" != "${UPLOAD_DIR}" ]]; then
    install -d -m 0755 "$(dirname "${dropin}")"
    write_if_changed "${dropin}" <<EOF
[Service]
ReadWritePaths=-${media}
EOF
  elif [[ -f "${dropin}" ]]; then
    rm -f "${dropin}"
    UNITS_CHANGED=1
  fi
  cache="$(env_value MACHINE_LEARNING_CACHE_FOLDER "${ENV_FILE}")"
  dropin=/etc/systemd/system/imora-ml.service.d/cache.conf
  if [[ -n "${cache}" && "${cache%/}" != "${CACHE_DIR}" ]]; then
    install -d -m 0755 "$(dirname "${dropin}")"
    write_if_changed "${dropin}" <<EOF
[Service]
ReadWritePaths=-${cache}
EOF
  elif [[ -f "${dropin}" ]]; then
    rm -f "${dropin}"
    UNITS_CHANGED=1
  fi
  if [[ "${UNITS_CHANGED}" == "1" ]] && has_systemd; then
    systemctl daemon-reload
  fi
}

# community-scripts style update command, it runs the latest ct script which updates in place.
write_update_command() {
  cat <<EOF >/usr/bin/update
#!/usr/bin/env bash
set -a
[ -f /etc/profile.d/90-http-proxy.sh ] && . /etc/profile.d/90-http-proxy.sh
set +a
exec bash -c "\$(curl -fsSL "\${IMORA_SCRIPTS_URL:-${SCRIPTS_URL}}/ct/imora.sh")" imora-update "\$@"
EOF
  chmod 0755 /usr/bin/update
}

start_services() {
  if has_systemd; then
    msg_info "Starting Imora"
    silent systemctl enable --now imora-ml.service imora.service
    msg_ok "Started Imora"
  else
    msg_warn "systemd is not running, start ${BIN_DIR}/imora-ml and ${BIN_DIR}/imora by hand with ${ENV_FILE}"
  fi
}

existing_notes() {
  local media
  media="$(env_value IMMICH_MEDIA_LOCATION "${EXISTING_OLD_ENV:-}")"
  [[ -z "${media}" ]] && media="$(env_value IMORA_MEDIA_LOCATION "${EXISTING_OLD_ENV:-}")"
  echo
  echo -e "${INFO}${BL}Imora is installed next to the existing setup, nothing was started. Next steps:${CL}"
  cat <<EOF
  1. Stop the old server and its machine learning, for example:
       systemctl disable --now immich-web immich-ml
  2. Review ${INSTALL_DIR}/.env.example: DB_* of the existing database, IMORA_MEDIA_LOCATION
     of the existing media folder${media:+ (${media})}, and the old IMMICH_* variables, renamed IMORA_*.
     Then install it:
       install -m 600 -o imora -g imora ${INSTALL_DIR}/.env.example ${ENV_FILE}
  3. Give imora the media: keep it where it is and run
       chown -R imora:imora ${media:-/path/to/media}
     or move it into ${UPLOAD_DIR} and set IMORA_MEDIA_LOCATION=${UPLOAD_DIR}.
     Imora rewrites the stored file paths on its first start when the location changed.
  4. Run update, it opens the service sandbox to that media folder, then start Imora:
       update
       systemctl enable --now imora-ml imora
EOF
}

# ---------------------------------------------------------------------------
# Flows.
# ---------------------------------------------------------------------------

install_flow() {
  preflight
  echo "==== install $(date --iso-8601=seconds)" >>"${LOG_FILE}"
  install_base
  install_media
  install_redis
  install_postgresql
  create_user
  install_exiftool
  install_onnxruntime
  install_geodata
  resolve_release
  stage_release
  activate_release

  if [[ "${IMORA_EXISTING:-0}" == "1" ]]; then
    if [[ -f "${ENV_FILE}" ]]; then
      msg_ok "Kept ${ENV_FILE}"
    fi
    write_env_example
    msg_ok "Wrote ${INSTALL_DIR}/.env.example"
  elif [[ -f "${ENV_FILE}" ]]; then
    msg_ok "Kept ${ENV_FILE}"
  else
    local password
    password="$(random_password)"
    create_database "${password}"
    write_env "${password}"
    msg_ok "Wrote ${ENV_FILE}"
  fi

  msg_info "Creating the services and the update command"
  write_units
  write_update_command
  msg_ok "Created the services and the update command"

  if [[ "${IMORA_EXISTING:-0}" == "1" ]]; then
    existing_notes
    return 0
  fi
  start_services
  echo
  msg_ok "Imora ${RELEASE_VERSION} is installed"
  echo -e "${INFO}${YW}Open it at:${CL} ${BGN}http://$(ip_address):2283${CL}"
}

update_flow() {
  preflight
  echo "==== update $(date --iso-8601=seconds)" >>"${LOG_FILE}"
  if [[ ! -x "${BIN_DIR}/imora" ]]; then
    msg_error "No ${APP} installation found in ${INSTALL_DIR}"
    exit 1
  fi
  local before after
  before="$(cat "${EXIFTOOL_DIR}/VERSION" "${ORT_DIR}/VERSION" 2>/dev/null || true)"
  UNITS_CHANGED=0
  [[ -f "${ENV_FILE}" ]] && write_units
  install_exiftool
  install_onnxruntime
  install_geodata
  after="$(cat "${EXIFTOOL_DIR}/VERSION" "${ORT_DIR}/VERSION" 2>/dev/null || true)"

  local running=0
  if has_systemd && systemctl is-active -q imora.service; then
    running=1
  fi

  resolve_release
  local installed
  installed="$(cat "${VERSION_FILE}" 2>/dev/null || true)"
  if [[ "${installed}" == "${RELEASE_VERSION}" && "${IMORA_FORCE:-0}" != "1" ]]; then
    msg_ok "Imora ${installed} is already up to date"
    if [[ "${running}" == "1" && ( "${UNITS_CHANGED}" == "1" || "${before}" != "${after}" ) ]]; then
      msg_info "Restarting Imora"
      silent systemctl restart imora-ml.service imora.service
      msg_ok "Restarted Imora with its new settings and libraries"
    fi
    return 0
  fi

  stage_release
  if [[ "${running}" == "1" ]]; then
    msg_info "Stopping Imora"
    silent systemctl stop imora.service imora-ml.service
    msg_ok "Stopped Imora"
  fi
  activate_release
  write_update_command
  if [[ "${running}" == "1" ]]; then
    msg_info "Starting Imora"
    silent systemctl start imora-ml.service imora.service
    msg_ok "Started Imora"
  fi
  msg_ok "Updated Imora from ${installed:-nothing} to ${RELEASE_VERSION}"
}

VERBOSE="${VERBOSE:-no}"
case "${1:-install}" in
install) install_flow ;;
update) update_flow ;;
*)
  echo "Usage: $0 [install|update]" >&2
  exit 2
  ;;
esac
