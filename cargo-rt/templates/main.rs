fn main() -> std::process::ExitCode {
    rt::App::new("org.example.APP_ID", "Counter")
        .state("count", 0)
        .on("add", |rt, by: i64| {
            rt.set("count", rt.get::<i64>("count")? + by);
            Ok(())
        })
        .run(rt::qml!())
}
