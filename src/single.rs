//! One window for each user: a second start hands its words to the first.
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    thread,
    time::Duration,
};

pub enum Place {
    First(Option<UnixListener>),
    /// The other one has it.
    Handed,
}

fn hand(path: &PathBuf, words: &[String]) -> std::io::Result<()> {
    let mut s = UnixStream::connect(path)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    // With this the compositor lets the other window come to the front.
    let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"].iter().find_map(|k| std::env::var(k).ok()).unwrap_or_default();
    writeln!(s, "{}", json!([words, token]))?;
    let mut said = [0; 3];
    s.read_exact(&mut said)
}

/// Without a runtime folder there is no safe place to meet: then each is the first.
pub fn claim(id: &str, words: &[String]) -> Place {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map(PathBuf::from) else { return Place::First(None) };
    let (path, lock) = (dir.join(format!("{id}.sock")), dir.join(format!("{id}.lock")));
    let Ok(lock) = File::options().create(true).append(true).open(lock) else { return Place::First(None) };
    if lock.try_lock().is_ok() {
        std::mem::forget(lock); // held for as long as this program runs
        let _ = fs::remove_file(&path); // of one that crashed
        return Place::First(UnixListener::bind(&path).inspect_err(|e| eprintln!("Rt: {}: {e}", path.display())).ok());
    }
    for _ in 0..40 {
        if hand(&path, words).is_ok() {
            return Place::Handed;
        }
        thread::sleep(Duration::from_millis(50)); // it is only just starting
    }
    eprintln!("Rt: {id} runs already and does not answer");
    Place::First(None)
}

pub fn listen(at: UnixListener, act: impl Fn(Vec<String>, String) + Send + 'static) {
    let listener = thread::Builder::new().name("rt-open".into()).spawn(move || {
        for mut s in at.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            let read = s.try_clone().and_then(|c| BufReader::new(c.take(1 << 20)).read_line(&mut line));
            let Ok(Value::Array(said)) = read.map_err(|_| ()).and_then(|_| serde_json::from_str(&line).map_err(|_| ())) else { continue };
            let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
            let words = said.first().and_then(Value::as_array).into_iter().flatten().map(text).collect();
            act(words, said.get(1).map(text).unwrap_or_default());
            let _ = s.write_all(b"ok\n");
        }
    });
    if let Err(e) = listener {
        eprintln!("Rt: cannot listen for another start: {e}");
    }
}
