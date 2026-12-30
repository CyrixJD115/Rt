//! Standalone Cargo subcommand. Creating a project does not require Qt.
mod doctor;
#[cfg(target_os = "linux")]
mod package;

use std::{
    env,
    ffi::OsString,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

const HELP: &str = "\
cargo rt new <directory> [--local <Rt checkout>]
    Create a counter app in a new directory. By default, Cargo gets Rt from Git.
cargo rt doctor
    Check the Rust and Qt build tools without installing anything.
cargo rt package <directory> --bin <binary> --id <app.id> --name <title> [--icon <file.svg>] [-p <package>]
    Build a locked release and stage a Linux executable and desktop launcher
    in a new directory. Requires the application's Cargo.lock.";

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1).collect::<Vec<_>>();
    // Cargo passes the subcommand itself as the first argument.
    if args.first().is_some_and(|arg| arg == "rt") {
        args.remove(0);
    }
    if args.is_empty() || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let result = match args.split_first() {
        Some((cmd, [])) if cmd == "--version" || cmd == "-V" => {
            println!("cargo-rt {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some((cmd, [])) if cmd == "doctor" => doctor::check(),
        Some((cmd, args)) if cmd == "new" => new(args),
        #[cfg(target_os = "linux")]
        Some((cmd, args)) if cmd == "package" => package::run(args),
        _ => Err(HELP.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("cargo rt: {error}");
            ExitCode::FAILURE
        }
    }
}

fn new(args: &[OsString]) -> Result<(), String> {
    let (path, local) = match args {
        [path] => (path, None),
        [path, flag, local] | [flag, local, path] if flag == "--local" => (path, Some(local)),
        _ => return Err(HELP.into()),
    };
    if path.as_encoded_bytes().starts_with(b"-") {
        return Err(HELP.into());
    }
    let path = Path::new(path);
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return Err("Use a directory name beginning with a letter, followed by letters, digits, '-' or '_'.".into());
    }
    if matches!(name, "build" | "deps" | "examples" | "incremental")
        || (local.is_some() && matches!(name, "rt" | "rt-build"))
    {
        return Err(format!(
            "Choose another directory name. '{name}' conflicts with Cargo or a local Rt package."
        ));
    }

    let local = local
        .map(fs::canonicalize)
        .transpose()
        .map_err(|e| format!("Cannot locate Rt ({e})"))?;
    if let Some(root) = &local {
        if !(root.join("Cargo.toml").is_file() && root.join("rt-build/Cargo.toml").is_file()) {
            return Err(format!("Expected Rt and rt-build under {}", root.display()));
        }
        if root.to_str().is_none_or(|s| s.contains(char::is_control)) {
            return Err("Use a UTF-8 checkout path without control characters".into());
        }
    }

    create(path, name, local).map_err(|e| format!("Cannot create {} ({e})", path.display()))?;
    println!(
        "Created {}. Run `cargo run` in that directory.",
        path.display()
    );
    Ok(())
}

fn create(dir: &Path, name: &str, local: Option<PathBuf>) -> std::io::Result<()> {
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent)?;
    }
    // Reserve the directory before writing anything. Refuse existing paths,
    // including empty directories and dangling symlinks.
    fs::create_dir(dir)?;
    let (rt, build) = if let Some(root) = local {
        let dir = dir.canonicalize()?;
        let common = dir.ancestors().find(|p| root.starts_with(p)).unwrap();
        let mut relative = PathBuf::new();
        for _ in dir.strip_prefix(common).unwrap().components() {
            relative.push("..");
        }
        let tail = root.strip_prefix(common).unwrap();
        if !tail.as_os_str().is_empty() {
            relative.push(tail);
        }
        let path = relative.to_str().expect("validated checkout path");
        let path = path.replace('\\', "\\\\").replace('"', "\\\"");
        (
            format!("path = \"{path}\""),
            format!("path = \"{path}/rt-build\""),
        )
    } else {
        let git = format!("git = \"{}\"", env!("CARGO_PKG_REPOSITORY"));
        (git.clone(), git)
    };
    let manifest = format!(
        r#"[workspace]

[package]
name = "{name}"
version = "0.1.0"
edition = "2024"

[dependencies]
rt = {{ {rt} }}

[build-dependencies]
rt-build = {{ {build} }}
"#
    );
    let main = include_str!("../templates/main.rs").replace("APP_ID", &name.replace('-', "_"));
    fs::create_dir(dir.join("src"))?;
    fs::create_dir(dir.join("qml"))?;
    for (file, contents) in [
        ("Cargo.toml", manifest.as_str()),
        ("build.rs", "fn main() { rt_build::app(); }\n"),
        ("src/main.rs", &main),
        ("qml/Main.qml", include_str!("../templates/Main.qml")),
        (".gitignore", "/target/\n"),
    ] {
        fs::File::create_new(dir.join(file))?.write_all(contents.as_bytes())?;
    }
    Ok(())
}
