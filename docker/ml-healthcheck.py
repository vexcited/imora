#!/usr/bin/env python3
# Immich's healthcheck.py for imora-ml: its ping answers within two seconds.
import os
import sys
import urllib.request

host = os.getenv("IMORA_ML_HOST", "localhost")
if host in ("0.0.0.0", "::", "[::]"):
    host = "localhost"
elif ":" in host and not host.startswith("["):
    host = f"[{host}]"

try:
    with urllib.request.urlopen(f"http://{host}:{os.getenv('IMORA_ML_PORT', '3003')}/ping", timeout=2) as response:
        sys.exit(0 if response.status == 200 else 1)
except Exception:
    sys.exit(1)
