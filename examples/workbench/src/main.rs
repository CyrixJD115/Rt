//! Search 12,000 sample log entries, or follow a UTF-8 file supplied as an argument.
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::File,
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::ExitCode,
};

const MAX_LINES: usize = 20_000;
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Serialize)]
struct Line {
    number: usize,
    level: &'static str,
    message: String,
    saved: bool,
    #[serde(skip)]
    folded: String,
}

impl Line {
    fn new(number: usize, message: String) -> Self {
        let folded = message.to_lowercase();
        let level = folded
            .split(|ch: char| !ch.is_ascii_alphabetic())
            .find_map(|word| match word {
                "error" | "fatal" | "panic" => Some("Error"),
                "warn" | "warning" => Some("Warn"),
                "info" => Some("Info"),
                _ => None,
            })
            .unwrap_or("Info");
        Self {
            number,
            level,
            message,
            saved: false,
            folded,
        }
    }

    fn sample(n: usize) -> Self {
        let event = match n % 12 {
            0 => "ERROR  Gateway timed out on upload",
            1 => "INFO   Retrying transfer",
            2 => "INFO   Stored payload in archive",
            3 => "WARN   Cache miss on manifest",
            4 => "INFO   Fetched manifest from origin",
            5 => "INFO   Verified file size",
            6 => "INFO   Updated search index",
            7 => "INFO   Received upload request",
            8 => "WARN   Worker queue above 80%",
            9 => "INFO   Reserved worker",
            10 => "INFO   Opened connection",
            _ => "INFO   Sending payload to gateway",
        };
        let t = 43_200 + n;
        let time = format!("{:02}:{:02}:{:02}", t / 3600 % 24, t / 60 % 60, t % 60);
        Self::new(n, format!("{time}  {event}  ·  job-{:05}", n.div_ceil(12)))
    }
}

#[derive(Default, Deserialize, PartialEq)]
struct Filter {
    query: String,
    mode: String,
}

impl Filter {
    fn matches(&self, row: &Line) -> bool {
        let category = match self.mode.as_str() {
            "All" => true,
            "Saved" => row.saved,
            level => level == row.level,
        };
        category && row.folded.contains(&self.query)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Refresh,
    Append,
    Filter,
    Bookmark,
}

#[derive(Deserialize)]
struct Request {
    action: Action,
    line: usize,
    filter: Filter,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Counts {
    all: usize,
    info: usize,
    warn: usize,
    error: usize,
    saved: usize,
}

#[derive(Default)]
struct Log {
    rows: Vec<Line>,
    source: Option<(u64, u64)>,
    filter: Filter,
}

impl Log {
    // Re-read a bounded file on a change. Verify its identity and prefix so a
    // rotation, truncation or in-place rewrite cannot inherit old bookmarks.
    fn read(&mut self, path: &Path) -> rt::Result<Option<Vec<usize>>> {
        if !path.metadata()?.is_file() {
            return Err("Choose a regular file".into());
        }
        let file = File::open(path)?;
        let meta = file.metadata()?;
        let mut text = String::new();
        file.take(MAX_BYTES + 1).read_to_string(&mut text)?;
        if text.len() as u64 > MAX_BYTES {
            return Err("Choose a log up to 8 MiB".into());
        }
        Ok(self.ingest((meta.dev(), meta.ino()), &text))
    }

    // None requests a fresh snapshot. An append returns any expired keys.
    fn ingest(&mut self, source: (u64, u64), text: &str) -> Option<Vec<usize>> {
        let first = self.rows.first().map_or(0, |row| row.number - 1);
        let skip = text.lines().count().saturating_sub(MAX_LINES);
        let mut lines = text.lines().enumerate().skip(first);
        let append = self.source == Some(source)
            && self.rows.iter().all(|row| {
                lines
                    .next()
                    .is_some_and(|(i, text)| row.number == i + 1 && row.message == text)
            });
        let expired = if append {
            let drop_count = skip.saturating_sub(first).min(self.rows.len());
            Some(
                self.rows
                    .drain(..drop_count)
                    .map(|row| row.number)
                    .collect(),
            )
        } else {
            self.rows.clear();
            lines = text.lines().enumerate().skip(skip);
            None
        };
        self.source = Some(source);
        self.rows.extend(
            lines
                .skip_while(|(i, _)| *i < skip)
                .map(|(i, text)| Line::new(i + 1, text.into())),
        );
        expired
    }

    fn counts(&self) -> Counts {
        let mut counts = Counts {
            all: self.rows.len(),
            ..Counts::default()
        };
        for row in &self.rows {
            match row.level {
                "Error" => counts.error += 1,
                "Warn" => counts.warn += 1,
                _ => counts.info += 1,
            }
            counts.saved += usize::from(row.saved);
        }
        counts
    }

