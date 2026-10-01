#!/usr/bin/env bash
# Immich's immich-healthcheck: the api answers its ping, unless this container runs no api worker.

if [[ (-n ${IMORA_WORKERS_INCLUDE:-} && ${IMORA_WORKERS_INCLUDE} != *api*) || ${IMORA_WORKERS_EXCLUDE:-} == *api* ]]; then
  exit 0
fi

host="${IMORA_HOST:-localhost}"
if [[ $host == 0.0.0.0 || $host == "::" || $host == "[::]" ]]; then
  host=localhost
fi

[[ $(curl -fsS -m 2 "http://$host:${IMORA_PORT:-2283}/api/server/ping") == '{"res":"pong"}' ]]
