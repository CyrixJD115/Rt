# Stage a Linux application

From the [generated counter](../README.md#start-a-project) directory, run the
following after the first `cargo run` has created `Cargo.lock`.

```sh
cargo rt package stage --bin my-counter --id org.example.my_counter --name Counter
./stage/bin/my-counter
```

Keep the application's lock file in version control. Packaging runs
`cargo build --release --locked` and reads Cargo's executable path, including
custom target directories. In a workspace, select the package with `-p NAME`.
Use a fresh destination under an existing directory. Rt refuses existing
files, directories and symlinks. If staging fails partway through a copy,
discard the incomplete output.

The result is a directory you can move or pass to a distribution packager.

```text
stage/
  bin/my-counter
  share/applications/org.example.my_counter.desktop
  share/icons/hicolor/scalable/apps/org.example.my_counter.svg   (optional)
```

* Match `--id` to the first argument of `rt::App::new` so the desktop can
  associate the launcher with the window. Use a dotted ID. The executable
  name and each ID component start with an ASCII letter or underscore and
  can also contain digits and hyphens.
* Add `--icon qml/icon.svg` to copy an existing SVG into the icon theme.
  Set the window icon in Rust with `.icon("qml/icon.svg")` if desired.
* The launcher uses `Exec=my-counter`. Install the tree under a prefix whose
  `bin` directory is on the desktop session's `PATH` and whose `share`
  directory the desktop searches for applications and icons, such as
  `/usr` through a distribution package. Packaging never installs files
  or changes the user's desktop.

## Runtime requirements

Build for the destination architecture and a compatible Linux and Qt ABI.
The target needs compatible Qt 6 libraries (Rt requires 6.8 or newer), a
platform plugin for the session, Qt Quick and every QML module and plugin
the app uses. Test on the oldest system and Qt version you intend to support.
The tree does not bundle these dependencies. Extra files opened from disk by
your own code need separate handling.

`rt_build::app()` embeds the app's QML and resources. Keep debug assertions
disabled for the Rt library in release builds. The packager checks this to
avoid loading development files. Rt's [packaging test](../tests/package.py)
builds a generated app offline, moves its prefix, removes its sources and
drives the counter with the offscreen Qt software backend.
