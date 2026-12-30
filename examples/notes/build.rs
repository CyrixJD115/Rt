fn main() {
    // The README is shown in the window: one file more, from elsewhere.
    rt_build::App::new().file("../../README.md", "about/README.md").build();
}
