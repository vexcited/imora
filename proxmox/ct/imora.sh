#!/usr/bin/env bash
# Imora LXC for Proxmox VE, in the style of community-scripts/ProxmoxVE.
# On the Proxmox host it creates a Debian 13 container and installs Imora in it,
# inside an Imora container it updates Imora, which is what the update command runs.
#   bash -c "$(curl -fsSL https://code.vexcited.com/imora/imora/raw/branch/main/proxmox/ct/imora.sh)"
# Source: https://code.vexcited.com/imora/imora
#
# Every var_* below can be set in the environment, mode=default or mode=advanced skips the menu.
# IMORA_TARBALL=path on the host installs that release tarball instead of the latest release.

set -Eeuo pipefail

APP="Imora"
NSAPP="imora"
var_tags="${var_tags:-photos}"
var_cpu="${var_cpu:-4}"
var_ram="${var_ram:-4096}"
var_swap="${var_swap:-2048}"
var_disk="${var_disk:-20}"
var_os="${var_os:-debian}"
var_version="${var_version:-13}"
var_unprivileged="${var_unprivileged:-1}"
var_gpu="${var_gpu:-yes}"

REPO_URL="https://code.vexcited.com/imora/imora"
SCRIPTS_URL="${IMORA_SCRIPTS_URL:-${REPO_URL}/raw/branch/main/proxmox}"
LOG_FILE="/tmp/imora-ct-$$.log"

# ---------------------------------------------------------------------------
# Output helpers, the same look as community-scripts without the emoji icons.
# ---------------------------------------------------------------------------

YW=$'\033[33m'
YWB=$'\033[93m'
BL=$'\033[36m'
RD=$'\033[01;31m'
GN=$'\033[1;92m'
DGN=$'\033[32m'
BGN=$'\033[4;92m'
BOLD=$'\033[1m'
CL=$'\033[m'
TAB="  "
CM="${TAB}[ok]${TAB}"
CROSS="${TAB}[!!]${TAB}"
INFO="${TAB}[i]${TAB}"
WAIT="${TAB}[..]${TAB}"
ITEM="${TAB} - ${TAB}"
BACKTITLE="Proxmox VE Helper Scripts"

SPINNER_PID=""

header_info() {
  clear 2>/dev/null || true
  cat <<'EOF'
    ____
   /  _/___ ___  ____  _________ _
   / // __ `__ \/ __ \/ ___/ __ `/
 _/ // / / / / / /_/ / /  / /_/ /
/___/_/ /_/ /_/\____/_/   \__,_/

EOF
}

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
  if [[ "${VERBOSE:-no}" == "yes" || ! -t 1 ]]; then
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

silent() {
  if [[ "${VERBOSE:-no}" == "yes" ]]; then
    "$@" 2>&1 | tee -a "${LOG_FILE}"
  else
    "$@" >>"${LOG_FILE}" 2>&1
  fi
}

on_error() {
  local code=$? line=$1 command=$2
  stop_spinner
  if [[ "${FUNCNAME[1]:-}" == "silent" ]]; then
    line="${BASH_LINENO[1]}"
    command="the command at that line"
  fi
  msg_error "Failed with exit code ${code} at line ${line}: ${command}"
  if [[ -s "${LOG_FILE}" ]]; then
    echo -e "${YW}Last lines of ${LOG_FILE}:${CL}" >&2
    tail -n 20 "${LOG_FILE}" >&2
  fi
  exit "${code}"
}

exit_script() {
  stop_spinner
  clear 2>/dev/null || true
  msg_error "User exited script"
  exit 0
}

trap 'on_error "${LINENO}" "${BASH_COMMAND}"' ERR
trap stop_spinner EXIT

# the install script next to this one in a checkout, else the published one.
fetch_install_script() {
  local target=$1 here=""
  if [[ -n "${BASH_SOURCE[0]:-}" && -f "${BASH_SOURCE[0]}" ]]; then
    here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  fi
  if [[ -n "${here}" && -f "${here}/../install/imora-install.sh" ]]; then
    cp "${here}/../install/imora-install.sh" "${target}"
  else
    curl -fsSL --retry 3 -o "${target}" "${SCRIPTS_URL}/install/imora-install.sh"
  fi
}

