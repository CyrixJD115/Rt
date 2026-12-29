//! For an app's `build.rs`:
//!
//! ```no_run
//! fn main() {
//!     rt_build::app();
//! }
//! ```
//! Everything in its `qml` folder goes into the program: QML as bytecode,
//! pictures, fonts and shaders as they are.
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn run(c: &mut Command) {
    assert!(c.status().unwrap_or_else(|e| panic!("{c:?}: {e}")).success(), "{c:?}");
}

/// Where Qt keeps `moc`, `rcc` and `qmlcachegen`.
fn tools() -> PathBuf {
    println!("cargo:rerun-if-env-changed=QMAKE");
    let qmake = env::var_os("QMAKE").unwrap_or_else(|| "qmake6".into());
    let out = Command::new(&qmake).args(["-query", "QT_HOST_LIBEXECS"]).output().unwrap_or_else(|e| panic!("{qmake:?}: {e}. Install Qt 6 with its development tools (Arch: qt6-base)"));
    PathBuf::from(String::from_utf8(out.stdout).expect("a path").trim())
}

/// Qt's own step before C++ is compiled.
pub fn moc(from: &str, to: &Path) {
    run(Command::new(tools().join("moc")).arg(from).arg("-o").arg(to));
}

/// `qml/` of this app.
pub fn app() {
    App::new().build();
}

pub struct App {
    folders: Vec<(PathBuf, String)>,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self { folders: vec![("qml".into(), "qml".into())] }
    }

    /// One more folder, shared with another app perhaps. `to` is where QML
    /// finds it: `import "../holo"` for "holo".
    pub fn folder(mut self, from: impl Into<PathBuf>, to: &str) -> Self {
        self.folders.push((from.into(), to.into()));
        self
    }

    pub fn build(self) {
        let (out, tools) = (PathBuf::from(env::var_os("OUT_DIR").expect("run from build.rs")), tools());
        let mut files = vec![];
        for (from, to) in &self.folders {
            walk(from, to, &mut files);
        }
        assert!(files.iter().any(|f| f.1 == "qml/Main.qml"), "the window is missing: qml/Main.qml");
        let (mut list, mut units, mut paths) = (String::from("<RCC><qresource prefix=\"/\">\n"), String::new(), vec![]);
        for (file, name) in &files {
            let real = fs::canonicalize(file).expect("a file").display().to_string();
            list += &format!("<file alias=\"{}\">{}</file>\n", escaped(name), escaped(&real));
            if name.ends_with(".qml") || name.ends_with(".js") || name.ends_with(".mjs") {
                let unit = format!("unit{}.cpp", paths.len());
                run(Command::new(tools.join("qmlcachegen")).args(["--only-bytecode", "--resource-path", &format!("/{name}"), "-o"]).arg(out.join(&unit)).arg(file));
                units += &format!("#include \"{unit}\"\n");
                paths.push(format!("/{name}"));
            }
        }
        fs::write(out.join("app.qrc"), list + "</qresource></RCC>\n").expect("a place to write");
        run(Command::new(tools.join("rcc")).args(["-name", "rt_app", "-o"]).arg(out.join("files.cpp")).arg(out.join("app.qrc")));
        run(Command::new(tools.join("qmlcachegen")).arg("-o").arg(out.join("qmlcache_loader.cpp")).args(["--resource-name", "rt_app_code"]).args(&paths));
        // Named by the program, or the linker would leave it all out.
        units += "#include \"qmlcache_loader.cpp\"\nstatic void load() { Q_INIT_RESOURCE(rt_app); Q_INIT_RESOURCE(rt_app_code); }\nextern \"C\" void rt_app_resources() { load(); }\n";
        fs::write(out.join("units.cpp"), units).expect("a place to write");
        cc::Build::new()
            .cpp(true)
            .std("c++20")
            .flag_if_supported("-fPIC")
            .include(&out)
            .includes(pkg_config::Config::new().atleast_version("6.8").probe("Qt6Quick").expect("install Qt 6.8 or newer with Quick (Arch: qt6-declarative)").include_paths)
            .file(out.join("units.cpp"))
            .file(out.join("files.cpp"))
            .compile("rt_app");
    }
}

fn walk(from: &Path, to: &str, files: &mut Vec<(PathBuf, String)>) {
    println!("cargo:rerun-if-changed={}", from.display());
    let mut all: Vec<_> = fs::read_dir(from).unwrap_or_else(|e| panic!("{}: {e}", from.display())).map(|e| e.expect("a file").path()).collect();
    all.sort();
    for path in all {
        let name = path.file_name().and_then(|n| n.to_str()).expect("a plain name").to_owned();
        if name.starts_with('.') || name.ends_with('~') {
            continue;
        }
        if path.is_dir() {
            walk(&path, &format!("{to}/{name}"), files);
        } else {
            println!("cargo:rerun-if-changed={}", path.display());
            files.push((path, format!("{to}/{name}")));
        }
    }
}

fn escaped(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}
