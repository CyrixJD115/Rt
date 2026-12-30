//! Pass a UTF-8 text file to search, or try the sample log.
use std::{
    env,
    fmt::Write,
    fs::File,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::ExitCode,
    sync::LazyLock,
};

static SAMPLE: LazyLock<String> = LazyLock::new(|| {
    let mut log = String::new();
    for n in 1..=100_000 {
        let message = match n % 10 {
            0 => "Upload timeout",
            1 => "Retry scheduled",
            _ => "Upload complete",
        };
        writeln!(log, "Job {n:06}   {message}").unwrap();
    }
    log
});

fn main() -> ExitCode {
    let file = env::args_os().nth(1).map(PathBuf::from);
    let source = file
        .as_ref()
        .map_or("Sample log".into(), |p| p.to_string_lossy());
    rt::App::new("org.example.Search", "Line finder")
        .state("source", source)
        .background("search", move |task: &rt::Task, query: String| {
            // Each search has its own reader. Only the first 100 hits cross to QML.
            let input: Box<dyn BufRead> = match &file {
                Some(path) => Box::new(BufReader::new(File::open(path)?)),
                None => Box::new(SAMPLE.as_bytes()),
            };
            let query = query.to_lowercase();
            let mut count = 0;
            let mut hits = Vec::new();
            for (i, line) in input.lines().enumerate() {
                if task.is_cancelled() {
                    return Err("cancelled".into());
                }
                let line = line?;
                if query.is_empty() || line.to_lowercase().contains(&query) {
                    count += 1;
                    if hits.len() < 100 {
                        hits.push((i + 1, line));
                    }
                }
                if (i + 1) % 4096 == 0 {
                    task.progress(i + 1);
                }
            }
            Ok((count, hits))
        })
        .run(rt::qml!())
}
