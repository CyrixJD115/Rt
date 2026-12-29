//! Notes: a list that Rust keeps, a word QML writes, a clock from a thread.
use serde::Serialize;
use std::{process::ExitCode, thread, time::Duration};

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
        .list("notes", "key", &notes)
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
        .start(|rt| {
            let rt = rt.clone();
            thread::spawn(move || {
                for s in 0u64.. {
                    rt.set("uptime", s);
                    thread::sleep(Duration::from_secs(1));
                }
            });
        })
        .run(rt::qml!())
}
