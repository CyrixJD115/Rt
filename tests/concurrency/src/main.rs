use std::{
    env,
    fs::{File, TryLockError},
    path::PathBuf,
    process::ExitCode,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn reject_second_run() {
    let code = rt::App::new("org.rt.Other", "Second run").run(rt::qml!());
    assert_eq!(code, ExitCode::FAILURE);
}

fn main() -> ExitCode {
    let (stopped, stops) = mpsc::channel();
    let (ran, echoes) = mpsc::channel();
    let (finish, finished) = mpsc::channel();
    let mut next = 0;
    let start = Instant::now();
    let micros = move || start.elapsed().as_micros() as u64;
    let mut app = rt::App::new("org.rt.Test", "Concurrency checks");
    // CI provides a private directory. Leave the desktop alone on an
    // ordinary standalone run of this fixture.
    let mut lock = None;
    if env::args().any(|s| s == "--check-instance") {
        let dir = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").expect("private runtime directory"));
        assert!(dir.is_absolute());
        lock = Some(dir.join("org.rt.Test.lock"));
        app = app.opened(|_, _| {});
    }
    let during = lock.clone();
    let code = app
        .on("serial", move |_, (): ()| {
            thread::sleep(Duration::from_millis(200));
            Ok(micros())
        })
        .background("parallel", move |_, (): ()| {
            thread::sleep(Duration::from_millis(200));
            Ok(micros())
        })
        .on("ping", move |_, (): ()| Ok(micros()))
        .on("sequence", move |_, n: u32| {
            if n != next {
                return Err(format!("expected {next}, got {n}").into());
            }
            next += 1;
            Ok(n)
        })
        .background("hold", move |task, n: u32| {
            task.progress(n);
            if !task.wait_cancelled(Duration::from_secs(5)) {
                return Err("hold timed out".into());
            }
            stopped.send(n)?;
            Ok(n)
        })
        .background("burst", |task, count: u32| {
            for step in 0..count {
                task.progress((task.id(), step));
            }
            Ok(task.id())
        })
        .background("echo", move |_, n: u32| {
            ran.send(n)?;
            Ok(n)
        })
        .background("fail", |_, (): ()| -> rt::Result {
            panic!("intentional panic in background command")
        })
        .finish(move |_| {
            reject_second_run();
            if let Some(path) = during {
                assert!(matches!(
                    File::open(path).unwrap().try_lock(),
                    Err(TryLockError::WouldBlock)
                ));
            }
            finish.send(()).unwrap();
        })
        .run(rt::qml!());

    if code != ExitCode::SUCCESS {
        return code;
    }
    let mut cancelled: Vec<_> = stops.try_iter().collect();
    cancelled.sort_unstable();
    assert_eq!(cancelled, [0, 1, 2, 3, 4]);
    let mut executed: Vec<_> = echoes.try_iter().collect();
    executed.sort_unstable();
    assert_eq!(executed, (1..=31).collect::<Vec<_>>());
    assert_eq!(finished.try_iter().count(), 1);
    if let Some(path) = lock {
        File::open(&path).unwrap().try_lock().unwrap();
        assert!(!path.with_extension("sock").try_exists().unwrap());
    }
    reject_second_run();
    println!("concurrency checks passed");
    code
}
