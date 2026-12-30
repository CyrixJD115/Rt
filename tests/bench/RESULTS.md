# Rt benchmark comparison

## Initial bridge and list changes

Each pair shows the original `170f3e6` build → the updated implementation.
Four fresh release processes per build ran the [same suite](README.md) on
an Intel Core i5-12450H with Linux x86-64, Rust 1.99.0 and Qt 6.12.1.
All windows used **offscreen software rendering**. The runner used
`--repeat 4 --stress` on both builds and `--baseline` on the original.

### Round trips

Durations include the operation, Qt delivery, the QML continuation and the next
Rust call. Startup measures Rust main through QML's first command. Lists use
full snapshots with a numeric key and a boolean field. Repeater checks run
separately. The numbers exclude drawing a large list of delegates. Tail values
are omitted for workloads with fewer than 100 samples per build.

| Workload | Samples | p50 ms | p95 ms | p99 ms |
|---|---:|---:|---:|---:|
| Startup | 4 | 77.12 → 78.25 | — | — |
| Command | 4000 | 0.035 → 0.011 | 0.083 → 0.032 | 0.148 → 0.074 |
| Command with state write | 4000 | 0.048 → 0.019 | 0.127 → 0.033 | 0.233 → 0.118 |
| Command with event | 4000 | 0.039 → 0.013 | 0.092 → 0.018 | 0.157 → 0.035 |
| Insert 100 at the front of 1,000 | 200 | 8.17 → 0.838 | 9.27 → 1.25 | 10.57 → 1.51 |
| Remove those 100 | 200 | 1.86 → 0.798 | 2.52 → 1.23 | 2.71 → 1.53 |
| One edit in 5,000 | 124 | 8.46 → 3.65 | 10.65 → 4.75 | 12.39 → 5.12 |
| One edit in 5,001 | 124 | 7.08 → 3.59 | 8.60 → 4.41 | 10.81 → 4.80 |
| Reverse 1,000 | 44 | 34.03 → 0.793 | — | — |
| Reverse 5,000 | 20 | 797.17 → 4.05 | — | — |
| Reverse 5,001 | 44 | 6.75 → 4.08 | — | — |

Insertion throughput was 12,049 → 111,700 rows/s.
Removal throughput was 51,786 → 114,931 rows/s.
The original implementation reset the model on each of the 124 edits
and 44 reversals at 5,001 rows. The updated model
reported 0 resets during the timed operations. It also passed the checks
for duplicate key recovery, individual role notifications, removed fields
and type changes within nested data. Large fragmented
reorders use layout notifications and may recreate Qt Quick delegates.

### Sustained updates

Three producers sent state and event updates for two seconds per rate in each
process. Rates are combined targets. Taps are extra synthetic clicks through Qt,
20 per second. These durations end at the Rust watcher.

| Workload | Samples | p50 ms | p95 ms | p99 ms |
|---|---:|---:|---:|---:|
| State at 100/s | 268 | 0.145 → 0.153 | 0.220 → 0.216 | 0.274 → 0.294 |
| Event at 100/s | 532 | 0.128 → 0.127 | 0.196 → 0.214 | 0.234 → 0.283 |
| Tap at 100/s | 160 | 0.189 → 0.195 | 0.277 → 0.271 | 0.367 → 0.301 |
| State at 1,000/s | 2668 | 0.094 → 0.074 | 0.183 → 0.169 | 0.237 → 0.228 |
| Event at 1,000/s | 5332 | 0.069 → 0.050 | 0.142 → 0.127 | 0.189 → 0.173 |
| Tap at 1,000/s | 160 | 0.150 → 0.128 | 0.238 → 0.251 | 0.304 → 0.279 |
| State at 10,000/s | 26668 | 0.029 → 0.029 | 0.074 → 0.071 | 0.127 → 0.123 |
| Event at 10,000/s | 53332 | 0.020 → 0.020 | 0.052 → 0.052 | 0.091 → 0.100 |
| Tap at 10,000/s | 160 | 0.096 → 0.100 | 0.177 → 0.213 | 0.313 → 0.337 |

### Animation and resources

Qt Quick animation callbacks ran about every 16 ms. This setup cannot measure
physical display drops, GPU performance or 120 Hz input latency. Counts below
show how often the callback interval exceeded a nominal frame budget.

| Rate | p50 ms | p95 ms | p99 ms | Over 16.67 ms | Over 8.33 ms |
|---|---:|---:|---:|---:|---:|
| 100/s | 16.00 → 16.01 | 16.18 → 16.17 | 16.28 → 16.28 | 0/496 → 1/496 | 496/496 → 496/496 |
| 1,000/s | 15.99 → 16.00 | 16.11 → 16.13 | 16.19 → 16.20 | 0/492 → 0/492 | 492/492 → 492/492 |
| 10,000/s | 16.00 → 16.00 | 16.06 → 16.05 | 16.15 → 16.10 | 0/492 → 1/492 | 492/492 → 492/492 |

