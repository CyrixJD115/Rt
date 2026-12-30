//! Rust apps with QML as their interface.
//!
//! Put the window in `qml/Main.qml` and call `rt_build::app()` from
//! `build.rs`. Run one [`App`] on the main thread. Use [`App::on`] for
//! ordered changes and [`App::background`] for independent work.
//!
//! ```no_run
//! fn main() -> std::process::ExitCode {
//!     rt::App::new("org.example.Counter", "Counter")
//!         .state("count", 0)
//!         .on("add", |rt, by: i64| {
//!             rt.set("count", rt.get::<i64>("count")? + by);
//!             Ok(())
//!         })
//!         .run(rt::qml!())
//! }
//! ```
//! ```qml
//! import QtQuick
//! import Rt
//! Window {
//!     visible: true
//!     Text { anchors.centerIn: parent; text: Rt.state.count }
//!     MouseArea { anchors.fill: parent; onClicked: Rt.call("add", 1) }
//! }
//! ```
mod app;
mod background;
mod bridge;
mod list;
mod single;

pub use app::{App, Batch, Error, Handle, Qml, Result};
pub use background::Task;
pub use list::ListEdits;
pub use serde_json::{Value, json};

/// The app's `qml` folder, as `rt_build` put it into the program.
#[macro_export]
macro_rules! qml {
    () => {{
        unsafe extern "C" {
            fn rt_app_resources();
        }
        // SAFETY: rt_build wrote this function: it registers constant data.
        $crate::Qml { load: || unsafe { rt_app_resources() }, folder: concat!(env!("OUT_DIR"), "/rt/qml") }
    }};
}
