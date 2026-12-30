//! For an app's `build.rs`:
//!
//! ```no_run
//! rt_build::app();
//! ```
//! Everything in its `qml` folder goes into the program: QML as bytecode,
//! pictures and fonts as they are, and a shader `wave.frag` as `wave.frag.qsb`.
use std::{
    collections::HashSet,
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

fn run(c: &mut Command, source: &Path) {
    let source = source.display();
    let out = c.output().unwrap_or_else(|e| {
        panic!("rt-build: cannot run {:?} for {source}: {e}. Check QMAKE and the Qt development tools", c.get_program())
    });
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        // qsb's GLSL compiler can print a line number without a filename.
        let diagnostics = stderr.replace("ERROR: :", &format!("ERROR: {source}:"));
        panic!("rt-build: {:?} failed for {source} ({})\n{diagnostics}{stdout}", c.get_program(), out.status);
    }
    eprint!("{stderr}{stdout}");
}

/// Where Qt keeps `moc`, `rcc` and `qmlcachegen`.
fn tools() -> PathBuf {
    ask("QT_HOST_LIBEXECS")
}

fn ask(what: &str) -> PathBuf {
    println!("cargo:rerun-if-env-changed=QMAKE");
    let qmake = env::var_os("QMAKE").unwrap_or_else(|| "qmake6".into());
    let out = Command::new(&qmake).args(["-query", what]).output().unwrap_or_else(|e| {
        panic!("rt-build: cannot run {qmake:?}: {e}. Install Qt 6 development tools or set QMAKE to the path of qmake6")
    });
    let dir = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    if !out.status.success() || !dir.is_dir() {
        panic!("rt-build: {qmake:?} -query {what} returned {dir:?} ({}). Check QMAKE and the Qt 6 installation.\n{}",
               out.status, String::from_utf8_lossy(&out.stderr));
    }
    dir
}

/// Qt's own step before C++ is compiled.
pub fn moc(from: &str, to: &Path) {
    run(Command::new(tools().join("moc")).arg(from).arg("-o").arg(to), Path::new(from));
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
    /// finds it: `import "../holo"` for "holo". Use a relative destination
    /// outside other mapped folders, including the app's own `qml`.
    pub fn folder(mut self, from: impl Into<PathBuf>, to: &str) -> Self {
        self.folders.push((from.into(), to.into()));
        self
    }

    /// One file from elsewhere, by its new name: `.file("../art/fox.svg", "art/fox.svg")`.
    pub fn file(self, from: impl Into<PathBuf>, to: &str) -> Self {
        self.folder(from, to)
    }

    pub fn build(self) {
        validate(&self.folders);
        let out = PathBuf::from(env::var_os("OUT_DIR").expect("run from build.rs"));
        let mut files = vec![];
        for (from, to) in &self.folders {
            walk(from, to, &mut files, &mut Vec::new());
        }
        assert!(files.iter().any(|f| f.1 == "qml/Main.qml"), "the window is missing: qml/Main.qml");
        let tools = tools();
        shaders(&mut files, &out, || ask("QT_HOST_BINS").join("qsb"));
        let (mut list, mut units, mut paths) = (String::from("<RCC><qresource prefix=\"/\">\n"), String::new(), vec![]);
        for (file, name) in &files {
            let real = fs::canonicalize(file).unwrap_or_else(|e| panic!("rt-build: {}: {e}", file.display())).display().to_string();
            list += &format!("<file alias=\"{}\">{}</file>\n", escaped(name), escaped(&real));
            if name.ends_with(".qml") || name.ends_with(".js") || name.ends_with(".mjs") {
                let unit = format!("unit{}.cpp", paths.len());
                run(Command::new(tools.join("qmlcachegen")).args(["--only-bytecode", "--resource-path", &format!("/{name}"), "-o"]).arg(out.join(&unit)).arg(file), file);
                units += &format!("#include \"{unit}\"\n");
                paths.push(format!("/{name}"));
            }
        }
        let qrc = out.join("app.qrc");
        fs::write(&qrc, list + "</qresource></RCC>\n").expect("a place to write");
        run(Command::new(tools.join("rcc")).args(["-name", "rt_app", "-o"]).arg(out.join("files.cpp")).arg(&qrc), &qrc);
        run(Command::new(tools.join("qmlcachegen")).arg("-o").arg(out.join("qmlcache_loader.cpp")).args(["--resource-name", "rt_app_code"]).args(&paths), &qrc);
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
        live(&self.folders, &out.join("rt"));
    }
}

fn valid_component(part: &str) -> bool {
    !matches!(part, "" | "." | "..")
        && !part.contains(['\\', ':'])
        && !part.chars().any(char::is_control)
}

