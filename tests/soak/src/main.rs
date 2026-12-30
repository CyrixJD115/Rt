use rt::json;
use std::{
    env, fs,
    process::ExitCode,
    sync::mpsc,
    time::{Duration, Instant},
};

// No per-round trace or sample history to grow with the length of the run.
fn sample(start: Instant, rounds: u64) -> std::io::Result<()> {
    let status = fs::read_to_string("/proc/self/status")?;
    let field = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|s| s.split_whitespace().next())
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| std::io::Error::other(format!("missing {name}")))
    };
    println!(
        "{}",
        json!({
            "elapsed_ms": start.elapsed().as_millis(), "rounds": rounds,
            "rss_kib": field("VmRSS:")?, "peak_kib": field("VmHWM:")?,
            "threads": field("Threads:")?, "fds": fs::read_dir("/proc/self/fd")?.count(),
        })
    );
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let seconds = match args.as_slice() {
        [] => Some(60),
        [flag, s] if flag == "--seconds" => s.parse::<u64>().ok().filter(|s| *s > 0),
        _ => None,
    };
    let Some(seconds) = seconds else {
        eprintln!("Usage: rt-soak [--seconds N]");
        return ExitCode::FAILURE;
    };

    let (end, ended) = mpsc::channel();
    let mut start = None;
    let mut next_sample = 5;
    let mut rounds = 0;
    let mut watches = 0_u64;
    let (finish, finished) = mpsc::channel();
    let code = rt::App::new("org.example.Soak", "Soak")
        .state("ack", 0)
        .state("watches", 0)
        .state("epoch", 0)
        .state("odd", false)
        .list(
            "rows",
            "key",
            (0..256)
                .map(|i| json!({"key": i, "stamp": 0}))
                .collect::<Vec<_>>(),
        )
        .watch("ack", move |rt, _: u64| {
            watches += 1;
            rt.set("watches", watches);
        })
        .on("step", move |rt, n: u64| {
            let clock = *start.get_or_insert_with(Instant::now);
            if n != rounds + 1 || rt.get::<u64>("ack")? != n || rt.get::<u64>("watches")? != n {
                return Err(format!("out of order at round {n}").into());
            }
            rounds = n;
            rt.batch(|b| {
                b.set("epoch", n);
                b.set("odd", n % 2 == 1);
            });
            rt.edit_list("rows", |rows| rows.patch(n % 256, json!({"stamp": n})));
            rt.emit("pulse", n);
            let done = clock.elapsed() >= Duration::from_secs(seconds);
            if n == 1 || clock.elapsed().as_secs() >= next_sample || done {
                sample(clock, n)?;
                if n > 1 {
                    next_sample += 5;
                }
            }
            Ok((n, done))
        })
        .background("work", |task, n: i64| {
            task.progress(n);
            Ok(n)
        })
        .on("done", move |rt, (n, frames): (u64, u64)| {
            if n != rt.get::<u64>("epoch")? || frames == 0 {
                return Err("missing update or frame".into());
            }
            println!("{}", json!({"completed": n, "swaps": frames}));
            end.send(n)?;
            Ok(())
        })
        .finish(move |rt| finish.send(rt.get::<u64>("epoch")).unwrap())
        .run(rt::qml!());
    let (Ok(n), Ok(Ok(last))) = (ended.try_recv(), finished.try_recv()) else {
        return ExitCode::FAILURE;
    };
    if n != last || finished.try_recv().is_ok() {
        return ExitCode::FAILURE;
    }
    code
}
