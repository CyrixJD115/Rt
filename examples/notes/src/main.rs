//! Notes: a list that Rust keeps, a word QML writes, a clock from a thread, a
//! file that others write, and one window however often it is started.
use serde::Serialize;
use std::{env, fs, process::ExitCode, sync::mpsc, thread, time::{Duration, Instant}};

#[derive(Serialize, Clone)]
struct Note {
    key: u32,
    text: String,
    done: bool,
}

fn main() -> ExitCode {
    let mut notes: Vec<Note> = ["Read the README", "Change qml/Main.qml while this runs"].iter().zip(1..).map(|(t, key)| Note { key, text: (*t).into(), done: false }).collect();
    let mut next = 3;
    let mut displayed = String::new();
    let (stop, stopped) = mpsc::channel::<()>();

    rt::App::new("org.example.Notes", "Notes")
        .begin(|rt| rt.list("notes", "key", &notes))
        .state("find", "")
        .state("uptime", 0)
        .state("found", 2)
        .state("remaining", 2)
        .on("change", {
            // Commands run one after another: `notes` needs no lock.
            move |rt, (what, id, text): (String, u32, String)| {
                match &what[..] {
                    "add" if text.trim().is_empty() => return Err("write something first".into()),
                    "add" => {
                        notes.insert(0, Note { key: next, text, done: false });
                        next += 1;
                    }
                    "done" => notes.iter_mut().filter(|n| n.key == id).for_each(|n| n.done = !n.done),
                    "drop" => notes.retain(|n| n.key != id),
                    "find" => {}
                    x => return Err(format!("cannot '{x}'").into()),
                }
                let find = rt.get::<String>("find")?.to_lowercase();
                let seen: Vec<&Note> = notes.iter().filter(|n| n.text.to_lowercase().contains(&find)).collect();
                // A filter change can arrive just before a click. Refresh
                // the whole selection then. Otherwise send only the edit.
                match what.as_str() {
                    "done" if displayed == find => {
                        if let Some(note) = seen.iter().find(|n| n.key == id) {
                            rt.edit_list("notes", |rows| rows.patch(id, rt::json!({ "done": note.done })));
                        }
                    }
                    "drop" if displayed == find => rt.edit_list("notes", |rows| rows.remove(id)),
                    _ => {
                        rt.list("notes", "key", &seen);
                        displayed = find;
                    }
                }
                rt.batch(|state| {
                    state.set("found", seen.len());
                    state.set("remaining", seen.iter().filter(|n| !n.done).count());
                });
                Ok(seen.len())
            }
        })
        .watch("find", |rt, _: String| rt.emit("searched", ()))
        // `rt-notes buy milk` while it is open: a line in the window that is there.
        .opened(|rt, words| if !words.is_empty() { rt.emit("words", words.join(" ")) })
        .changed(|rt, path| rt.set("board", fs::read_to_string(path).unwrap_or_default().trim()))
        .state("board", "")
        .start(move |rt| {
            // A file that others write is shown as it is.
            if let Some(board) = env::var_os("NOTES_BOARD") {
                rt.set("board", fs::read_to_string(&board).unwrap_or_default().trim());
                rt.follow([board]);
            }
            let rt = rt.clone();
            thread::spawn(move || {
                let start = Instant::now();
                while let Err(mpsc::RecvTimeoutError::Timeout) = stopped.recv_timeout(Duration::from_secs(1)) {
                    rt.set("uptime", start.elapsed().as_secs());
                }
            });
        })
        .finish(move |_| drop(stop))
        .finish(|rt| if let Ok(find) = rt.get::<String>("find") && !find.is_empty() { println!("was looking for {find}") })
        .run(rt::qml!())
}
