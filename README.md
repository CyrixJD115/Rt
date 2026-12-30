# Rt

Rust apps with QML as their interface, and nothing in between to write: no C++,
no `moc`, no resource files, no bindings to declare. Rt uses the real Qt Quick
engine (6.8 or newer), so everything QML can do is there.

Rt is an alpha: names may still change. It was made for the apps of
[Mirai-Hypr](https://github.com/CyrixJD115/Mirai-Hypr) and works without it.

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
| `.watch("name", \|rt, v\| …)` | `Rt.state.name = v` |
| `.on("save", \|rt, args\| …)` | `Rt.call("save", args).then(r => …, e => …)` |
| `rt.list("files", "path", &rows)` | `model: Rt.lists.files`, with a role for each field |
| `rt.emit("done", data)` | `Connections { target: Rt; function onSaid(name, data) { … } }` |
| `rt.follow([paths])` and `.changed(\|rt, path\| …)` | files that others write: heard of when they change, without looking again and again |
| `.opened(\|rt, words\| …)` | one window for each user; a second start hands over its words and ends |
| `.begin(\|rt\| …)`, `.start(\|rt\| …)` | before there is a window; then, on the thread of the commands |
| `.finish(\|rt\| …)` | after the window closed: save what is not saved yet |
| | `Rt.copy(text)` to the clipboard |

- Values are anything `serde` can turn into JSON and back.
- Commands run one after another on a thread of their own. What they capture
  needs no lock, and the window never waits. `rt` can be cloned into threads.
- `Err("words".into())` and `?` refuse the promise with those words.
- In a list, rows with the same key keep their delegate when others come and go.
  A field cannot be called `id`: QML has that word for itself.
- `.ttf` and `.otf` files in `qml/` are ready to use. `.icon("qml/icon.svg")` is
  the window's icon. The `id` is also the Wayland app id: name the desktop file so.
- `.opened` gets the words after the program's name when it starts, too. The window
  that is open comes to the front.

`build.rs` can do more than `rt_build::app()`:

```rust
rt_build::App::new()
    .folder("../shared", "shared")            // import "../shared" in QML
    .file("../art/holo.frag.qsb", "art/holo.frag.qsb") // qrc:/art/holo.frag.qsb
    .build();
```

A debug build reads these folders as they are written, like `qml/` itself. A shader
`wave.frag` or `wave.vert` in one of them is compiled: use it as
`fragmentShader: "qrc:/qml/wave.frag.qsb"`. That needs `qsb` (Arch: `qt6-shadertools`),
unless a `wave.frag.qsb` is beside it already.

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

    cargo build --workspace && python3 tests/window.py target/debug/rt-notes

On Arch: `sudo pacman -Syu --needed rust gcc pkgconf qt6-base qt6-declarative`,
and `qt6-shadertools` for shaders of your own (the example has one).

GPL-3.0-or-later.