# ---------------------------------------------------------------------------
# Update, when this runs inside an Imora container or machine.
# ---------------------------------------------------------------------------

check_container_resources() {
  local cores ram
  cores="$(nproc)"
  ram="$(awk '/^MemTotal/ {printf "%d", $2 / 1024}' /proc/meminfo)"
  if [[ "${cores}" -lt "${var_cpu}" || "${ram}" -lt $((var_ram * 9 / 10)) ]]; then
    msg_warn "Under-provisioned: ${cores} CPU and ${ram} MiB of RAM, ${APP} wants ${var_cpu} CPU and ${var_ram} MiB"
    if [[ -t 0 ]]; then
      local answer
      read -r -p "${TAB}Continue the update anyway? <y/N> " answer
      [[ "${answer,,}" =~ ^(y|yes)$ ]] || exit_script
    fi
  fi
}

check_container_storage() {
  local used
  used="$(df / --output=pcent | tail -n 1 | tr -dc '0-9')"
  if [[ "${used}" -gt 80 ]]; then
    msg_warn "The root disk is ${used}% full"
    if [[ -t 0 ]]; then
      local answer
      read -r -p "${TAB}Continue the update anyway? <y/N> " answer
      [[ "${answer,,}" =~ ^(y|yes)$ ]] || exit_script
    fi
  fi
}

update_script() {
  header_info
  if [[ ! -x /opt/imora/bin/imora ]]; then
    msg_error "No ${APP} Installation Found!"
    exit 1
  fi
  check_container_storage
  check_container_resources
  local script
  script="$(mktemp)"
  fetch_install_script "${script}"
  local code=0
  VERBOSE="${VERBOSE}" bash "${script}" update || code=$?
  rm -f "${script}"
  exit "${code}"
}

# ---------------------------------------------------------------------------
# Container creation, on the Proxmox host.
# ---------------------------------------------------------------------------

pve_check() {
  local version
  version="$(pveversion | awk -F'/' '{print $2}' | awk -F'-' '{print $1}')"
  if [[ ! "${version}" =~ ^(8|9)\. ]]; then
    msg_error "This version of Proxmox VE is not supported, ${APP} needs Proxmox VE 8 or 9"
    exit 1
  fi
  PVE_VERSION="${version}"
}

root_check() {
  if [[ "$(id -u)" -ne 0 || "$(ps -o comm= -p "${PPID}")" == "sudo" ]]; then
    msg_error "Run this script as root, not through sudo"
    exit 1
  fi
}

arch_check() {
  ARCH="$(dpkg --print-architecture)"
  case "${ARCH}" in
  amd64) ;;
  arm64) msg_warn "Proxmox VE on arm64 is unofficial, the host needs a Debian 13 arm64 template" ;;
  *)
    msg_error "Unsupported architecture ${ARCH}"
    exit 1
    ;;
  esac
}

default_settings() {
  CT_ID="${var_ctid:-$(pvesh get /cluster/nextid)}"
  HN="${var_hostname:-${NSAPP}}"
  DISK_SIZE="${var_disk}"
  CORE_COUNT="${var_cpu}"
  RAM_SIZE="${var_ram}"
  SWAP_SIZE="${var_swap}"
  BRG="${var_brg:-vmbr0}"
  NET="${var_net:-dhcp}"
  GATE="${var_gateway:-}"
  CT_TYPE="${var_unprivileged}"
  PW="${var_pw:-}"
  ENABLE_GPU="${var_gpu}"
  VERBOSE="${var_verbose:-no}"
  TAGS="${NSAPP};${var_tags}"
}

