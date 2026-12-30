use std::{fs, path::Path, process::Command};

fn in_scratch(name: &str, test: impl FnOnce(&Path)) {
    let path =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    test(&path);
    fs::remove_dir_all(path).unwrap();
}

fn cli() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cargo-rt"));
    cmd.arg("rt").env("PATH", "").env("QMAKE", "missing-qmake6");
    cmd
}

#[test]
fn creates_a_standalone_project_without_downloads() {
    in_scratch("git", |dir| {
        let app = dir.join("parent with spaces/counter-demo");
        let out = cli().arg("new").arg(&app).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let read = |file: &str| fs::read_to_string(app.join(file)).unwrap();
        let manifest = read("Cargo.toml");
        assert!(manifest.contains("[workspace]"));
        assert_eq!(manifest.matches(env!("CARGO_PKG_REPOSITORY")).count(), 2);
        assert_eq!(read("build.rs").trim(), "fn main() { rt_build::app(); }");
        assert!(read("src/main.rs").contains("org.example.counter_demo"));
        assert!(read("qml/Main.qml").contains("Rt.state.count"));
    });
}

#[test]
fn local_paths_are_relative_and_escaped_for_toml() {
    in_scratch("local", |dir| {
        let rt = dir.join("Rt \"copy\"");
        fs::create_dir_all(rt.join("rt-build")).unwrap();
        fs::write(rt.join("Cargo.toml"), "").unwrap();
        fs::write(rt.join("rt-build/Cargo.toml"), "").unwrap();
        let out = cli()
            .current_dir(dir)
            .args(["new", "--local"])
            .arg(rt)
            .arg("demo")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let manifest = fs::read_to_string(dir.join("demo/Cargo.toml")).unwrap();
        assert!(manifest.contains(r#"path = "../Rt \"copy\"""#));
        assert!(manifest.contains(r#"path = "../Rt \"copy\"/rt-build""#));
    });
}

#[test]
fn refuses_existing_directories_links_and_bad_arguments() {
    in_scratch("safe", |dir| {
        fs::create_dir(dir.join("saved")).unwrap();
        fs::write(dir.join("saved/Cargo.toml"), "keep me").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("saved", dir.join("alias")).unwrap();
        for args in [
            &["saved"][..],
            #[cfg(unix)]
            &["alias"],
            &["bad name"],
            &["build"],
            &["demo", "--local", "saved"],
            &["demo", "--local"],
        ] {
            let out = cli()
                .current_dir(dir)
                .arg("new")
                .args(args)
                .output()
                .unwrap();
            assert!(!out.status.success());
        }
        assert_eq!(
            fs::read_to_string(dir.join("saved/Cargo.toml")).unwrap(),
            "keep me"
        );
        assert!(!dir.join("saved/src").exists());
        assert!(!dir.join("demo").exists());
        assert!(!dir.join("bad name").exists());
        assert!(!dir.join("build").exists());
    });
}

#[test]
fn doctor_reports_multiple_missing_tools_in_one_run() {
    let out = cli().arg("doctor").env_remove("RUSTC").output().unwrap();
    assert!(!out.status.success());
    let errors = String::from_utf8(out.stderr).unwrap();
    assert!(errors.contains("rustc"));
    assert!(errors.contains("QMAKE"));
}
