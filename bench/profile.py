"""summarise a `samply record --save-only --unstable-presymbolicate` profile in the terminal: the
functions with the most samples, by self time and by total time.

    samply record --save-only --unstable-presymbolicate -o /tmp/p.json.gz <bench binary> <case>
    python3 bench/profile.py /tmp/p.json.gz [rows] [--busy]

`--busy` drops samples of threads parked in the kernel (a server's idle workers), so the
percentages describe the cpu work only. frames of the runtime's plumbing that every stack shares
are left out of the total time list.
"""

import bisect
import gzip
import json
import sys
from collections import Counter

path = sys.argv[1]
args = [a for a in sys.argv[2:] if not a.startswith("--")]
rows = int(args[0]) if args else 25
busy = "--busy" in sys.argv
IDLE = ("__psynch_cvwait", "kevent", "__select", "__semwait_signal", "mach_msg", "__psynch_mutexwait", "__workq_kernreturn", "__recvfrom", "__sendto", "writev", "read", "__read_nocancel", "poll")
profile = json.load(gzip.open(path) if path.endswith(".gz") else open(path))
syms = json.load(open(path.removesuffix(".gz") + ".syms.json"))
strings = syms["string_table"]
tables = {}
for lib in syms["data"]:
    table = sorted(lib["symbol_table"], key=lambda e: e["rva"])
    tables[lib["debug_id"].replace("-", "").upper()] = ([e["rva"] for e in table], table)


def symbol(debug_id: str, address: int) -> str:
    starts, table = tables.get(debug_id, ([], []))
    i = bisect.bisect_right(starts, address) - 1
    if i >= 0 and address < table[i]["rva"] + table[i]["size"]:
        return strings[table[i]["symbol"]]
    return f"0x{address:x}"


self_time, total_time, count = Counter(), Counter(), 0
for thread in profile["threads"]:
    frames, funcs, stacks = thread["frameTable"], thread["funcTable"], thread["stackTable"]
    resources = thread["resourceTable"]
    names = []
    for f in range(frames["length"]):
        resource = funcs["resource"][frames["func"][f]]
        lib = profile["libs"][resources["lib"][resource]] if resource is not None and resource >= 0 else None
        debug_id = lib["breakpadId"][:32].upper() if lib else ""
        names.append(symbol(debug_id, frames["address"][f]))
    for stack in thread["samples"]["stack"]:
        if stack is None:
            continue
        if busy and names[stacks["frame"][stack]] in IDLE:
            continue
        count += 1
        seen = set()
        leaf = True
        while stack is not None:
            name = names[stacks["frame"][stack]]
            if leaf:
                self_time[name] += 1
                leaf = False
            if name not in seen:
                total_time[name] += 1
                seen.add(name)
            stack = stacks["prefix"][stack]

short = lambda n: (n[:117] + "...") if len(n) > 120 else n
print(f"{count} samples\n\nself time")
for name, n in self_time.most_common(rows):
    print(f"{100 * n / count:5.1f}%  {short(name)}")
print("\ntotal time")
plumbing = ("thread_start", "_pthread_start", "__rust_begin_short_backtrace", "spawn_unchecked", "lang_start", "tokio::runtime", "std::thread::local", "<core::future::", "FnOnce", "main", "start")
listed = [(name, n) for name, n in total_time.most_common() if not (busy and any(p in name for p in plumbing))]
for name, n in listed[:rows]:
    print(f"{100 * n / count:5.1f}%  {short(name)}")
