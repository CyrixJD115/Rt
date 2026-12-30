# Qt Quick on a GPU

The optional Linux runner starts a private Gamescope Wayland compositor and
uses Qt's OpenGL backend. The host needs a GPU with a working graphics
driver, Gamescope with headless and Wayland support, Bubblewrap, Python 3,
`wayland-info` and Qt's Wayland plugin. Run as an ordinary user.

```sh
cargo build --locked --release --manifest-path tests/bench/Cargo.toml
bench=tests/bench/target/release/rt-bench
python3 tests/bench/gpu.py "$bench" --hz 60 --repeat 4
python3 tests/bench/gpu.py "$bench" --hz 120 --repeat 4
python3 tests/bench/gpu.py "$bench" --hz 120 --repeat 4 --scroll snapshot
python3 tests/bench/gpu.py "$bench" --hz 120 --repeat 4 --scroll edits
```

Pass the actual binary path when using a different target directory. Each
command runs the [stress suite](README.md) at 100, 1,000 and 10,000 updates/s
and prints JSON. Use the two `--scroll` modes to compare full snapshots and
incremental changes while scrolling a 5,000-row ListView.

A temporary home, Wayland socket and Xwayland sockets keep
the test separate from your desktop. Bubblewrap needs permission to create
user namespaces. Run trusted binaries only.

Check `graphics.renderer` and `graphics.version` in each report. The runner
checks the virtual output's advertised refresh, Qt's animation driver period
and Qt's OpenGL renderer log. It fails on missing or inconsistent evidence
and known software renderers. A GPU on a hybrid system can differ from the
one driving the desktop. To test the log checks alone, run
`python3 -B tests/bench/gpu_test.py`.

**The output is virtual.** Gamescope uses a timer for vblank. Qt Quick
renders on the reported device, and `FrameAnimation` samples callback
intervals. An interval slightly above the budget can reflect scheduling
jitter. These counts cannot tell you how many frames a monitor dropped
or how long a physical click took to reach the screen. The CPU and memory
numbers cover the benchmark processes and exclude the compositor.

## How we measured

The runs below used an Intel Core i5-12450H under Linux x86-64, Qt 6.12.1
and Gamescope 3.17.4 at 1024 × 768. Qt reported `Mesa Intel(R) Graphics
(ADL GT2)` with OpenGL 4.6 and Mesa 26.3.3. Wayland advertised 60 and
120 Hz. Qt reported matching animation periods of 16.67 and 8.33 ms.

Each configuration pooled four fresh release processes. Times are
**p50 / p95 / p99 in milliseconds**. Before and Current ran the standard
stress test around the addition of incremental edits. The earlier harness
didn't count swaps. These two measurements include different instrumentation
and variable host load, so individual differences may be noise.

Snapshots and Edits ran the same binary with a 5,000-row view scrolling
1,600 pixels over two seconds per rate. A fourth producer changed one
row every 50 ms, sending either a full snapshot or a single role patch.
The benchmark checks the delegate, changed rows, notifications and all
acknowledgements. The two modes ran in opposite orders at 60 and 120 Hz.

State, event and synthetic tap times end at the Rust watcher. Swaps
give the range of `Window.frameSwapped` counts per run while the animation
was active, including startup and drain time for the producers. CPU
(one core at 100%) and peak RSS cover the complete suite at all rates.

## Results at 10,000 updates/s

| Hz | Workload | State | Event | CPU | Peak RSS (MiB) |
|---:|---|---:|---:|---:|---:|
| 60 | Before | 0.049 / 1.221 / 3.360 | 0.030 / 1.209 / 3.397 | 36.4% | 161.0 |
| 60 | Current | 0.035 / 0.112 / 0.406 | 0.023 / 0.085 / 0.382 | 30.3% | 161.0 |
| 60 | Snapshots | 0.040 / 2.815 / 5.176 | 0.024 / 2.819 / 5.153 | 41.4% | 165.2 |
| 60 | Edits | 0.036 / 0.272 / 1.208 | 0.023 / 0.264 / 1.241 | 34.1% | 163.9 |
| 120 | Before | 0.040 / 0.180 / 0.874 | 0.025 / 0.150 / 0.814 | 38.4% | 161.3 |
| 120 | Current | 0.037 / 0.223 / 0.955 | 0.024 / 0.196 / 0.905 | 36.9% | 161.6 |
| 120 | Snapshots | 0.047 / 3.528 / 6.795 | 0.028 / 3.513 / 6.881 | 47.5% | 165.8 |
| 120 | Edits | 0.039 / 0.438 / 1.782 | 0.024 / 0.411 / 1.567 | 38.3% | 164.3 |

## Animation and synthetic input

| Hz | Updates/s | Workload | Animation interval | Swaps | Synthetic tap |
|---:|---:|---|---:|---:|---:|
| 60 | 100 | Snapshots | 16.668 / 17.447 / 20.216 | 120 | 0.297 / 0.808 / 1.980 |
| 60 | 100 | Edits | 16.681 / 17.287 / 17.653 | 120 | 0.292 / 0.533 / 0.799 |
| 60 | 1,000 | Snapshots | 16.664 / 17.361 / 20.348 | 121 | 0.229 / 0.548 / 3.743 |
| 60 | 1,000 | Edits | 16.670 / 17.162 / 17.531 | 120–121 | 0.270 / 0.686 / 0.942 |
| 60 | 10,000 | Before | 16.666 / 18.729 / 21.824 | — | 0.154 / 1.151 / 5.190 |
| 60 | 10,000 | Current | 16.666 / 16.938 / 17.319 | 120 | 0.126 / 0.324 / 0.463 |
| 60 | 10,000 | Snapshots | 16.677 / 17.690 / 19.803 | 120–121 | 0.198 / 0.621 / 1.661 |
| 60 | 10,000 | Edits | 16.664 / 17.589 / 18.359 | 120–121 | 0.207 / 0.601 / 0.991 |
| 120 | 100 | Snapshots | 8.338 / 10.700 / 12.491 | 240–241 | 0.269 / 0.600 / 2.875 |
| 120 | 100 | Edits | 8.334 / 8.613 / 8.904 | 240–241 | 0.260 / 0.698 / 1.007 |
| 120 | 1,000 | Snapshots | 8.339 / 10.354 / 13.464 | 240–241 | 0.225 / 0.858 / 7.391 |
| 120 | 1,000 | Edits | 8.332 / 8.737 / 9.323 | 240–242 | 0.223 / 0.569 / 1.008 |
| 120 | 10,000 | Before | 8.336 / 8.680 / 9.366 | — | 0.144 / 0.416 / 1.113 |
| 120 | 10,000 | Current | 8.335 / 8.724 / 9.415 | 240–242 | 0.134 / 0.410 / 0.766 |
| 120 | 10,000 | Snapshots | 8.350 / 12.318 / 15.786 | 238–241 | 0.179 / 0.722 / 4.824 |
| 120 | 10,000 | Edits | 8.334 / 8.875 / 10.374 | 240–242 | 0.218 / 1.109 / 1.863 |

All 32 processes passed the workload checks. The scroll modes show a
clear difference in the longer frame intervals. At 120 Hz and 10,000
updates/s, animation p99 was 15.786 ms for snapshots and 10.374 ms for
edits. Both exceeded the nominal 8.33 ms budget. Tap p99 fell, while
tap p95 rose from 0.722 to 1.109 ms in that case. Taps and row changes
are scheduled every 50 ms and may coincide. With only 160 synthetic taps
per rate and configuration, individual tail observations are sensitive to
scheduling.
