#!/usr/bin/env bash
# Run the same offscreen tests on a developer machine and a hosted runner.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# -gt 1 || ( $# -eq 1 && $1 != --full ) ]]; then
    echo "Usage: bash tests/ci.sh [--full]" >&2
    exit 2
fi

# Share builds across the standalone fixture workspaces, isolate app data.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/rt-ci.XXXXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
export XDG_RUNTIME_DIR="$scratch" XDG_CONFIG_HOME="$scratch/config"
export XDG_CACHE_HOME="$scratch/cache" XDG_DATA_HOME="$scratch/data" XDG_STATE_HOME="$scratch/state"
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software
unset RT_SCRIPT RT_SHOT RT_WAIT RT_STEP RT_TEST_ROOT
ulimit -c 0

rustc --version
"${QMAKE:-qmake6}" -query QT_VERSION
pkg-config --modversion Qt6Quick
cargo test --locked --workspace
cargo build --locked --workspace
cargo build --locked --workspace --release

release="$CARGO_TARGET_DIR/release"
"$release/cargo-rt" rt doctor
for profile in debug release; do
    python3 -Bu tests/window.py "$CARGO_TARGET_DIR/$profile/rt-notes"
done
for example in search dashboard workbench; do
    python3 -Bu "examples/$example/smoke.py" "$release/rt-$example"
done
cargo run --locked --release --manifest-path tests/concurrency/Cargo.toml -- --check-instance
cargo run --locked --release --manifest-path tests/model/Cargo.toml

if [[ ${1:-} == --full ]]; then
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo clippy --locked --release --manifest-path tests/soak/Cargo.toml -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps
    python3 -Bu tests/package.py "$release/cargo-rt"
    python3 -B tests/bench/gpu_test.py
    cargo build --locked --release --manifest-path tests/bench/Cargo.toml
    python3 -Bu tests/bench/run.py "$release/rt-bench" --stress --scroll edits
    cargo run --locked --release --manifest-path tests/soak/Cargo.toml -- --seconds 10
fi