Across the four runs the total elapsed time was 47.43 → 26.53 s,
peak child RSS was 92.1 → 85.8 MiB, and mean CPU use
was 57.4% → 22.4% of one core. CPU use is for the whole suite.
The original build spent more time processing reversals, so the workload mix
over time differs. Compare results on the same machine and renderer. Scheduling
noise can move individual tail percentiles.

## Background tasks and developer tooling

The [concurrency test](../concurrency/qml/Main.qml) submits two 200 ms
waits, then pings the ordered worker. Time starts in Rust just before
returning a first ping to QML and ends inside the Rust handlers. Medians
below come from 12 release processes per build on the same machine and
offscreen software renderer. The earlier build already had two workers.
Only the shared timing phase ran on both versions.

| Median ms | Before this stage | With progress and cancellation changes |
|---|---:|---:|
| Both waits complete, ordered | 400.677 | 400.562 |
| Both waits complete, background | 200.146 | 200.138 |
| Ping behind ordered waits | 400.698 | 400.579 |
| Ping during background waits | 0.063 | 0.031 |

These timings confirm the background waits still overlap. Small differences
between builds are within scheduling noise. The test checks worker overlap
and cancellation directly without a timing threshold.

In the new progress test, two workers each reported 4,096 snapshots per
run. Across the 12 runs, Qt delivered 12,081 progress signals for 98,304
reports. All 24 streams delivered their final snapshot before the result.
The number of intermediate signals depends on how fast Qt drains its queue.
Each report still incurs Rust serialization.

### Checking the cost of progress on ordinary messages

The first two comparisons at 10,000 updates/s showed slower state p99
with progress support enabled (0.145 → 0.309 ms and 0.174 → 0.719 ms).
The initial implementation copied the Qt string and byte-array handles
into each queued callback. The final version moves them into the callback.

To check for run-order effects, we ran `run.py --stress` once per build in
each of the six possible orders, using the same release settings and software
renderer. **Before** is the snapshot from the start of this stage, **Copy**
is the initial progress implementation and **Move** is the final build.
Cells show the median of the six per-process p50 / p95 / p99 values in ms.
A single number is the median p50 for tests with fewer than 100 samples per
process.

| Workload | Before | Copy | Move |
|---|---:|---:|---:|
| Startup | 80.712 | 79.170 | 79.499 |
| Command | 0.011 / 0.021 / 0.063 | 0.012 / 0.017 / 0.052 | 0.012 / 0.019 / 0.055 |
| State | 0.020 / 0.053 / 0.113 | 0.019 / 0.032 / 0.092 | 0.019 / 0.034 / 0.092 |
| Event | 0.013 / 0.024 / 0.052 | 0.014 / 0.024 / 0.066 | 0.014 / 0.023 / 0.045 |
| Reverse 5,000 rows | 4.207 | 4.260 | 4.262 |
| Insert 100 rows | 0.846 | 0.852 | 0.859 |
| Remove 100 rows | 0.811 | 0.818 | 0.822 |
| State at 100/s | 0.155 | 0.162 | 0.160 |
| Event at 100/s | 0.135 / 0.227 / 0.273 | 0.135 / 0.218 / 0.251 | 0.139 / 0.224 / 0.284 |
| State at 1,000/s | 0.103 / 0.214 / 0.325 | 0.091 / 0.188 / 0.256 | 0.090 / 0.194 / 0.275 |
| Event at 1,000/s | 0.073 / 0.161 / 0.215 | 0.065 / 0.151 / 0.215 | 0.069 / 0.142 / 0.205 |
| State at 10,000/s | 0.033 / 0.114 / 0.433 | 0.030 / 0.081 / 0.189 | 0.030 / 0.078 / 0.168 |
| Event at 10,000/s | 0.022 / 0.083 / 0.395 | 0.020 / 0.061 / 0.167 | 0.020 / 0.056 / 0.136 |
| Tap at 10,000/s | 0.110 | 0.105 | 0.098 |
| Frame interval at 10,000/s | 16.000 / 16.078 / 16.250 | 16.002 / 16.059 / 16.240 | 16.002 / 16.056 / 16.098 |

All 18 runs passed without unexpected model resets. Median CPU use was
24.5%, 23.5% and 23.4% of one core. Median peak RSS was 85.65, 85.90
and 85.75 MiB. At 10,000/s, 3, 3 and 1 of 738 animation intervals
exceeded 16.67 ms. No physical display was measured.

Tail latency varied substantially. At 10,000/s state p99 ranged from
0.129–1.003 ms before, 0.109–1.222 ms with copies and 0.103–0.529 ms
with moves. The interleaved runs did not reproduce a consistent regression
or establish a causal speedup. The final code avoids the extra shared
handle copies and keeps the same message ordering.
