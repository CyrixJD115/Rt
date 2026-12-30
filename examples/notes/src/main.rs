//! Notes: a list that Rust keeps, a word QML writes, a clock from a thread, a
//! file that others write, and one window however often it is started.
use serde::Serialize;
use std::{env, fs, process::ExitCode, thread, time::Duration};

#[derive(Serialize, Clone)]
struct Note {
    key: u32,
    text: String,
    done: bool,
}

fn main() -> ExitCode {
    let mut notes: Vec<Note> = ["Read the README", "Change qml/Main.qml while this runs"].iter().zip(1..).map(|(t, key)| Note { key, text: (*t).into(), done: false }).collect();
    let mut next = 3;

    rt::App::new("org.example.Notes", "Notes")
        .begin(|rt| rt.list("notes", "key", &notes))
        .state("find", "")
        .state("uptime", 0)
        .state("found", 2)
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
                let find: String = rt.get("find")?;
                let seen: Vec<&Note> = notes.iter().filter(|n| n.text.to_lowercase().contains(&find.to_lowercase())).collect();
                rt.list("notes", "key", &seen);
                rt.set("found", seen.len());
                Ok(seen.len())
            }
        })
        .watch("find", |rt, _: String| rt.emit("searched", ()))
        // `rt-notes buy milk` while it is open: a line in the window that is there.
        .opened(|rt, words| if !words.is_empty() { rt.emit("words", words.join(" ")) })
        .changed(|rt, path| rt.set("board", fs::read_to_string(path).unwrap_or_default().trim()))
        .state("board", "")
        .start(|rt| {
            // A file that others write is shown as it is.
            if let Some(board) = env::var_os("NOTES_BOARD") {
                rt.set("board", fs::read_to_string(&board).unwrap_or_default().trim());
                rt.follow([board]);
            }
            let rt = rt.clone();
            thread::spawn(move || {
                for s in 0u64.. {
                    rt.set("uptime", s);
                    thread::sleep(Duration::from_secs(1));
                }
            });
        })
        .finish(|rt| if let Ok(find) = rt.get::<String>("find") && !find.is_empty() { println!("was looking for {find}") })
        .run(rt::qml!())
}
