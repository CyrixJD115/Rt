use rt::{Value, json};
use std::{process::ExitCode, time::Instant};

// Feed the real Rust API from QML so a JS array can serve as an independent
// reference model, including string keys and changes in JSON field types.
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Edit {
    Upsert(Value),
    Patch(Value, Value),
    Remove(Value),
    Before(Value, Value),
    End(Value),
}

#[derive(serde::Serialize)]
struct Row {
    key: usize,
    mark: bool,
}

fn row(key: usize) -> Row {
    Row { key, mark: false }
}

fn main() -> ExitCode {
    let mut rows = Vec::new();
    let mut last = Instant::now();
    rt::App::new("org.example.Model", "Model tests")
        .state("benchmark", std::env::args().any(|arg| arg == "--bench"))
        .list("checks", "key", [row(1), row(2), row(3)])
        .list("rows", "key", &rows)
        .on("snapshot", |rt, rows: Vec<Value>| {
            rt.list("checks", "key", rows);
            Ok(())
        })
        .on("edit", |rt, batch: Vec<Edit>| {
            rt.edit_list("checks", |changes| {
                for edit in batch {
                    match edit {
                        Edit::Upsert(row) => changes.upsert(row),
                        Edit::Patch(key, fields) => changes.patch(key, fields),
                        Edit::Remove(key) => changes.remove(key),
                        Edit::Before(key, other) => changes.move_before(key, other),
                        Edit::End(key) => changes.move_to_end(key),
                    }
                }
            });
            Ok(())
        })
        .on("step", move |rt, (delta, op, n): (bool, String, usize)| {
            // The timestamp closes the previous request's round trip through Qt.
            let now = Instant::now();
            let ns = now.duration_since(last).as_nanos() as u64;
            last = now;
            // Keep the same authoritative Rust data in both modes.
            match op.as_str() {
                "seed" => rows = (1..=n).map(row).collect(),
                "edit" => {
                    let middle = rows.len() / 2;
                    rows[middle].mark = !rows[middle].mark;
                }
                "append" => rows.extend((n + 1..=n + 100).map(row)),
                "remove" => rows.truncate(n),
                "stop" => return Ok(ns),
                _ => return Err("unknown operation".into()),
            }
            if !delta || op == "seed" {
                rt.list("rows", "key", &rows);
            } else {
                rt.edit_list("rows", |changes| match op.as_str() {
                    "edit" => {
                        let middle = &rows[n / 2];
                        changes.patch(middle.key, json!({ "mark": middle.mark }));
                    }
                    "append" => {
                        for row in &rows[n..] {
                            changes.upsert(row);
                        }
                    }
                    "remove" => {
                        for key in n + 1..=n + 100 {
                            changes.remove(key);
                        }
                    }
                    _ => unreachable!(),
                });
            }
            Ok(ns)
        })
        .on("done", |rt, (): ()| {
            rt.quit(0);
            Ok(())
        })
        .run(rt::qml!())
}
