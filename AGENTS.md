# Working on Rt

Rt lets a Rust app have a QML interface without C++ of its own. Keep it that way:
an app should need only `Cargo.toml`, one line of `build.rs`, Rust and QML.

- `src/app.rs` is what apps use. `src/rt.cpp` is the only C++. `src/bridge.rs`
  passes owned text (JSON) between them. `rt-build` packs the QML.
- Qt's objects live on Qt's thread only. Other threads go through `post`.
- Nothing of Mirai belongs in here: no themes, no paths, no names.
- Before sharing: `cargo build --workspace`, `cargo build --release --workspace`,
  then `python3 tests/window.py` with both programs. A new ability gets a line in
  that test, in `examples/notes` when it fits, and in the README's table.
