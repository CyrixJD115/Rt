# Preparing an Rt alpha

Rt is distributed as a Git checkout. A source archive includes the library,
build helper, Cargo command, examples, tests and license. A staged application
uses a different layout described in [packaging](packaging.md).

## API review

Keep the Rust and QML names in the [API table](../README.md#the-two-sides)
in sync with the examples and doctests. Review changes to call ordering,
watcher delivery, model keys, cancellation and shutdown against the
[changelog](../CHANGELOG.md). Treat those behaviors as part of the API.
Keep C++ and the wire format private.

The workspace package version is 0.1.0. This alone does not identify a
released build. Pin the same Git revision for `rt` and `rt-build`, or use
`cargo rt new my-counter --local .` from an extracted checkout. Run
`cargo install --locked --path cargo-rt` from the same checkout for the CLI.
Before changing package versions, update the workspace and standalone
fixture lock files and check a downstream application with its lock file.
Path dependencies resolve the local checkout regardless of its revision.

## Verification

1. Start from clean source. Run the [Qt matrix](ci.md) with separate target
   directories. Check the SDK paths reported by the loader as well as the
   build tools. Run `bash tests/ci.sh --full` on the newest SDK.
2. Run the [sustained window test](../tests/soak) for an extended session.
   Review warmed memory, thread and descriptor counts. Check for errors
   during shutdown. Repeat [measurements](../tests/bench) on an idle host
   before making performance claims.
3. For rendering changes, collect [GPU results](../tests/bench/gpu.md).
   Record the graphics driver, compositor, display mode and whether the
   output is physical or virtual. Check interaction on a target desktop.
4. Build a [starter package](packaging.md) and exercise it without sources
   on the oldest intended target. Verify imports, fonts, icons, launcher
   activation, file handoff and close. Test a real consuming application
   separately. Use a clean build environment for binaries you distribute.
5. Review `git status --short`, `git diff --check`, the license and changelog.
   Archive the tested commit and rebuild from the unpacked tree. Record the
   commit, archive checksum, tools and results alongside each candidate.

```sh
name="rt-$(git rev-parse --short HEAD)"
git archive --format=tar.gz --prefix="$name/" -o "../$name.tar.gz" HEAD
sha256sum "../$name.tar.gz"
```

## Remaining limits

The ordered worker serializes application mutations. Slow commands delay
other ordered commands. Move independent work to the bounded background
pool and budget I/O timeouts. The Qt event queue can grow if producers
continuously outpace rendering. Batch related state and prefer incremental
list edits. Cancellation is cooperative.

Single-instance delivery assumes a private, writable runtime directory
and a path short enough for a Unix socket. Connected transfers have
deadlines. The initial Linux socket connection can still block when the
listener's accept backlog is full. Acknowledgement means the ordered worker
has accepted the request. Application work can still be in progress.
