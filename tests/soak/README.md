# Sustained window test

Run on Linux with procfs mounted. This command uses the software renderer.
The default run lasts one minute. Increase the duration to exercise a long
session. Use an external timeout to catch a blocked Qt event loop too.

```sh
cargo build --locked --release --manifest-path tests/soak/Cargo.toml
QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
    timeout 7260 "${CARGO_TARGET_DIR:-tests/soak/target}/release/rt-soak" --seconds 7200
```

An animated list scrolls during the test. Each timer tick starts up to
eight rounds. Each round checks a QML write and Rust watcher, an ordered
command, a state batch, a keyed edit, an event, progress, a superseded
background request and its replacement. Only one round can be outstanding.
The test requires a frame swap, matching final state in the finish hook
and a successful exit. A missing reply trips a 15-second QML watchdog.

Standard output contains JSON lines. Compare the resident set after warmup
with later samples, and check the high-water mark, thread count and open
descriptors. File counts include the directory descriptor used for the
measurement. All memory values are in KiB. Samples are five seconds apart.
Allocator caching, the scene graph and system pressure affect RSS, so there
is no fixed memory threshold. Frame swaps here show that rendering took
place. Use the [display benchmarks](../bench/gpu.md) to assess frame timing.

## Local sample

A 600-second Linux x86-64 release run during alpha hardening used Rust
1.99.0, Qt 6.12.1 and the offscreen software backend. It completed 202,561
rounds and observed 63,117 frame swaps. All 121 samples had six threads
and 14 descriptors. At 60 seconds RSS was 84,812 KiB. The last sample was
75,532 KiB. The run exited successfully including the finish check.

Other builds ran on the same machine. Treat this as a correctness and
resource observation. It cannot establish a leak bound, display cadence
or throughput on an idle system.
