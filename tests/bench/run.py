#!/usr/bin/env python3
"""Run fresh Rt windows, pool samples, and fail on correctness regressions."""
import argparse
import collections
import json
import math
import os
import resource
import subprocess
import sys
import time

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("program", help="release rt-bench executable")
parser.add_argument("--repeat", type=int, default=1, help="number of processes")
parser.add_argument("--stress", action="store_true", help="add multi-producer workloads")
parser.add_argument("--scroll", choices=("snapshot", "edits"), help="scroll and update a ListView during stress")
parser.add_argument("--display", action="store_true", help="use the current display and backend")
parser.add_argument("--baseline", action="store_true", help="report regressions without failing on older Rt")
args = parser.parse_args()
if args.repeat < 1:
    parser.error("--repeat must be positive")
if args.scroll and not args.stress:
    parser.error("--scroll requires --stress")

env = {k: v for k, v in os.environ.items() if not k.startswith("RT_")}
if args.stress:
    env["RT_SCRIPT"] = "0"  # Provide the test hand for synthetic taps.
if not args.display:
    env.update(QT_QPA_PLATFORM="offscreen", QT_QUICK_BACKEND="software")
samples = collections.defaultdict(list)
resets = collections.Counter()
swaps = collections.defaultdict(list)
failures = set()
wall = 0
before = resource.getrusage(resource.RUSAGE_CHILDREN)
command = [args.program] + (["--stress"] if args.stress else [])
if args.scroll:
    command.append("--scroll=" + args.scroll)
for _ in range(args.repeat):
    started = time.monotonic()
    run = subprocess.run(command,
                         stdout=subprocess.PIPE, env=env, timeout=90, check=True)
    wall += time.monotonic() - started
    result = json.loads(run.stdout)
    if args.scroll and result.get("scroll") != args.scroll:
        sys.exit("The benchmark did not run the requested scrolling workload")
    for key, values in result["samples"].items():
        if key == "splice_1000":
            samples["insert_100"].extend(values[::2])
            samples["remove_100"].extend(values[1::2])
        else:
            samples[key].extend(values)
    resets.update(result["resets"])
    for rate, count in result.get("swaps", {}).items():
        swaps[rate].append(count)
    failures.update(result["failures"])


def summary(key, ns):
    # Nearest rank. Do not present a small sample's maximum as a tail estimate.
    ns.sort()
    stats = {"n": len(ns)}
    for p in (50, 95, 99):
        if len(ns) >= (1 if p == 50 else 100):
            stats[f"p{p}_ms"] = round(ns[math.ceil(len(ns) * p / 100) - 1] / 1e6, 5)
    if key in ("insert_100", "remove_100"):
        stats["rows_per_s"] = round(len(ns) * 100 * 1e9 / sum(ns))
    if key.startswith("animation_"):
        for hz in (60, 120):
            stats[f"over_{hz}hz_budget"] = sum(t * hz > 1e9 for t in ns)
    return stats


usage = resource.getrusage(resource.RUSAGE_CHILDREN)
cpu = usage.ru_utime + usage.ru_stime - before.ru_utime - before.ru_stime
print(json.dumps({
    "runs": args.repeat, "offscreen_forced": not args.display,
    "scroll": args.scroll,
    "frame_swaps_per_run": dict(swaps),
    "graphics_api": result["graphicsApi"],
    "wall_s": round(wall, 3), "cpu_percent": round(100 * cpu / wall, 1),
    "peak_rss_mib": round(usage.ru_maxrss / (1024 ** 2 if sys.platform == "darwin" else 1024), 1)
                    if usage.ru_maxrss > before.ru_maxrss else None,
    "timings": {k: summary(k, v) for k, v in samples.items()},
    "resets": dict(resets), "failures": sorted(failures)
}, indent=2))
if failures and not args.baseline:
    sys.exit(1)
