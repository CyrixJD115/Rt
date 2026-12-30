//! For an app's `build.rs`:
//!
//! ```no_run
//! fn main() {
//!     rt_build::app();
//! }
//! ```
//! Everything in its `qml` folder goes into the program: QML as bytecode,
//! pictures and fonts as they are, and a shader `wave.frag` as `wave.frag.qsb`.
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
    ask("QT_HOST_LIBEXECS")
}

fn ask(what: &str) -> PathBuf {
    println!("cargo:rerun-if-env-changed=QMAKE");
    let qmake = env::var_os("QMAKE").unwrap_or_else(|| "qmake6".into());
    let out = Command::new(&qmake).args(["-query", what]).output().unwrap_or_else(|e| panic!("{qmake:?}: {e}. Install Qt 6 with its development tools (Arch: qt6-base)"));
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

    /// One file from elsewhere, by its new name: `.file("../art/fox.svg", "art/fox.svg")`.
    pub fn file(self, from: impl Into<PathBuf>, to: &str) -> Self {
        self.folder(from, to)
    }

    pub fn build(self) {
        let (out, tools) = (PathBuf::from(env::var_os("OUT_DIR").expect("run from build.rs")), tools());
        let mut files = vec![];
        for (from, to) in &self.folders {
            if from.is_dir() {
                walk(from, to, &mut files);
            } else {
                println!("cargo:rerun-if-changed={}", from.display());
                files.push((from.clone(), to.clone()));
            }
        }
        live(&self.folders, &out.join("rt"));
        shaders(&mut files, &out);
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

/// The same folders side by side, for a debug build to read while they are
/// written. It is only links.
fn live(folders: &[(PathBuf, String)], to: &Path) {
    let _ = fs::remove_dir_all(to);
    #[cfg(unix)]
    for (from, name) in folders {
        let link = to.join(name);
        fs::create_dir_all(link.parent().expect("a folder")).expect("a place to write");
        let real = fs::canonicalize(from).unwrap_or_else(|e| panic!("{}: {e}", from.display()));
        std::os::unix::fs::symlink(real, link).expect("a place to write");
    }
}

/// Qt draws with `.qsb`. One that is there already is taken as it is, so that
/// only who writes shaders needs the tool for it.
fn shaders(files: &mut Vec<(PathBuf, String)>, out: &Path) {
    let source = |n: &str| [".frag", ".vert"].iter().any(|e| n.ends_with(e));
    let (raw, mut kept): (Vec<_>, Vec<_>) = files.drain(..).partition(|f| source(&f.1));
    for (file, name) in raw {
        let made = format!("{name}.qsb");
        if kept.iter().any(|f| f.1 == made) {
            continue;
        }
        let to = out.join(made.replace('/', "-"));
        let tool = ask("QT_HOST_BINS").join("qsb");
        assert!(tool.is_file(), "{} needs {} (Arch: qt6-shadertools), or a {made} beside it", file.display(), tool.display());
        let mut c = Command::new(tool);
        if name.ends_with(".vert") {
            c.arg("-b"); // Qt Quick draws several at once
        }
        run(c.args(["--glsl", "100 es,120,150,300 es", "--hlsl", "50", "--msl", "12", "-o"]).arg(&to).arg(&file));
        kept.push((to, made));
    }
    *files = kept;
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
