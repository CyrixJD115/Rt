# Rt

Rust apps with QML as their interface, and nothing in between to write: no C++,
no `moc`, no resource files, no bindings to declare. Rt uses the real Qt Quick
engine (6.8 or newer), so everything QML can do is there.

Rt is an alpha. Review the [changes](CHANGELOG.md) before upgrading,
pin both Git dependencies to the same revision and commit your app's
`Cargo.lock`. See the [Linux checks](docs/ci.md) for the Qt and Rust matrix.

Try the examples with Rust 1.90 or newer and Qt Quick 6.8 or newer on Linux.
Rt uses Unix sockets and symlinks. The build needs a C++20 compiler, `pkg-config`,
Qt development tools and `qmake6` (or set `QMAKE`). Notes also needs `qsb`.

```sh
cargo run --locked -p rt-notes
cargo run --locked -p rt-search                 # 100,000 sample lines
cargo run --locked -p rt-search -- README.md    # your own UTF-8 file
cargo run --locked -p rt-dashboard             # live CPU and memory, Space to pause
cargo run --locked -p rt-workbench             # Logbook, 12,000 sample entries
cargo run --locked -p rt-workbench -- app.log  # follow a local log
```

## Start a project

From the Rt checkout, install the optional Cargo command and create a counter.

```sh
cargo install --locked --path cargo-rt
cargo rt doctor
cargo rt new ../my-counter --local .
cd ../my-counter
cargo run
```

Click **Add one** or press Space, then edit `qml/Main.qml` while it runs.
`--local` takes the path to an Rt checkout. Without it, the generated
manifest uses the Git repository. The generator refuses existing directories.
`doctor` reports missing build tools without installing anything.

| Cargo command | What it does |
| --- | --- |
| `cargo rt doctor` | Checks the compiler, Qt tools and Qt Quick development files |
| `cargo rt new my-counter` | Creates the Rust and QML starter |
| `cargo rt package stage --bin my-counter --id org.example.my_counter --name Counter` | Builds with the app's lock file and stages a Linux executable and launcher |

Run the last command from the generated project after its first build.
The [packaging guide](docs/packaging.md) covers icons, workspace selection
and the Qt libraries and plugins required on the destination machine.

## An app

`Cargo.toml`

```toml
[dependencies]
rt = { git = "https://github.com/CyrixJD115/Rt" }

[build-dependencies]
rt-build = { git = "https://github.com/CyrixJD115/Rt" }
```

`build.rs`

```rust
fn main() {
    rt_build::app(); // everything in qml/ goes into the program
}
```

`src/main.rs`

```rust
fn main() -> std::process::ExitCode {
    rt::App::new("org.example.Counter", "Counter")
        .state("count", 0)
        .on("add", |rt, by: i64| {
            rt.set("count", rt.get::<i64>("count")? + by);
            Ok(())
        })
        .run(rt::qml!())
}
```

`qml/Main.qml`

```qml
import QtQuick
import Rt

Window {
    width: 300; height: 200; visible: true
    Text { anchors.centerIn: parent; text: Rt.state.count }
    TapHandler { onTapped: Rt.call("add", 1) }
}
```

`cargo run`, then change `Main.qml` and save it: the window follows. A mistake is
printed and the window that worked stays. A release build has the QML inside, as
bytecode, and reads nothing from the folder.

## The two sides

| Rust | QML |
| --- | --- |
| `rt.set("name", value)` | `Rt.state.name`: whatever is bound to it changes |
| `rt.batch(\|b\| { b.set("x", 1); b.set("y", 2); })` | One delivery updates `Rt.state.x`, then `Rt.state.y` |
| `.watch("name", \|rt, v\| …)` | `Rt.state.name = v` |
| `.on("save", \|rt, args\| …)` | `Rt.call("save", args).then(r => …, e => …)` |
| `.background("search", \|task, query: String\| …)` | `const pending = Rt.call("search", query)` |
| Same handler, replace its previous request | `const pending = Rt.latest("search", query, "box")` |
| `task.progress(data)` | `Connections { target: Rt; function onProgress(request, data) { … } }` |
| `task.is_cancelled()` or `task.wait_cancelled(duration)` | `Rt.cancel(pending)` |
| `.background_limits(4, 16)` | Up to four active and 16 waiting background calls |
| `rt.list("files", "path", &rows)` | `model: Rt.lists.files`, with a role for each field |
| `rt.edit_list("files", \|rows\| rows.remove(path))` | The same model notifies views about the removed row |
| `rt.emit("done", data)` | `Connections { target: Rt; function onSaid(name, data) { … } }` |
| `rt.follow([paths])` and `.changed(\|rt, path\| …)` | files that others write: heard of when they change, without looking again and again |
| `.opened(\|rt, words\| …)` | one window for each user; a second start hands over its words and ends |
| `.begin(\|rt\| …)`, `.start(\|rt\| …)` | before there is a window; then, on the thread of the commands |
| `.finish(\|rt\| …)` | after the window closed: save what is not saved yet |
| | `Rt.copy(text)` to the clipboard |

