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

#[cfg(target_os = "linux")]
mod packaging {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::{PermissionsExt, symlink};

    const APP: [&str; 6] = [
        "--bin",
        "demo",
        "--id",
        "org.example.Demo",
        "--name",
        "My \\ Demo",
    ];

    fn cargo(dir: &Path) -> Command {
        // Make Cargo report a non-default output path. An empty PATH keeps
        // these tests independent of Rust, Qt and any user installation.
        let fake = dir.join("fake-cargo");
        let script = r#"#!/bin/sh
printf '%s\n' "$@" > args
printf '%s\n' "$MESSAGES"
exit "$STATUS"
"#;
        fs::write(&fake, script).unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        let mut cmd = cli();
        cmd.current_dir(dir)
            .env("CARGO", fake)
            .env("STATUS", "0")
            .arg("package");
        cmd
    }

    fn reject(cmd: &mut Command) {
        assert!(!cmd.output().unwrap().status.success(), "accepted {cmd:?}");
    }

    #[test]
    fn reads_the_release_artifact_and_stages_a_relative_launcher() {
        in_scratch("package", |dir| {
            let actual = dir.join("actual executable");
            fs::write(&actual, "executable").unwrap();
            let rt = json!({
                "reason": "compiler-artifact", "target": {"kind": ["lib"], "name": "rt"},
                "profile": {"debug_assertions": false}
            });
            let exe = json!({
                "reason": "compiler-artifact", "target": {"kind": ["bin"], "name": "demo"},
                "profile": {"test": false}, "executable": actual
            });
            let messages = format!("{rt}\n{exe}");
            let mut cmd = cargo(dir);
            cmd.arg("prefix").args(APP).args(["-p", "demo-package"]);
            for (status, report) in [
                ("1", messages.clone()),
                ("0", "invalid Cargo message".into()),
                ("0", rt.to_string()),
                ("0", exe.to_string()),
                ("0", format!("{messages}\n{exe}")),
                (
                    "0",
                    messages.replace("\"debug_assertions\":false", "\"debug_assertions\":true"),
                ),
                ("0", messages.replace("\"test\":false", "\"test\":true")),
            ] {
                reject(cmd.env("STATUS", status).env("MESSAGES", report));
                assert!(!dir.join("prefix").exists());
            }
            let out = cmd
                .env("STATUS", "0")
                .env("MESSAGES", messages)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let args = fs::read_to_string(dir.join("args")).unwrap();
            assert_eq!(
                args,
                "build\n--locked\n--release\n--message-format=json-render-diagnostics\n--bin\ndemo\n-p\ndemo-package\n"
            );
            let exe = dir.join("prefix/bin/demo");
            assert_eq!(fs::read_to_string(&exe).unwrap(), "executable");
            assert_eq!(exe.metadata().unwrap().permissions().mode() & 0o777, 0o755);
            let desktop = dir.join("prefix/share/applications/org.example.Demo.desktop");
            assert_eq!(
                fs::read_to_string(desktop).unwrap(),
                "[Desktop Entry]\nType=Application\nName=My \\\\ Demo\nExec=demo\nTerminal=false\n"
            );
        });
    }

    #[test]
    fn rejects_unsafe_launchers_and_existing_destinations_before_building() {
        in_scratch("package-invalid", |dir| {
            fs::create_dir(dir.join("saved")).unwrap();
            fs::write(dir.join("saved/data"), "saved").unwrap();
            symlink("saved", dir.join("alias")).unwrap();
            symlink("missing", dir.join("dangling")).unwrap();
            for path in ["saved", "alias", "dangling", "saved/data", "missing/out"] {
                reject(cargo(dir).arg(path).args(APP));
            }
            for (index, value) in [
                (1, "../demo"),
                (1, "a %U"),
                (1, "a;id"),
                (1, "--help-me"),
                (3, "../Demo"),
                (3, "org..Demo"),
                (3, "org.2Demo"),
                (5, "title\nExec=changed"),
                (5, "\r"),
                (5, " "),
            ] {
                let mut args = APP;
                args[index] = value;
                reject(cargo(dir).arg("out").args(args));
            }
            for extra in [
                &["--id", "org.other.ID"][..],
                &["--icon"],
                &["--icon", "missing.svg"],
                &["-p", "--release"],
            ] {
                reject(cargo(dir).arg("out").args(APP).args(extra));
            }
            assert!(!dir.join("args").exists());
            assert!(!dir.join("out").exists());
            assert_eq!(fs::read_to_string(dir.join("saved/data")).unwrap(), "saved");
        });
    }
}
