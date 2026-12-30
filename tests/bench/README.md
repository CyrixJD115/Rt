# Rt window benchmarks

Run from the Rt root. This small, separate workspace uses the public API and Qt Quick.
See the [measured baseline and updated results](RESULTS.md) for the workloads
and limitations of an offscreen run.

```sh
cargo build --release --locked --manifest-path tests/bench/Cargo.toml
python3 tests/bench/run.py tests/bench/target/release/rt-bench
python3 tests/bench/run.py tests/bench/target/release/rt-bench --repeat 5 --stress
python3 tests/bench/run.py tests/bench/target/release/rt-bench --stress --scroll snapshot
python3 tests/bench/run.py tests/bench/target/release/rt-bench --stress --scroll edits
```

Pass the actual executable path if you use a different Cargo target directory.
The runner prints JSON and fails on incorrect results, including dropped acknowledgements,
unexpected resets, lost delegates on small moves, and invalid role notifications.
For comparisons, copy this directory to the same location in an earlier Rt checkout.
Build with `--no-default-features` on revisions without `edit_list`. These builds
can run `--scroll snapshot`. Use `--baseline` to report failed checks. Crashes,
timeouts and invalid reports still fail. Use the same Qt version, build settings, workload
and renderer on both revisions.

## Reading the results

Each run starts a fresh process. Durations use Rust's monotonic clock unless noted.
The runner pools samples and reports nearest-rank p50, plus p95 and p99 at 100 samples
or more. CPU use is total child CPU time divided by wall time, with one core at 100%.
Peak RSS is the largest child high-water mark, or null when a previous child
already reached that mark. Both cover the entire run, including
startup and reporting.

- `ready` measures entry to Rust main through the first Rust command from QML
  component completion. The first frame may arrive later.
- `command` times one Rust handler entry to the next through a QML promise continuation.
  `state` includes a bound scalar update. `event` includes a signal and its listener.
- List timings use the same round trip, submitting full keyed snapshots without view
  delegates. `edit` toggles one field. `reverse` reverses every row. `insert_100` and
  `remove_100` alternate adding and removing 100 rows at the front of a 1,000-row list.
  A separate small model checks a live Repeater outside these timings.
- `--stress` adds two seconds each at 100, 1,000 and 10,000 **total** updates per second
  targeted by three threads. One sends state, two send events. The suffixed `state`
  and `event` results measure sending through QML reception and back to a Rust watcher.
  An additional 20 synthetic clicks per second measure time from a Rust event through
  Qt mouse dispatch to a Rust watcher (`tap`). This excludes physical input devices.
  Animation intervals come from Qt Quick's FrameAnimation. Budget counts compare those
  intervals to 16.67 and 8.33 ms. They do not measure physical display drops.
- `--scroll` animates a 5,000-row ListView at 800 pixels/s during each stress
  period. A fourth producer changes one boolean near the middle of the visible
  area every 50 ms. Both modes apply the same 40 changes, using a full list
  or a patch. The runner checks visible delegates, changed rows and signal
  counts. `frame_swaps_per_run` counts Qt window `frameSwapped` signals
  received during each period. Compositors can combine or skip presentations.

The [keyed model suite](../model/README.md) measures the model alone.
For hardware rendering with virtual 60 and 120 Hz outputs see the
[GPU instructions and measurements](gpu.md).

By default Qt runs offscreen with software rendering (graphics API 1). Use `--display`
to inherit the display and backend, then record the actual GPU, driver and display rate
alongside the results. An API number alone cannot identify hardware acceleration.

## Background workers

```sh
QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
  cargo run --locked --release --manifest-path tests/concurrency/Cargo.toml
```

This separate window times pairs of ordered and independent waits and counts
progress signals. It checks cancellation, superseded replies, queue saturation
and recovery, and shutdown with both workers busy. An intentional panic tests
that the promise rejects and the worker remains available. Look for
`concurrency checks passed` and a zero exit code.
