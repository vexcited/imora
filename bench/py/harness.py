"""the same timing as crates/imora-bench, for gallery's python machine learning service."""

import json
import os
import sys
import time

BUDGET = float(os.environ.get("BENCH_TIME_MS", "2000")) / 1000
FILTER = next((a for a in sys.argv[1:] if not a.startswith("-")), None)


def bench(krate: str, case: str, fn, impl: str = "gallery") -> None:
    if FILTER and FILTER not in case:
        return
    batch = 1
    while True:
        start = time.perf_counter_ns()
        for _ in range(batch):
            fn()
        if time.perf_counter_ns() - start >= 10_000_000:
            break
        batch *= 2
    samples = []
    started = time.perf_counter()
    while time.perf_counter() - started < BUDGET or len(samples) < 5:
        start = time.perf_counter_ns()
        for _ in range(batch):
            fn()
        samples.append((time.perf_counter_ns() - start) / batch)
    samples.sort()
    print(json.dumps({"crate": krate, "case": case, "impl": impl, "ns": samples[len(samples) // 2], "samples": len(samples)}), flush=True)
