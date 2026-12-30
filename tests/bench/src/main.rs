use rt::{Handle, Value};
use std::{
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

#[derive(serde::Serialize)]
struct Row {
    key: u32,
    mark: bool,
}

fn row(key: u32) -> Row {
    Row { key, mark: false }
}

// One state producer and two event producers. Sleep to absolute deadlines so a
// late wakeup never shifts the rest of the schedule.
fn stress(rt: Handle, clock: Instant, rate: u32, scroll: Option<bool>) {
    let start = Instant::now() + Duration::from_millis(10);
    thread::scope(|s| {
        if let Some(incremental) = scroll {
            let rt = &rt;
            s.spawn(move || scroll_feed(rt, start, incremental));
        }
        for lane in 0..3 {
            let rt = &rt;
            s.spawn(move || {
                for i in (lane..2 * rate).step_by(3) {
                    let deadline = start + Duration::from_secs_f64(f64::from(i) / f64::from(rate));
                    thread::sleep(deadline.saturating_duration_since(Instant::now()));
                    let stamp = clock.elapsed().as_nanos() as u64;
                    if lane == 0 {
                        rt.set("pulse", (i, stamp));
                    } else {
                        rt.emit("pulse", (i, stamp));
                    }
                    if i % (rate / 20) == 0 {
                        rt.emit("tap", clock.elapsed().as_nanos() as u64);
                    }
                }
            });
        }
    });
    rt.emit("drain", ());
}

fn feed() -> Vec<Row> {
    (1..=5000).map(row).collect()
}

// Follow the view down two rows every 50 ms, changing one visible field.
fn scroll_feed(rt: &Handle, start: Instant, incremental: bool) {
    let mut rows = feed();
    for i in 0..40 {
        let deadline = start + Duration::from_millis(i * 50);
        thread::sleep(deadline.saturating_duration_since(Instant::now()));
        let at = 4 + i as usize * 2;
        rows[at].mark = true;
        if incremental {
            #[cfg(feature = "incremental")]
            rt.edit_list("feed", |edits| {
                edits.patch(rows[at].key, rt::json!({ "mark": true }));
            });
        } else {
            rt.list("feed", "key", &rows);
        }
    }
}

fn main() -> ExitCode {
    let clock = Instant::now();
    let mode = std::env::args().find_map(|a| a.strip_prefix("--scroll=").map(String::from));
    let scroll = match mode.as_deref() {
        None => None,
        Some("snapshot") => Some(false),
        #[cfg(feature = "incremental")]
        Some("edits") => Some(true),
        _ => panic!("unsupported scroll mode for this build"),
    };
    let mut last = clock;
    let mut rows = vec![];
    let mut states = vec![];
    let mut events = vec![];
    let mut taps = vec![];
    rt::App::new("org.example.RtBench", "Rt benchmark")
        .state("stress", std::env::args().any(|arg| arg == "--stress"))
        .state("scroll", mode.unwrap_or_default())
        .state("tick", 0)
        .state("pulse", 0)
        .state("ack", 0)
        .list("rows", "key", &rows)
        .list("checks", "key", [row(1)])
        .on("ready", move |_, (): ()| {
            Ok(clock.elapsed().as_nanos() as u64)
        })
        .on("replace", |rt, rows: Value| {
            rt.list("checks", "key", rows);
            Ok(())
        })
        .on("step", move |rt, (kind, n): (String, u32)| {
            // Each reply carries the time for the previous round trip.
            let now = Instant::now();
            let elapsed = now.duration_since(last).as_nanos() as u64;
            last = now;
            match kind.as_str() {
                "command" | "stop" => {}
                "state" => rt.set("tick", n),
                "event" => rt.emit("tick", n),
                _ => {
                    match kind.as_str() {
                        "seed" => rows = (1..=n).map(row).collect(),
                        "edit" => rows[0].mark = !rows[0].mark,
                        "reverse" => rows.reverse(),
                        "splice" if n % 2 == 1 => {
                            rows.splice(0..0, (1001..=1100).map(row));
                        }
                        "splice" => {
                            rows.drain(..100);
                        }
                        _ => return Err("unknown benchmark".into()),
                    }
                    rt.list("rows", "key", &rows);
                }
            }
            Ok(elapsed)
        })
        .on("resetFeed", |rt, (): ()| {
            rt.list("feed", "key", feed());
            Ok(())
        })
        .on("stress", move |rt, rate: u32| {
            let rt = rt.clone();
            thread::spawn(move || stress(rt, clock, rate, scroll));
            Ok(())
        })
        .watch("ack", move |rt, (index, stamp): (u32, u64)| {
            if stamp == 0 {
                rt.emit(
                    "drained",
                    (
                        std::mem::take(&mut states),
                        std::mem::take(&mut events),
                        std::mem::take(&mut taps),
                    ),
                );
            } else {
                let elapsed = clock.elapsed().as_nanos() as u64 - stamp;
                if index == u32::MAX {
                    taps.push(elapsed);
                } else if index % 3 == 0 {
                    states.push(elapsed);
                } else {
                    events.push(elapsed);
                }
            }
        })
        .on("finish", |rt, report: Value| {
            println!("{report}");
            rt.quit(0);
            Ok(())
        })
        .run(rt::qml!())
}