echo_settings() {
  local type="Unprivileged"
  [[ "${CT_TYPE}" == "0" ]] && type="Privileged"
  echo -e "${ITEM}${BOLD}${DGN}PVE Version ${BGN}${PVE_VERSION}${CL}"
  echo -e "${ITEM}${BOLD}${DGN}Container ID: ${BGN}${CT_ID}${CL}"
  echo -e "${ITEM}${BOLD}${DGN}Operating System: ${BGN}${var_os} (${var_version})${CL}"
  echo -e "${ITEM}${BOLD}${DGN}Container Type: ${BGN}${type}${CL}"
  echo -e "${ITEM}${BOLD}${DGN}Hostname: ${BGN}${HN}${CL}"
  echo -e "${ITEM}${BOLD}${DGN}Disk Size: ${BGN}${DISK_SIZE} GB${CL}"
  echo -e "${ITEM}${BOLD}${DGN}CPU Cores: ${BGN}${CORE_COUNT}${CL}"
  echo -e "${ITEM}${BOLD}${DGN}RAM Size: ${BGN}${RAM_SIZE} MiB${CL}"
  echo -e "${ITEM}${BOLD}${DGN}Swap Size: ${BGN}${SWAP_SIZE} MiB${CL}"
  echo -e "${ITEM}${BOLD}${DGN}Bridge: ${BGN}${BRG}${CL}"
  echo -e "${ITEM}${BOLD}${DGN}IPv4: ${BGN}${NET}${GATE:+ via ${GATE}}${CL}"
  echo -e "${ITEM}${BOLD}${DGN}GPU Passthrough: ${BGN}${ENABLE_GPU}${CL}"
  [[ "${VERBOSE}" == "yes" ]] && echo -e "${ITEM}${BOLD}${DGN}Verbose Mode: ${BGN}Enabled${CL}"
  return 0
}

# asks a whiptail input box, the answer goes to the variable named in the first argument.
ask() {
  local var=$1 title=$2 text=$3 value
  value="$(whiptail --backtitle "${BACKTITLE}" --title "${title}" --inputbox "${text}" 9 58 "${!var}" 3>&1 1>&2 2>&3)" || exit_script
  printf -v "${var}" '%s' "${value}"
}

ask_number() {
  local var=$1
  while true; do
    ask "$@"
    [[ "${!var}" =~ ^[0-9]+$ ]] && return 0
    whiptail --backtitle "${BACKTITLE}" --title "INVALID VALUE" --msgbox "Please enter a whole number." 8 58
  done
}

advanced_settings() {
  default_settings
  local choice
  choice="$(whiptail --backtitle "${BACKTITLE}" --title "CONTAINER TYPE" --radiolist "Choose the container type" 10 58 2 \
    "1" "Unprivileged" "$([[ "${CT_TYPE}" == "1" ]] && echo ON || echo OFF)" \
    "0" "Privileged" "$([[ "${CT_TYPE}" == "0" ]] && echo ON || echo OFF)" \
    3>&1 1>&2 2>&3)" || exit_script
  CT_TYPE="${choice}"

  local password confirm
  while true; do
    password="$(whiptail --backtitle "${BACKTITLE}" --title "ROOT PASSWORD" --passwordbox \
      "Set the root password, leave it blank for automatic console login" 9 58 3>&1 1>&2 2>&3)" || exit_script
    [[ -z "${password}" ]] && break
    if [[ "${#password}" -lt 5 ]]; then
      whiptail --backtitle "${BACKTITLE}" --title "PASSWORD TOO SHORT" --msgbox "Use at least 5 characters." 8 58
      continue
    fi
    confirm="$(whiptail --backtitle "${BACKTITLE}" --title "ROOT PASSWORD" --passwordbox "Confirm the root password" 9 58 3>&1 1>&2 2>&3)" || exit_script
    [[ "${password}" == "${confirm}" ]] && break
    whiptail --backtitle "${BACKTITLE}" --title "PASSWORD MISMATCH" --msgbox "The passwords do not match." 8 58
  done
  PW="${password}"

  while true; do
    ask_number CT_ID "CONTAINER ID" "Set the container ID"
    if pct status "${CT_ID}" >/dev/null 2>&1 || qm status "${CT_ID}" >/dev/null 2>&1; then
      whiptail --backtitle "${BACKTITLE}" --title "ID IN USE" --msgbox "ID ${CT_ID} is already used by a container or a VM." 8 58
      continue
    fi
    break
  done
  while true; do
    ask HN "HOSTNAME" "Set the hostname"
    HN="${HN,,}"
    [[ "${HN}" =~ ^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$ ]] && break
    whiptail --backtitle "${BACKTITLE}" --title "INVALID HOSTNAME" --msgbox "Use letters, digits and inner hyphens only." 8 58
  done
  ask_number DISK_SIZE "DISK SIZE" "Set the root disk size in GB, media can go on a mount point added later"
  ask_number CORE_COUNT "CORE COUNT" "Allocate CPU cores"
  ask_number RAM_SIZE "RAM" "Allocate RAM in MiB"
  ask_number SWAP_SIZE "SWAP" "Allocate swap in MiB"
  ask BRG "BRIDGE" "Set the network bridge"
  while true; do
    ask NET "IPV4 ADDRESS" "dhcp, or a static address in CIDR notation like 192.168.1.50/24"
    [[ "${NET}" == "dhcp" ]] && {
      GATE=""
      break
    }
    if [[ "${NET}" =~ ^([0-9]{1,3}\.){3}[0-9]{1,3}/([0-9]|[12][0-9]|3[0-2])$ ]]; then
      while true; do
        ask GATE "GATEWAY" "Set the gateway IP address"
        [[ "${GATE}" =~ ^([0-9]{1,3}\.){3}[0-9]{1,3}$ ]] && break
        whiptail --backtitle "${BACKTITLE}" --title "INVALID GATEWAY" --msgbox "Enter an IPv4 address like 192.168.1.1." 8 58
      done
      break
    fi
    whiptail --backtitle "${BACKTITLE}" --title "INVALID ADDRESS" --msgbox "Enter dhcp or an address like 192.168.1.50/24." 8 58
  done
  if whiptail --backtitle "${BACKTITLE}" --title "GPU PASSTHROUGH" --yesno \
    "Pass the Intel or AMD GPU of this host to the container?\n\nUsed for video transcoding, and by the machine learning service on Intel GPUs." 11 62; then
    ENABLE_GPU="yes"
  else
    ENABLE_GPU="no"
  fi
  if whiptail --backtitle "${BACKTITLE}" --title "VERBOSE MODE" --defaultno --yesno "Show every command's output during the install?" 8 58; then
    VERBOSE="yes"
  else
    VERBOSE="no"
  fi

  header_info
  echo -e "${INFO}${BOLD}${RD}Using Advanced Settings on node $(hostname)${CL}"
  echo_settings
  if ! whiptail --backtitle "${BACKTITLE}" --title "ADVANCED SETTINGS COMPLETE" --yesno \
    "Ready to create an ${APP} LXC?" 10 58; then
    header_info
    advanced_settings
  fi
}

