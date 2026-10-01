#!/usr/bin/env bash
# Immich's start.sh secrets: DB_PASSWORD_FILE and the others are read into their variables,
# also from systemd's CREDENTIALS_DIRECTORY.
set -euo pipefail

read_file_and_export() {
  local file="${!1:-}"
  if [[ -z $file && -n ${CREDENTIALS_DIRECTORY:-} && -e "$CREDENTIALS_DIRECTORY/$2" ]]; then
    file="$CREDENTIALS_DIRECTORY/$2"
  fi
  if [[ -n $file ]]; then
    export "$2"="$(< "$file")"
    unset "$1"
  fi
}

read_file_and_export DB_URL_FILE DB_URL
read_file_and_export DB_HOSTNAME_FILE DB_HOSTNAME
read_file_and_export DB_DATABASE_NAME_FILE DB_DATABASE_NAME
read_file_and_export DB_USERNAME_FILE DB_USERNAME
read_file_and_export DB_PASSWORD_FILE DB_PASSWORD
read_file_and_export REDIS_PASSWORD_FILE REDIS_PASSWORD

exec imora "$@"