    fn apply(
        &mut self,
        rt: &rt::Handle,
        path: Option<&Path>,
        mut request: Request,
    ) -> rt::Result<usize> {
        request.filter.query = request.filter.query.to_lowercase();
        let mut snapshot = self.filter != request.filter;
        self.filter = request.filter;
        let mut start = self.rows.len();
        let mut expired = Vec::new();
        let mut toggled = None;
        match request.action {
            Action::Refresh => {
                if let Some(path) = path {
                    match self.read(path) {
                        Ok(append) => {
                            if let Some(keys) = append {
                                start -= keys.len();
                                expired = keys;
                            } else {
                                snapshot = true;
                            }
                            rt.set("problem", "");
                        }
                        Err(e) => rt.set("problem", e.0),
                    }
                } else if self.rows.is_empty() {
                    self.rows.extend((1..=12_000).map(Line::sample));
                    snapshot = true;
                }
            }
            Action::Append if path.is_none() => {
                let end = (start + 100).min(MAX_LINES);
                self.rows.extend((start + 1..=end).map(Line::sample));
            }
            Action::Bookmark => {
                if let Some(row) = self
                    .rows
                    .iter_mut()
                    .find(|r| r.number == request.line && self.filter.matches(r))
                {
                    row.saved = !row.saved;
                    toggled = Some((row.number, row.saved));
                }
            }
            _ => {}
        }

        let filter = &self.filter;
        if !snapshot {
            rt.edit_list("lines", |edit| {
                for key in expired {
                    edit.remove(key);
                }
                if let Some((number, saved)) = toggled {
                    if filter.mode == "Saved" && !saved {
                        edit.remove(number);
                    } else {
                        edit.patch(number, rt::json!({"saved": saved}));
                    }
                } else {
                    for row in self.rows[start..].iter().filter(|r| filter.matches(r)) {
                        edit.upsert(row);
                    }
                }
            });
        }
        let mut visible = self.rows.iter().filter(|r| filter.matches(r));
        if snapshot {
            rt.list("lines", "number", visible.clone().collect::<Vec<_>>());
        }
        if snapshot || self.rows.len() != start || toggled.is_some() {
            rt.set("counts", self.counts());
        }
        Ok(visible
            .position(|row| row.number == request.line)
            .unwrap_or(0))
    }
}

fn main() -> ExitCode {
    let file = env::args_os().nth(1).map(PathBuf::from);
    let mut log = Log::default();
    let watch = file.clone();
    rt::App::new("org.example.Logbook", "Logbook")
        .list("lines", "number", Vec::<Line>::new())
        .state(
            "file",
            file.as_ref()
                .map(|p| p.to_string_lossy())
                .unwrap_or_default(),
        )
        .state("counts", Counts::default())
        .state("limit", MAX_LINES)
        .state("problem", "")
        .start(move |rt| {
            if let Some(path) = watch {
                rt.follow([path])
            }
        })
        .changed(|rt, _| rt.emit("reload", ()))
        .on("view", move |rt, request: Request| {
            log.apply(rt, file.as_deref(), request)
        })
        .run(rt::qml!())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_ignore_case_and_recognize_whole_tokens() {
        let filter = Filter {
            mode: "Error".into(),
            query: "café".into(),
        };
        assert!(filter.matches(&Line::new(1, "[FATAL] CAFÉ".into())));
        assert!(!filter.matches(&Line::new(2, "Nonfatal café".into())));
    }

    #[test]
    fn bookmarks_survive_appends_but_not_rotation_or_truncation() {
        let mut log = Log::default();
        assert_eq!(log.ingest((1, 1), "one"), None);
        log.rows[0].saved = true;
        assert_eq!(log.ingest((1, 1), "one\ntwo"), Some(vec![]));
        assert!(log.rows[0].saved);
        assert_eq!(log.ingest((1, 2), "one\ntwo"), None);
        assert!(!log.rows[0].saved);
        assert_eq!(log.ingest((1, 2), "one"), None);
        assert_eq!(log.rows.len(), 1);
    }

    #[test]
    fn only_expired_lines_leave_the_window() {
        let mut log = Log::default();
        let mut file = "entry\n".repeat(MAX_LINES);
        log.ingest((1, 1), &file);
        log.rows[2].saved = true;
        file.push_str("a\nb\n");
        assert_eq!(log.ingest((1, 1), &file), Some(vec![1, 2]));
        assert_eq!(log.rows.len(), MAX_LINES);
        assert!(log.rows[0].saved);
        assert_eq!(log.rows.last().unwrap().number, MAX_LINES + 2);
    }
}