install_script() {
  pve_check
  root_check
  arch_check
  command -v whiptail >/dev/null || {
    msg_error "whiptail is missing, install it with apt install whiptail"
    exit 1
  }
  header_info
  local choice="${mode:-}"
  if [[ -z "${choice}" ]]; then
    choice="$(whiptail --backtitle "${BACKTITLE}" --title "${APP} LXC" --ok-button "Select" --cancel-button "Exit Script" \
      --notags --menu "\nChoose an option:\n Use TAB or Arrow keys to navigate, ENTER to select.\n" 14 60 3 \
      "default" "Default Install" \
      "advanced" "Advanced Install" \
      "exit" "Exit" \
      3>&1 1>&2 2>&3)" || exit_script
  fi
  case "${choice}" in
  default | 1)
    header_info
    default_settings
    echo -e "${INFO}${BOLD}${BL}Using Default Settings on node $(hostname)${CL}"
    echo_settings
    echo -e "${INFO}${BOLD}${BL}Creating an ${APP} LXC using the above default settings${CL}"
    ;;
  advanced | 2)
    header_info
    advanced_settings
    ;;
  *) exit_script ;;
  esac
}

# picks a storage for a content type, asking when there is more than one.
select_storage() {
  local content=$1 label=$2 tag type free menu=() count=0
  while read -r tag type _ _ _ free _; do
    [[ -n "${tag}" ]] || continue
    menu+=("${tag}" "${type}, free $(numfmt --to=iec --from-unit=1024 --format %.1f "${free}")B" "OFF")
    count=$((count + 1))
  done < <(pvesm status -content "${content}" | awk 'NR > 1')
  if [[ "${count}" -eq 0 ]]; then
    msg_error "No storage holds ${label}s"
    exit 1
  fi
  if [[ "${count}" -eq 1 ]]; then
    STORAGE_RESULT="${menu[0]}"
    return 0
  fi
  menu[2]="ON"
  STORAGE_RESULT="$(whiptail --backtitle "${BACKTITLE}" --title "Storage Pools" --radiolist \
    "Which storage pool for the ${label}?\n(Spacebar to select)" 16 64 6 "${menu[@]}" 3>&1 1>&2 2>&3)" || exit_script
}

