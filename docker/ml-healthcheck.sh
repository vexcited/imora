#!/usr/bin/env bash

host="${IMORA_ML_HOST:-localhost}"
if [[ $host == 0.0.0.0 || $host == "::" || $host == "[::]" ]]; then
  host=localhost
elif [[ $host == *:* && $host != \[* ]]; then
  host="[$host]"
fi

curl -fsS -o /dev/null -m 2 "http://$host:${IMORA_ML_PORT:-3003}/ping"
