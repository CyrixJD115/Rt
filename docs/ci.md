# Linux checks

Install the [build prerequisites](../README.md), including `qsb` for
Notes, plus Bash and Python 3.9 or newer. From the checkout, run either
command.

```sh
bash tests/ci.sh
bash tests/ci.sh --full
```

Both run the locked workspace tests and builds, `cargo rt doctor`, the
debug and release Notes window suites, all three release smoke tests and
the concurrency and model fixtures. The concurrency test checks
single-instance cleanup and deliberately panics in a handler to test
recovery. The script uses private XDG directories and shares
`CARGO_TARGET_DIR` across the builds.

`--full` adds Clippy, rustdoc, a relocated starter app, the GPU report
parser tests, the scrolling benchmark and a ten-second soak test.
Install `desktop-file-utils` to validate the generated desktop entry too.
The windows run offscreen with Qt Quick's software renderer. The benchmark
checks correctness without latency thresholds. For display measurements,
see the [GPU procedure](../tests/bench/gpu.md).

## Qt matrix

The [workflow](../.github/workflows/ci.yml) runs on pushes, pull requests
and manual dispatches on Ubuntu 24.04 x86-64.

| Qt SDK | Rust | Checks |
| --- | --- | --- |
| 6.8.3 | 1.90.0 | Standard |
| 6.9.3, 6.10.3, 6.11.3 | stable | Standard |
| 6.12.1 | stable | Full |

To reproduce one job with a Qt SDK installed by
[aqtinstall](https://aqtinstall.readthedocs.io/en/stable/cli.html), use
the same archives and Shader Tools module as the workflow. Point both
the build tools and the loader at that SDK. Use a separate Cargo target
directory for each Qt version to keep the generated QML and C++ apart.

```sh
prefix="$HOME/Qt/6.8.3/gcc_64"
export QMAKE="$prefix/bin/qmake6" PKG_CONFIG_PATH="$prefix/lib/pkgconfig"
export LD_LIBRARY_PATH="$prefix/lib" QT_PLUGIN_PATH="$prefix/plugins" QML_IMPORT_PATH="$prefix/qml"
RUSTUP_TOOLCHAIN=1.90.0 CARGO_TARGET_DIR="$PWD/target/qt-6.8.3" bash tests/ci.sh
```

Use an installed rustup toolchain for the last command. The workflow
verifies the versions reported by `qmake6` and `pkg-config Qt6Quick`
before building, then checks that the loader finds Qt Quick in the SDK.