// A nested destination would follow an earlier symlink into the source tree.
fn validate(folders: &[(PathBuf, String)]) {
    let mut paths = Vec::new();
    for (from, to) in folders {
        if !to.split('/').all(valid_component) {
            panic!("rt-build: invalid destination {to:?} for {}. Use a relative path such as art/icon.svg", from.display());
        }
        paths.push((Path::new(to), from));
    }
    paths.sort_unstable();
    for pair in paths.windows(2) {
        let ((base, first), (path, second)) = (pair[0], pair[1]);
        if path.starts_with(base) {
            panic!("rt-build: destinations {base:?} ({first:?}) and {path:?} ({second:?}) overlap. Use separate resource paths");
        }
    }
}

/// The same folders side by side, for a debug build to read while they are
/// written. It is only links.
fn live(folders: &[(PathBuf, String)], to: &Path) {
    if let Err(e) = fs::remove_dir_all(to) && e.kind() != io::ErrorKind::NotFound {
        panic!("rt-build: cannot refresh {}: {e}", to.display());
    }
    #[cfg(unix)]
    {
        // Make directories before any links, including on case-insensitive volumes.
        for (_, name) in folders {
            let link = to.join(name);
            let parent = link.parent().expect("a folder");
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("rt-build: cannot create {}: {e}", parent.display()));
        }
        for (from, name) in folders {
            let link = to.join(name);
            let real = fs::canonicalize(from).unwrap_or_else(|e| panic!("{}: {e}", from.display()));
            std::os::unix::fs::symlink(real, &link).unwrap_or_else(|e| panic!("rt-build: cannot link {} to {}: {e}", link.display(), from.display()));
        }
    }
}

/// Qt draws with `.qsb`. One that is there already is taken as it is, so that
/// only who writes shaders needs the tool for it.
fn shaders(files: &mut Vec<(PathBuf, String)>, out: &Path, find_qsb: fn() -> PathBuf) {
    let source = |n: &str| [".frag", ".vert"].iter().any(|e| n.ends_with(e));
    let (raw, mut kept): (Vec<_>, Vec<_>) = files.drain(..).partition(|f| source(&f.1));
    let supplied: HashSet<_> = kept.iter().filter(|f| f.1.ends_with(".qsb")).map(|f| f.1.clone()).collect();
    let mut qsb = None;
    for (index, (file, name)) in raw.into_iter().enumerate() {
        let made = format!("{name}.qsb");
        if supplied.contains(&made) {
            continue;
        }
        // Flattening the alias would collide for a/b-c and a-b/c.
        let to = out.join(format!("shader{index}.qsb"));
        let tool = qsb.get_or_insert_with(find_qsb);
        assert!(tool.is_file(), "{} needs {} (Arch: qt6-shadertools), or a {made} beside it", file.display(), tool.display());
        let mut c = Command::new(tool);
        if name.ends_with(".vert") {
            c.arg("-b"); // Qt Quick draws several at once
        }
        run(c.args(["--glsl", "100 es,120,150,300 es", "--hlsl", "50", "--msl", "12", "-o"]).arg(&to).arg(&file), &file);
        kept.push((to, made));
    }
    *files = kept;
}

fn walk(from: &Path, to: &str, files: &mut Vec<(PathBuf, String)>, parents: &mut Vec<PathBuf>) {
    let fail = |e: io::Error| -> ! { panic!("rt-build: resource {} for {to:?}: {e}", from.display()) };
    let meta = fs::metadata(from).unwrap_or_else(|e| fail(e));
    println!("cargo:rerun-if-changed={}", from.display());
    if meta.is_file() {
        files.push((from.to_owned(), to.to_owned()));
        return;
    }
    assert!(meta.is_dir(), "rt-build: expected a regular file or directory at {}", from.display());
    let dir = fs::canonicalize(from).unwrap_or_else(|e| fail(e));
    assert!(!parents.contains(&dir), "rt-build: directory cycle at {} pointing to {}", from.display(), dir.display());
    parents.push(dir);
    let mut all: Vec<_> = fs::read_dir(from).unwrap_or_else(|e| fail(e)).map(|e| e.unwrap_or_else(|e| fail(e)).path()).collect();
    all.sort();
    for path in all {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_else(|| panic!("rt-build: expected a UTF-8 resource name at {path:?}"));
        if name.starts_with('.') || name.ends_with('~') {
            continue;
        }
        assert!(valid_component(name), "rt-build: invalid resource name at {path:?}");
        walk(&path, &format!("{to}/{name}"), files, parents);
    }
    parents.pop();
}

fn escaped(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests;
