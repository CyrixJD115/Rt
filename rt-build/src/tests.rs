use super::*;
use std::panic::catch_unwind;

#[test]
fn destinations_are_relative_and_disjoint() {
    let app = App::new()
        .folder("shared", "qml-extra")
        .file("icon.svg", "art/icon.svg")
        .file("logo.svg", "art/logo.svg");
    validate(&app.folders);
    for path in [
        "",
        "/absolute",
        "../sibling",
        "art/../x",
        "a//b",
        "a/.",
        "a/",
        "a\nb",
        r"C:\other",
        "qml",
        "qml/extra",
        "art",
        "art/icon.svg",
    ] {
        let mut folders = app.folders.clone();
        folders.push(("extra".into(), path.into()));
        assert!(catch_unwind(|| validate(&folders)).is_err(), "{path:?}");
    }
}

#[test]
fn supplied_shader_needs_no_compiler() {
    let supplied = (
        PathBuf::from("prebuilt.qsb"),
        String::from("qml/wave.frag.qsb"),
    );
    let mut files = vec![
        ("wave.frag".into(), "qml/wave.frag".into()),
        supplied.clone(),
    ];
    shaders(&mut files, Path::new("unused"), || {
        panic!("unexpected qsb lookup")
    });
    assert_eq!(files, [supplied]);
}

#[cfg(unix)]
#[test]
fn shader_aliases_with_dashes_have_distinct_outputs() {
    let mut files = vec![
        ("first.frag".into(), "a/b-c.frag".into()),
        ("second.frag".into(), "a-b/c.frag".into()),
    ];
    // A stand-in for qsb. Only the paths are relevant here.
    shaders(&mut files, Path::new("out"), || {
        env::split_paths(&env::var_os("PATH").unwrap())
            .map(|p| p.join("true"))
            .find(|p| p.is_file())
            .unwrap()
    });
    assert_eq!(files[0].1, "a/b-c.frag.qsb");
    assert_eq!(files[1].1, "a-b/c.frag.qsb");
    assert_ne!(files[0].0, files[1].0);
}

#[cfg(unix)]
#[test]
#[should_panic(expected = "ERROR: qml/Broken.frag:3: syntax error")]
fn compiler_errors_identify_the_source_line() {
    run(
        Command::new("sh").args(["-c", "echo 'ERROR: :3: syntax error' >&2; exit 1"]),
        Path::new("qml/Broken.frag"),
    );
}

#[cfg(unix)]
#[test]
fn shared_directories_are_sorted_and_cycles_fail() {
    use std::os::unix::fs::symlink;
    let root = env::temp_dir().join(format!("rt-build-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let shared = root.join("shared");
    fs::create_dir(&shared).unwrap();
    for name in ["B.qml", ".hidden", "A.qml", "temp~"] {
        fs::write(shared.join(name), "").unwrap();
    }
    symlink("shared", root.join("alias")).unwrap();
    let mut files = vec![];
    walk(&root, "qml", &mut files, &mut vec![]);
    let names = files
        .iter()
        .map(|(_, name)| name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "qml/alias/A.qml",
            "qml/alias/B.qml",
            "qml/shared/A.qml",
            "qml/shared/B.qml"
        ]
    );

    symlink("..", shared.join("loop")).unwrap();
    let result = catch_unwind(|| walk(&root, "qml", &mut vec![], &mut vec![]));
    fs::remove_dir_all(root).unwrap();
    let error = result.unwrap_err();
    assert!(
        error
            .downcast_ref::<String>()
            .unwrap()
            .contains("directory cycle")
    );
}