- Values are anything `serde` can turn into JSON and back.
- Commands registered with `.on` run in order on one worker. You can capture
  mutable data directly and clone `rt` into other threads.
- `Err("words".into())` and `?` refuse the promise with those words.
- Use a stable, unique, nonempty key for each row. Keys are compared as strings.
  Local moves preserve delegates and edits notify only changed roles. Large,
  fragmented changes can recreate delegates and leave selection at the old
  row number. Keep important selection state by key. Missing or duplicate
  keys and new roles can reset the model. QML reserves the name `id`.
- `.ttf` and `.otf` files in `qml/` are ready to use. `.icon("qml/icon.svg")` is
  the window's icon. The `id` is also the Wayland app id: name the desktop file so.
- Create one `App` per process and call `run` once on the main thread. A second
  call returns failure. QML can create additional windows.
- `.opened` receives the initial arguments and later launches through a local
  socket in the user's private `XDG_RUNTIME_DIR`. Without that directory each
  launch runs independently. A connected sender exits with failure if the
  receiver doesn't confirm delivery. Replaying it could open files twice.

## Keyed lists

Use `rt.list` for the first snapshot, a new filter, or a bulk reorder.
When only a few rows change, send just those changes. For example, given a
`jobs` model keyed by `number`, the following edits share one delivery.

```rust
rt.edit_list("jobs", |rows| {
    rows.patch(42, rt::json!({"done": true}));
    rows.upsert(rt::json!({"number": 43, "done": false}));
    rows.move_before(43, 42);
    rows.move_to_end(42);
    rows.remove(17);
});
```

`patch` replaces the supplied fields and ignores the key field. `upsert`
replaces the entire row or appends a new one. Missing targets are ignored.
Keep the underlying Rust data current if you later send another snapshot.
An undeclared model or a snapshot with invalid keys needs a valid `list`
call before edits can apply.

Qt builds a key index on the first edit after the order changes. Later
field edits use a hash lookup. Moving rows and removing from the front can
still shift many positions. Views can observe intermediate changes. Adjacent
appends and removals can share notifications. Use a stable set of fields to
avoid resets when Qt needs new roles.

[Logbook](examples/workbench) uses snapshots for search and severity filters,
then edits for incoming lines and bookmarks. Press Ctrl+F to search, Ctrl+D
to bookmark and Ctrl+C to copy a line. It accepts UTF-8 files up to 8 MiB
and shows the last 20,000 lines. Bookmarks last for the session and clear
when the file is replaced.

## State and background tasks

`rt.set` skips equal values. Rust sees changes immediately and Qt applies them
on its own thread. A newer QML edit wins over an older queued update to that
field. Watchers run only for QML writes.

`rt.batch` collects changes until the closure returns. Rust commits them
together. Qt receives one message and updates the fields in first-use order,
using each field's last value. Bindings can run between fields. Use a single
object as state when a binding needs all its fields at once. See [Notes](examples/notes/src/main.rs).

Use `.background` for independent work such as [searching a file](examples/search/src/main.rs).
Results can arrive out of order. Keep ordered mutations in `.on`. By default
all background handlers share two workers and 32 waiting slots. Set both
positive limits with `.background_limits(workers, queued)`. No pool starts
until you register a background handler. A full queue rejects a call immediately.
Rt allows 4,096 outstanding calls altogether.

`Rt.latest(name, args, key)` rejects an older pending `latest` request with
`cancelled`, even if Rust has already queued its response. Only the same
command and key are affected. The key defaults to the empty string. Give
independent search boxes different keys. Ordinary `Rt.call` requests are
independent, and `latest` refuses ordered commands.

```qml
property var pending: null
property int scanned: 0
Connections {
    target: Rt
    function onProgress(request, lines) {
        if (request === pending) scanned = lines
    }
}
function search(query) {
    const request = Rt.latest("search", query)
    pending = request
    scanned = 0
    request.then(result => {
        if (pending === request) console.log(result)
    }, error => {
        if (pending === request) console.warn(error.message)
    })
}
```

