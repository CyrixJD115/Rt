// The one piece of C++ there is. An app that uses Rt has none of its own.
fn main() {
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    rt_build::moc("src/rt.cpp", &out.join("rt.moc"));
    let mut build = cxx_build::bridge("src/bridge.rs");
    build.std("c++20").flag_if_supported("-fPIC").include(&out).include("src");
    build.includes(pkg_config::Config::new().atleast_version("6.8").probe("Qt6Quick").expect("install Qt 6.8 or newer with Quick (Arch: qt6-declarative)").include_paths);
    for file in ["src/bridge.rs", "src/rt.hpp", "src/rt.cpp"] {
        println!("cargo:rerun-if-changed={file}");
    }
    build.file("src/rt.cpp").compile("rt_qt");
}
