//! Only owned text crosses to Qt and back. Qt's objects stay on its thread.
#[cxx::bridge(namespace = "rt")]
mod ffi {
    // SAFETY: the signatures are those of rt.hpp. What is lent there is copied
    // before it is handed on, and no pointer into Rust is kept.
    unsafe extern "C++" {
        include!("rt.hpp");
        fn launch(options: &str) -> i32;
        fn post(what: &str, name: &str, value: &str, edits: u64);
    }
    extern "Rust" {
        fn ready() -> bool;
        fn called(id: u64, name: &str, args: &str) -> bool;
        fn is_background(name: &str) -> bool;
        fn cancel(id: u64) -> bool;
        fn written(name: &str, value: &str) -> u64;
        fn current(name: &str) -> String;
        fn changed(path: &str);
    }
}
pub use ffi::{launch, post};
use crate::app::{called, cancel, changed, current, is_background, ready, written};
