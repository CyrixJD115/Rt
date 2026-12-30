use std::{env, ffi::OsStr, path::Path, process::Command};

fn output(tool: impl AsRef<OsStr>, args: &[&str]) -> Result<String, String> {
    let result = Command::new(tool)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
    if !result.status.success() {
        return Err(format!("{} {}", result.status, text(&result.stderr)));
    }
    Ok(text(&result.stdout))
}

fn version(value: String, minimum: (u32, u32)) -> Result<String, String> {
    let mut numbers = value.trim_start_matches("rustc ").split('.');
    let major = numbers.next().and_then(|s| s.parse().ok());
    let minor = numbers.next().and_then(|s| s.parse().ok());
    if major.zip(minor).is_some_and(|v| v >= minimum) {
        Ok(value)
    } else {
        Err(format!(
            "found {value}, need {}.{} or newer",
            minimum.0, minimum.1
        ))
    }
}

pub fn check() -> Result<(), String> {
    let mut ready = true;
    let mut require = |label: &str, result: Result<String, String>| match result {
        Ok(line) if line.is_empty() => println!("ok    {label}"),
        Ok(line) if line.starts_with(label) => println!("ok    {line}"),
        Ok(line) => println!("ok    {label}  {line}"),
        Err(reason) => {
            ready = false;
            eprintln!("FAIL  {label}  {reason}");
        }
    };
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let cxx = env::var_os("CXX").unwrap_or_else(|| "c++".into());
    let pkg = env::var_os("PKG_CONFIG").unwrap_or_else(|| "pkg-config".into());
    let qmake = env::var_os("QMAKE").unwrap_or_else(|| "qmake6".into());
    require(
        "rustc",
        output(rustc, &["--version"]).and_then(|v| version(v, (1, 90))),
    );
    require(
        "C++20",
        output(cxx, &["-std=c++20", "-x", "c++", "-fsyntax-only", "-"]),
    );
    require(
        "pkg-config Qt6Quick",
        output(pkg, &["--modversion", "Qt6Quick"]).and_then(|v| version(v, (6, 8))),
    );
    let query = |key| output(&qmake, &["-query", key]);
    require(
        "qmake (QMAKE)",
        query("QT_VERSION").and_then(|v| version(v, (6, 8))),
    );
    match query("QT_HOST_LIBEXECS") {
        Ok(path) if !path.is_empty() => {
            for tool in ["moc", "rcc", "qmlcachegen"] {
                require(tool, output(Path::new(&path).join(tool), &["--version"]));
            }
        }
        _ => require("Qt host tools", Err("Check qmake6 or set QMAKE".into())),
    }
    if let Ok(path) = query("QT_HOST_BINS")
        && Path::new(&path).join("qsb").is_file()
    {
        println!("ok    qsb (optional)");
    } else {
        println!("note  Install qsb if you compile custom shaders.");
    }
    if ready {
        Ok(())
    } else {
        Err("One or more required checks failed.".into())
    }
}

#[test]
fn compares_numeric_versions() {
    assert!(version("6.7.3".into(), (6, 8)).is_err());
    assert!(version("6.8.0".into(), (6, 8)).is_ok());
    assert!(version("6.12.1".into(), (6, 8)).is_ok());
    assert!(version("rustc 1.90.0 (abc)".into(), (1, 90)).is_ok());
}
