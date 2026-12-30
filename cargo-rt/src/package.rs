//! Build one Rt app and stage a Linux installation prefix without installing it.
use std::{
    env,
    ffi::OsString,
    fs::{self, File, Permissions},
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(super) fn run(args: &[OsString]) -> Result<(), String> {
    let Some((dest, options)) = args.split_first() else {
        return Err(super::HELP.into());
    };
    if dest.is_empty() || dest.as_encoded_bytes().starts_with(b"-") {
        return Err(super::HELP.into());
    }
    let dest = Path::new(dest);
    let (mut bin, mut id, mut name, mut package, mut icon) = (None, None, None, None, None);
    for pair in options.chunks(2) {
        let [flag, value] = pair else {
            return Err(super::HELP.into());
        };
        if value.is_empty() || value.as_encoded_bytes().starts_with(b"-") {
            return Err(super::HELP.into());
        }
        let text = || value.to_str().ok_or("Use UTF-8 for desktop entry fields");
        match flag.to_str() {
            Some("--bin") if bin.is_none() => bin = Some(text()?),
            Some("--id") if id.is_none() => id = Some(text()?),
            Some("--name") if name.is_none() => name = Some(text()?),
            Some("-p") if package.is_none() => package = Some(value),
            Some("--icon") if icon.is_none() => icon = Some(Path::new(value)),
            _ => return Err(super::HELP.into()),
        }
    }
    let (Some(bin), Some(id), Some(name)) = (bin, id, name) else {
        return Err(super::HELP.into());
    };
    // bin is also an unquoted Exec token. Keep both names safe as path
    // components and exclude desktop-entry field codes, escapes and spaces.
    if !identifier(bin) || bin.len() > 255 {
        return Err("Use a simple executable name such as counter-demo".into());
    }
    if !id.contains('.') || !id.split('.').all(identifier) || id.len() > 247 {
        return Err("Use a desktop application ID such as org.example.counter_demo".into());
    }
    if name.trim() != name || name.contains(char::is_control) {
        return Err("Use a single-line title without surrounding spaces".into());
    }
    match dest.symlink_metadata() {
        Ok(_) => return Err(format!("{} already exists", dest.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Cannot inspect {} ({e})", dest.display())),
    }
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
        && !parent.is_dir()
    {
        return Err(format!("Missing parent directory {}", parent.display()));
    }
    let mut launcher = format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec={bin}\nTerminal=false\n",
        name.replace('\\', "\\\\")
    );
    let icon = if let Some(path) = icon {
        if path.extension().is_none_or(|ext| ext != "svg") || !path.is_file() {
            return Err("Use an existing .svg file for --icon".into());
        }
        launcher.push_str(&format!("Icon={id}\n"));
        Some(File::open(path).map_err(|e| format!("Cannot read {} ({e})", path.display()))?)
    } else {
        None
    };

    let exe = build(bin, package)?;
    let exe = File::open(&exe).map_err(|e| format!("Cannot open {} ({e})", exe.display()))?;
    stage(dest, bin, exe, id, launcher, icon)
        .map_err(|e| format!("Cannot stage {} ({e})", dest.display()))?;
    println!(
        "Staged {} for use with the system Qt runtime.",
        dest.display()
    );
    Ok(())
}

fn identifier(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

fn build(bin: &str, package: Option<&OsString>) -> Result<PathBuf, String> {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.args([
        "build",
        "--locked",
        "--release",
        "--message-format=json-render-diagnostics",
        "--bin",
        bin,
    ]);
    if let Some(package) = package {
        cargo.arg("-p").arg(package);
    }
    let output = cargo
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("Cannot run Cargo ({e})"))?;
    if !output.status.success() {
        return Err(format!("Release build failed ({})", output.status));
    }

    // Cargo knows the target directory, any target triple and workspace
    // selection. Never guess the path or fall back to an old binary.
    let mut executable = None;
    let mut rt = false;
    for line in output
        .stdout
        .split(|&b| b == b'\n')
        .filter(|s| !s.is_empty())
    {
        let msg: serde_json::Value =
            serde_json::from_slice(line).map_err(|e| format!("Invalid Cargo output ({e})"))?;
        if msg["reason"] != "compiler-artifact" {
            continue;
        }
        let target = &msg["target"];
        if target["kind"][0] == "lib" && target["name"] == "rt" {
            if msg["profile"]["debug_assertions"] != false {
                return Err(
                    "Disable debug assertions for Rt to prevent loading development QML".into(),
                );
            }
            rt = true;
        }
        if target["kind"][0] == "bin" && target["name"] == bin && msg["profile"]["test"] == false {
            if executable.is_some() {
                return Err(format!(
                    "Multiple executables named {bin}. Specify one package with -p"
                ));
            }
            executable = msg["executable"].as_str().map(PathBuf::from);
        }
    }
    if !rt {
        return Err("Cargo did not report an Rt library for this build".into());
    }
    executable.ok_or_else(|| format!("Cargo did not report an executable named {bin}"))
}

fn stage(
    dest: &Path,
    bin: &str,
    mut exe: File,
    id: &str,
    launcher: String,
    icon: Option<File>,
) -> io::Result<()> {
    // Reserve the prefix atomically even if another process created it during
    // the build. Never merge, overwrite, or remove a caller's existing files.
    fs::create_dir(dest)?;
    fs::create_dir(dest.join("bin"))?;
    let mut program = File::create_new(dest.join("bin").join(bin))?;
    io::copy(&mut exe, &mut program)?;
    program.set_permissions(Permissions::from_mode(0o755))?;

    if let Some(mut icon) = icon {
        let icons = dest.join("share/icons/hicolor/scalable/apps");
        fs::create_dir_all(&icons)?;
        let mut file = File::create_new(icons.join(format!("{id}.svg")))?;
        io::copy(&mut icon, &mut file)?;
        file.set_permissions(Permissions::from_mode(0o644))?;
    }
    let applications = dest.join("share/applications");
    fs::create_dir_all(&applications)?;
    let mut file = File::create_new(applications.join(format!("{id}.desktop")))?;
    file.write_all(launcher.as_bytes())?;
    file.set_permissions(Permissions::from_mode(0o644))
}