find_template() {
  local pattern="^${var_os}-${var_version}-standard_.*_${ARCH}\.tar\.(zst|xz|gz)$"
  TEMPLATE="$(pveam list "${TEMPLATE_STORAGE}" 2>/dev/null | awk 'NR > 1 {sub(".*/", "", $1); print $1}' |
    grep -E "${pattern}" | sort -V | tail -n 1 || true)"
  if [[ -n "${TEMPLATE}" ]]; then
    msg_ok "Using the template ${BL}${TEMPLATE}${CL}"
    return 0
  fi
  msg_info "Downloading the ${var_os} ${var_version} template"
  silent pveam update || msg_warn "pveam update failed, using the cached template list"
  TEMPLATE="$(pveam available -section system 2>/dev/null | awk '{print $2}' | grep -E "${pattern}" | sort -V | tail -n 1 || true)"
  if [[ -z "${TEMPLATE}" ]]; then
    msg_error "No ${var_os} ${var_version} template for ${ARCH}, check pveam available -section system"
    exit 1
  fi
  silent pveam download "${TEMPLATE_STORAGE}" "${TEMPLATE}"
  msg_ok "Downloaded the template ${BL}${TEMPLATE}${CL}"
}

# adds the intel or amd render and card nodes of the host to the container config.
configure_gpu_passthrough() {
  GPU_TYPE=""
  [[ "${ENABLE_GPU}" == "yes" && -d /dev/dri ]] || return 0
  local intel=() amd=() node vendor
  for node in /dev/dri/renderD* /dev/dri/card*; do
    [[ -e "${node}" ]] || continue
    vendor="$(cat "/sys/class/drm/$(basename "${node}")/device/vendor" 2>/dev/null || true)"
    case "${vendor}" in
    0x8086) intel+=("${node}") ;;
    0x1002 | 0x1022) amd+=("${node}") ;;
    *) ;;
    esac
  done
  [[ ${#amd[@]} -gt 0 && -e /dev/kfd ]] && amd+=("/dev/kfd")

  local devices=()
  if [[ ${#intel[@]} -gt 0 && ${#amd[@]} -gt 0 ]]; then
    local answer
    read -r -p "${TAB}Intel and AMD GPUs found, which one to pass through? <intel/amd/none> " answer
    case "${answer,,}" in
    intel) GPU_TYPE="INTEL" ;;
    amd) GPU_TYPE="AMD" ;;
    *) return 0 ;;
    esac
  elif [[ ${#intel[@]} -gt 0 ]]; then
    GPU_TYPE="INTEL"
  elif [[ ${#amd[@]} -gt 0 ]]; then
    GPU_TYPE="AMD"
  else
    msg_warn "No Intel or AMD GPU found for passthrough"
    return 0
  fi
  if [[ "${GPU_TYPE}" == "INTEL" ]]; then devices=("${intel[@]}"); else devices=("${amd[@]}"); fi

  local index=0 device
  for device in "${devices[@]}"; do
    echo "dev${index}: ${device},gid=44" >>"${LXC_CONFIG}"
    index=$((index + 1))
  done
  msg_ok "${GPU_TYPE} GPU passthrough configured (${#devices[@]} devices)"
}

# sets the gids of the passed devices to the video and render groups of the container.
fix_gpu_gids() {
  [[ -n "${GPU_TYPE}" ]] || return 0
  msg_info "Setting the GPU group IDs"
  local video render
  video="$(pct exec "${CT_ID}" -- sh -c "getent group video | cut -d: -f3")"
  render="$(pct exec "${CT_ID}" -- sh -c "getent group render | cut -d: -f3")"
  if [[ -z "${render}" ]]; then
    pct exec "${CT_ID}" -- groupadd -r render >/dev/null 2>&1 || true
    render="$(pct exec "${CT_ID}" -- sh -c "getent group render | cut -d: -f3")"
  fi
  [[ "${video}" =~ ^[0-9]+$ ]] || video=44
  [[ "${render}" =~ ^[0-9]+$ ]] || render=104
  pct stop "${CT_ID}" >/dev/null
  sed -i -E \
    -e "s|^(dev[0-9]+: /dev/dri/renderD[0-9]+),gid=[0-9]+|\1,gid=${render}|" \
    -e "s|^(dev[0-9]+: /dev/dri/card[0-9]+),gid=[0-9]+|\1,gid=${video}|" \
    -e "s|^(dev[0-9]+: /dev/kfd),gid=[0-9]+|\1,gid=${render}|" \
    "${LXC_CONFIG}"
  pct start "${CT_ID}" >/dev/null
  wait_for_network
  msg_ok "GPU passthrough configured (video:${video}, render:${render})"
}

wait_for_network() {
  local i ip=""
  for i in $(seq 1 60); do
    ip="$(pct exec "${CT_ID}" -- ip -4 -o addr show dev eth0 2>/dev/null | awk '{print $4}' | cut -d/ -f1 | head -n 1 || true)"
    [[ -n "${ip}" ]] && break
    sleep "$((i / 20 + 1))"
  done
  if [[ -z "${ip}" ]]; then
    msg_error "No IPv4 address in container ${CT_ID} after a few minutes, check the bridge and DHCP"
    exit 1
  fi
  IP="${ip}"
}

destroy_on_failure() {
  local code=$1
  msg_error "Installation failed in container ${CT_ID} (exit code ${code})"
  echo -e "${INFO}${YW}The install log is /var/log/imora-install.log in the container${CL}"
  if [[ -t 0 ]] && whiptail --backtitle "${BACKTITLE}" --title "INSTALL FAILED" --defaultno --yesno \
    "Remove the broken container ${CT_ID}?" 8 58; then
    pct stop "${CT_ID}" >/dev/null 2>&1 || true
    pct destroy "${CT_ID}" >/dev/null 2>&1 || true
    msg_ok "Removed container ${CT_ID}"
  else
    msg_warn "Kept container ${CT_ID} to look at, remove it with pct destroy ${CT_ID}"
  fi
  exit "${code}"
}

build_container() {
  select_storage vztmpl "container template"
  TEMPLATE_STORAGE="${STORAGE_RESULT}"
  select_storage rootdir "container"
  CONTAINER_STORAGE="${STORAGE_RESULT}"
  msg_ok "Using ${BL}${CONTAINER_STORAGE}${CL}${GN} for the container and ${BL}${TEMPLATE_STORAGE}${CL}${GN} for the template"
  find_template

  local net="name=eth0,bridge=${BRG},ip=${NET}" features="nesting=1"
  [[ -n "${GATE}" ]] && net+=",gw=${GATE}"
  [[ "${CT_TYPE}" == "1" ]] && features+=",keyctl=1"
  local options=(
    -hostname "${HN}"
    -tags "${TAGS}"
    -features "${features}"
    -net0 "${net}"
    -onboot 1
    -cores "${CORE_COUNT}"
    -memory "${RAM_SIZE}"
    -swap "${SWAP_SIZE}"
    -rootfs "${CONTAINER_STORAGE}:${DISK_SIZE}"
    -ostype "${var_os}"
    -unprivileged "${CT_TYPE}"
    -timezone host
  )
  [[ -n "${PW}" ]] && options+=(-password "${PW}")

  msg_info "Creating LXC Container"
  silent pct create "${CT_ID}" "${TEMPLATE_STORAGE}:vztmpl/${TEMPLATE}" "${options[@]}"
  LXC_CONFIG="/etc/pve/lxc/${CT_ID}.conf"
  msg_ok "Created LXC Container ${BL}${CT_ID}${CL}"

  configure_gpu_passthrough

  msg_info "Starting LXC Container"
  pct start "${CT_ID}"
  wait_for_network
  msg_ok "Started LXC Container"
  fix_gpu_gids

  msg_info "Customizing LXC Container"
  if ! pct exec "${CT_ID}" -- ping -c 1 -W 3 deb.debian.org >/dev/null 2>&1; then
    msg_warn "The container cannot reach deb.debian.org yet, the install may fail"
  fi
  if [[ -z "${PW}" ]]; then
    # shellcheck disable=SC2016
    pct exec "${CT_ID}" -- bash -c '
      mkdir -p /etc/systemd/system/container-getty@1.service.d
      cat <<EOF >/etc/systemd/system/container-getty@1.service.d/override.conf
[Service]
ExecStart=
ExecStart=-/sbin/agetty --autologin root --noclear --keep-baud tty%I 115200,38400,9600 \$TERM
EOF
      systemctl daemon-reload
      systemctl restart container-getty@1.service' >>"${LOG_FILE}" 2>&1 || true
  fi
  local script env=(VERBOSE="${VERBOSE}")
  script="$(mktemp)"
  fetch_install_script "${script}"
  pct push "${CT_ID}" "${script}" /root/imora-install.sh --perms 0755
  rm -f "${script}"
  if [[ -n "${IMORA_TARBALL:-}" ]]; then
    local name
    name="$(basename "${IMORA_TARBALL}")"
    pct push "${CT_ID}" "${IMORA_TARBALL}" "/root/${name}"
    [[ -f "${IMORA_TARBALL}.sha256" ]] && pct push "${CT_ID}" "${IMORA_TARBALL}.sha256" "/root/${name}.sha256"
    env+=(IMORA_TARBALL="/root/${name}")
  fi
  [[ -n "${IMORA_VERSION:-}" ]] && env+=(IMORA_VERSION="${IMORA_VERSION}")
  [[ -n "${IMORA_ML_RUNTIME:-}" ]] && env+=(IMORA_ML_RUNTIME="${IMORA_ML_RUNTIME}")
  [[ -n "${IMORA_SCRIPTS_URL:-}" ]] && env+=(IMORA_SCRIPTS_URL="${IMORA_SCRIPTS_URL}")
  msg_ok "Customized LXC Container"

  local code=0
  pct exec "${CT_ID}" -- env "${env[@]}" bash /root/imora-install.sh install || code=$?
  pct exec "${CT_ID}" -- bash -c 'rm -f /root/imora-install.sh /root/imora-*.tar.gz /root/imora-*.tar.gz.sha256' || true
  [[ "${code}" -eq 0 ]] || destroy_on_failure "${code}"
}

description() {
  local html
  html="$(
    cat <<EOF
<div align='center'>
  <h2 style='font-size: 24px; margin: 20px 0;'>${APP} LXC</h2>
  <p>A photo and video server compatible with Immich.</p>
  <p><a href='${REPO_URL}' target='_blank' rel='noopener noreferrer'>Source</a>
   | <a href='http://${IP}:2283' target='_blank' rel='noopener noreferrer'>Open ${APP}</a></p>
</div>
EOF
  )"
  pct set "${CT_ID}" -description "${html}" >/dev/null
}

# on the host this creates a container, anywhere else it updates the install it runs in.
start() {
  if command -v pveversion >/dev/null 2>&1; then
    install_script
    return 0
  fi
  VERBOSE="no"
  if command -v whiptail >/dev/null 2>&1 && [[ -t 0 && "${TERM:-dumb}" != "dumb" ]]; then
    local choice
    choice="$(whiptail --backtitle "${BACKTITLE}" --title "${APP} LXC Update" --menu \
      "Support/Update functions for ${APP} LXC. Choose an option:" 12 60 3 \
      "1" "YES (Silent Mode)" \
      "2" "YES (Verbose Mode)" \
      "3" "NO (Cancel Update)" --nocancel --default-item "1" 3>&1 1>&2 2>&3)" || exit_script
    case "${choice}" in
    1) VERBOSE="no" ;;
    2) VERBOSE="yes" ;;
    *) exit_script ;;
    esac
  fi
  update_script
}

start
build_container
description

msg_ok "Completed successfully!"
echo -e "${INFO}${GN}${APP} setup has been successfully initialized!${CL}"
echo -e "${INFO}${YW}Access it using the following URL:${CL}"
echo -e "${TAB}${TAB}${BGN}http://${IP}:2283${CL}"
IMORA_UID="$(pct exec "${CT_ID}" -- id -u imora 2>/dev/null || echo 999)"
[[ "${CT_TYPE}" == "1" ]] && IMORA_UID=$((IMORA_UID + 100000))
echo -e "${INFO}${YW}To keep the media on another disk, stop the container and add a mount point, for example:${CL}"
echo -e "${TAB}${TAB}chown -R ${IMORA_UID}:${IMORA_UID} /tank/photos"
echo -e "${TAB}${TAB}pct set ${CT_ID} -mp0 /tank/photos,mp=/opt/imora/upload"
