# Rt changes

## Unreleased alpha

### Building apps

* Start with `cargo rt new`, check the toolchain with `cargo rt doctor`, and
  stage an application with [`cargo rt package`](docs/packaging.md). Linux
  packages use the target machine's Qt runtime. Keep both Rt Git dependencies
  at the same revision and commit the application lock file.
* The counter, [Notes](examples/notes), [search](examples/search),
  [dashboard](examples/dashboard) and [Logbook](examples/workbench) show
  increasing amounts of state and background work.
* Debug reload preserves the previous window on errors. On Qt 6.8 and 6.9
  edits to imported components also take effect while that window is live.
  Resource mapping detects overlapping destinations and directory cycles.

### Runtime

* `Handle::batch` groups state changes and skips unchanged values. New QML
  edits take priority over older queued writes. Bindings may run between
  fields. Keep mutually dependent fields in one value if necessary.
* `Handle::edit_list` patches, inserts, removes and moves keyed rows.
  Existing `list` snapshots continue to work. Keep stable keys and preserve
  selection by key across large reorders and resets.
* Ordered commands retain their original API. For independent commands use
  `App::background`, with bounded concurrency, progress, cancellation and
  latest-request handling. See the [execution rules](README.md#state-and-background-tasks).
* Rt stops accepting work on shutdown. It requests background cancellation,
  drains ordered commands and calls finish hooks. Applications must still
  bound blocking operations. Cleanup has a shared five-second timeout.

### Compatibility

* Linux, Rust 1.90+, a C++20 compiler and Qt Quick 6.8+ are required. The
  [test matrix](docs/ci.md) lists the exact SDKs. Application code needs
  no C++ or generated declarations.
* Configure one `App` and call `run` once on the main thread. Additional
  calls fail. Use QML windows for multiple views.
* Use unique command names. A duplicate registration is a setup error.
  Handle rejected promises, including queue saturation and cancellation.
* Single-instance apps keep their lock through final saves. The listener
  rejects malformed messages and closing an app releases its socket. If a
  connected second launch receives no confirmation it exits with failure
  to avoid repeating the request.
* See [release checks](docs/release.md) for validation and remaining limits.