`task.progress(value)` sends a snapshot with the original promise. A newer
snapshot can replace one waiting for Qt. Send small values at useful intervals.
The final snapshot precedes the reply. Use `task.id()` for per-run Rust logs.
The [dashboard](examples/dashboard) runs two samplers on Linux's `/proc` and
occupies both default workers while live.

Pass the original promise to `Rt.cancel`. Success returns `true`, rejects the
promise with `cancelled` and removes queued work. Running tasks should check
`task.is_cancelled()` between chunks. `task.wait_cancelled(duration)` wakes on
cancellation or shutdown and returns `true`, or `false` on timeout. Use timeouts
for blocking I/O. Cancellation can't undo side effects or interrupt a system
call. Ordered commands and completed work return `false` from `Rt.cancel`.
Check the request identity in handlers as above because a settled promise's
callback may still be waiting.

On close, Rt requests background cancellation, drains submitted ordered
commands and runs `.finish`. Cleanup and worker shutdown share a five-second
timeout. Submit final edits before closing the window. A callback still
waiting for a promise may never run after close.

## Resources

`build.rs` can do more than `rt_build::app()`:

```rust
rt_build::App::new()
    .folder("../shared", "shared")            // import "../shared" in QML
    .file("../art/holo.frag.qsb", "art/holo.frag.qsb") // qrc:/art/holo.frag.qsb
    .build();
```

Use separate relative destinations outside `qml/`. Overlapping mappings and
directory cycles are rejected before creating debug links. Qt compiler failures
include the source path and any line number reported by the tool.

A debug build reads these folders as they are written, like `qml/` itself. A shader
`wave.frag` or `wave.vert` in one of them is compiled: use it as
`fragmentShader: "qrc:/qml/wave.frag.qsb"`. That needs `qsb` (Arch: `qt6-shadertools`),
unless a `wave.frag.qsb` is beside it already.

Debug reload keeps the last working window if an edit fails to compile or
replaces the window with a different root type. On Qt 6.8 and 6.9, reloads
use a temporary link to the source tree to refresh imported components.
Diagnostics may include that temporary path. Release builds load embedded QML.

## Tests without a screen

    RT_SHOT=shot.png RT_SCRIPT='Rt.call("add", 1)' QT_QPA_PLATFORM=offscreen ./counter

runs the line of script in the window, saves a picture and ends. `RT_WAIT` is how
many milliseconds that takes. Several lines run one after another, `RT_STEP`
milliseconds apart (400). They have a `hand` that does what a person would:

| | |
| --- | --- |
| `hand.tap(what, x, y, button)` | `what` is an item or its `objectName`; without a point, its middle |
| `hand.over(what)`, `hand.drag(what, dx, dy)`, `hand.wheel(what, notches)` | |
| `hand.type("words")`, `hand.key("Ctrl+Z")` | to whatever has the focus |
| `hand.shot("file.png")`, `hand.find("name")` | a picture in between; the item |

With `QT_QUICK_BACKEND=software` it needs no graphics card, and draws no shaders.
A test never joins a window that is open. `tests/window.py` tests Rt itself this
way, with the app in `examples/notes`:

    cargo test --locked --workspace
    cargo build --locked --workspace
    python3 tests/window.py target/debug/rt-notes
    cargo build --locked --release --workspace
    python3 tests/window.py target/release/rt-notes
    python3 examples/search/smoke.py target/release/rt-search
    python3 examples/dashboard/smoke.py target/release/rt-dashboard
    python3 examples/workbench/smoke.py target/release/rt-workbench
    QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software cargo run --release --locked --manifest-path tests/concurrency/Cargo.toml
    QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software cargo run --release --locked --manifest-path tests/model/Cargo.toml

Debug tests with `RT_SCRIPT` or `RT_SHOT` can set `RT_TEST_ROOT` to a private
folder containing `qml/Main.qml`. The reload checks edit a temporary copy there.
Release ignores this setting. The [concurrency suite](tests/concurrency)
intentionally triggers a caught panic and checks that both workers still run.
The [benchmark suite](tests/bench/README.md) measures
command, state, event, list and synthetic input latency in real Qt windows.
See the [model comparison](tests/model/README.md) for full snapshots and
keyed edits, and the [GPU runs](tests/bench/gpu.md) for scrolling workloads.
Run `bash tests/ci.sh --full` for the [complete offscreen suite](docs/ci.md).
The [sustained window test](tests/soak) also supports long runs with memory,
thread and descriptor samples.

On Arch: `sudo pacman -Syu --needed rust gcc pkgconf qt6-base qt6-declarative`,
and `qt6-shadertools` for shaders of your own (the example has one).

GPL-3.0-or-later.
