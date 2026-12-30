# Keyed model checks

From the Rt root, run the checks in a Qt Quick window. Add `-- --bench`
for a comparison of full snapshots and incremental edits.

```sh
QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
  cargo run --release --locked --manifest-path tests/model/Cargo.toml -- --bench
```

[Checks.qml](qml/Checks.qml) checks changed roles, signal ranges, delegate
identity through moves, removal of 80 disjoint ranges, and edits during
a role reset. It compares 1,024 deterministic edits against a JS array,
interleaving full snapshots with batches of eight edits.
Two expected diagnostics exercise an ambiguous snapshot and a missing
upsert key. The test verifies recovery on a valid snapshot.

## Measurements

[Main.qml](qml/Main.qml) drives a separate model without delegates. Each
sample measures elapsed time from one Rust handler entry to the next,
including Rust data mutation, serialization, Qt model notifications and the
QML promise continuation. Delegate creation and frame rendering are outside
this measurement.

Both paths seed the same rows, toggle one boolean in the middle 100 times,
then alternate 100 batches each of appending and removing 100 rows at the
tail. The benchmark checks the resulting rows and notification counts.
It reports nearest-rank percentiles and the first sample separately.
The first patch after seeding includes construction of the model's key index.
Moving or deleting rows near the front can require updating many positions.

The table reports **p50 / p95 / p99 times in milliseconds** on Linux
x86-64 with Qt 6.12.1 and offscreen software rendering. One release
process recorded the baseline before adding the API. For the current
framework, each cell shows the median of three release processes'
respective p50, p95 and p99 values. Compare the two current columns
for a matched workload on the same binary.

| Rows | Operation | Baseline snapshot | Current snapshot | Incremental |
|---:|---|---:|---:|---:|
| 5,000 | Edit one field | 3.454 / 3.860 / 4.318 | 3.646 / 5.036 / 5.473 | 0.016 / 0.022 / 0.191 |
| 5,000 | Append 100 | 3.877 / 4.495 / 5.125 | 4.006 / 5.881 / 8.610 | 0.111 / 0.129 / 0.159 |
| 5,000 | Remove 100 | 3.862 / 4.592 / 4.980 | 3.951 / 5.534 / 7.836 | 0.066 / 0.076 / 0.097 |
| 50,000 | Edit one field | 35.430 / 38.477 / 39.103 | 38.738 / 48.493 / 50.946 | 0.017 / 0.027 / 0.464 |
| 50,000 | Append 100 | 41.311 / 45.829 / 50.543 | 43.495 / 56.277 / 60.850 | 0.109 / 0.132 / 0.166 |
| 50,000 | Remove 100 | 41.122 / 47.042 / 61.775 | 44.221 / 56.789 / 60.006 | 0.066 / 0.078 / 0.089 |

The median first patch took **0.191 ms** at 5,000 rows and **2.534 ms**
at 50,000 rows. Each first patch is included in its run's 100 samples.
Snapshot times were higher than the single baseline run. Host load varied,
so these numbers do not establish the size or cause of any snapshot regression.

An early prototype built a `serde_json::Value` tree per edit. In a separate
release serialization test with 100 two-field upserts per batch, that took
21.0 µs per batch versus 2.7 µs writing tuples directly to one JSON buffer.
These are medians of seven trials with 500 batches each. The two paths
produced identical bytes. Rt uses the direct writer. For a scrolling view
with real delegates, see the [GPU measurements](../bench/gpu.md).
